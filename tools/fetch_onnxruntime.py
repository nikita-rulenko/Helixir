#!/usr/bin/env python3
"""Fetch exact Microsoft NuGet native runtimes without relying on GitHub assets.

Versions preserve the existing release matrix. Archives are SHA-256 pinned;
only named native files and their licenses reach a newly created output tree.
No package code, installer, or shared library is executed by this helper.
"""

from __future__ import annotations

import argparse
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import stat
import subprocess
import tempfile
import zipfile

PACKAGE_SHA256 = {
    "1.23.2": "25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a",
    "1.24.2": "782564d3d68e87269ea1812cc94710ad06fe014faf093f01a6f89d0bd58719d3",
}
TARGETS = {
    "x86_64-unknown-linux-gnu": ("1.24.2", "linux-x64"),
    "aarch64-unknown-linux-gnu": ("1.24.2", "linux-arm64"),
    "x86_64-apple-darwin": ("1.23.2", "osx-x64"),
    "aarch64-apple-darwin": ("1.23.2", "osx-arm64"),
    "x86_64-pc-windows-msvc": ("1.24.2", "win-x64"),
}
MAX_ARCHIVE_BYTES = 150 * 1024**2
MAX_MEMBER_BYTES = 64 * 1024**2
MIN_FREE_BYTES = 20 * 1024**3
LICENSES = ("LICENSE", "ThirdPartyNotices.txt")


class FetchError(RuntimeError):
    """The trusted runtime could not be obtained or safely staged."""


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for chunk in iter(lambda: stream.read(1024 * 1024), b""):
            digest.update(chunk)
    return digest.hexdigest()


def package_url(version: str) -> str:
    return (
        "https://api.nuget.org/v3-flatcontainer/microsoft.ml.onnxruntime/"
        f"{version}/microsoft.ml.onnxruntime.{version}.nupkg"
    )


def check_space(path: Path) -> None:
    if shutil.disk_usage(path).free < MIN_FREE_BYTES:
        raise FetchError("less than 20 GiB free; refusing runtime staging")


def check_output(output: Path) -> Path:
    output = output.absolute()
    if output.exists() or output.is_symlink():
        raise FetchError("output must be new; existing paths are never overwritten")
    if not output.parent.is_dir():
        raise FetchError("output parent must already exist")
    if any(parent.is_symlink() for parent in output.parents):
        raise FetchError("output ancestors must not be symlinks; use a resolved parent")
    return output


def native_names(rid: str) -> tuple[str, ...]:
    if rid.startswith("linux-"):
        return ("libonnxruntime.so", "libonnxruntime_providers_shared.so")
    if rid.startswith("osx-"):
        return ("libonnxruntime.dylib",)
    return (
        "onnxruntime.dll", "onnxruntime.lib",
        "onnxruntime_providers_shared.dll", "onnxruntime_providers_shared.lib",
    )


def verify_archive(archive: Path, version: str) -> None:
    if archive.is_symlink() or not archive.is_file():
        raise FetchError("archive must be a regular file, not a symlink")
    if archive.stat().st_size > MAX_ARCHIVE_BYTES:
        raise FetchError("archive exceeds 150 MiB limit")
    if sha256(archive) != PACKAGE_SHA256[version]:
        raise FetchError("Microsoft NuGet archive SHA-256 mismatch")


def download_archive(version: str, archive: Path) -> None:
    # --disable ignores user .curlrc, which could override TLS or redirects.
    command = [
        "curl", "--disable", "--fail", "--location", "--silent", "--show-error",
        "--proto", "=https", "--proto-redir", "=https", "--tlsv1.2",
        "--connect-timeout", "20", "--max-time", "115", "--max-redirs", "3",
        "--max-filesize", str(MAX_ARCHIVE_BYTES), "--output", str(archive),
        package_url(version),
    ]
    try:
        subprocess.run(command, check=True, timeout=120)
    except (OSError, subprocess.SubprocessError) as error:
        raise FetchError("bounded HTTPS download from official NuGet failed") from error


def safe_members(package: zipfile.ZipFile) -> dict[str, zipfile.ZipInfo]:
    members = {}
    for member in package.infolist():
        name = member.filename
        path = PurePosixPath(name)
        if (
            path.is_absolute() or ".." in path.parts or "\\" in name
            or ":" in name or name in members
            or stat.S_ISLNK(member.external_attr >> 16)
        ):
            raise FetchError("unsafe or duplicate archive member")
        members[name] = member
    return members


def extract_archive(archive: Path, target: str, output: Path) -> dict:
    """Verify a pinned archive and stage one target, preserving loader names."""
    if target not in TARGETS:
        raise FetchError(f"unsupported target: {target}")
    version, rid = TARGETS[target]
    output = check_output(output)
    check_space(output.parent)
    verify_archive(archive, version)
    prefix = f"runtimes/{rid}/native/"
    required = [prefix + name for name in native_names(rid)] + list(LICENSES)
    created = False
    try:
        with zipfile.ZipFile(archive) as package:
            members = safe_members(package)
            if any(name not in members for name in required):
                raise FetchError("required native library or license missing from pinned package")
            if any(members[name].is_dir() or members[name].file_size > MAX_MEMBER_BYTES for name in required):
                raise FetchError("required archive member is invalid or exceeds 64 MiB")
            output.mkdir(mode=0o700)
            created = True
            (output / "lib").mkdir(mode=0o755)
            licenses = output / "licenses" / "onnxruntime"
            licenses.mkdir(parents=True, mode=0o755)
            licenses.parent.chmod(0o755)
            licenses.chmod(0o755)
            files = []
            for name in required:
                basename = PurePosixPath(name).name
                destination = licenses / basename if name in LICENSES else output / "lib" / basename
                if basename == "libonnxruntime.so":
                    destination = destination.with_name(f"libonnxruntime.so.{version}")
                elif basename == "libonnxruntime.dylib":
                    destination = destination.with_name(f"libonnxruntime.{version}.dylib")
                with package.open(members[name]) as source, destination.open("xb") as sink:
                    shutil.copyfileobj(source, sink)
                # The outer 0700 staging directory stays private; distributable
                # libraries must remain readable after root-owned packaging.
                destination.chmod(0o644)
                files.append({"member": name, "output": str(destination.relative_to(output)), "sha256": sha256(destination)})
            if rid.startswith("linux-"):
                for alias in ("libonnxruntime.so", "libonnxruntime.so.1"):
                    (output / "lib" / alias).symlink_to(f"libonnxruntime.so.{version}")
            elif rid.startswith("osx-"):
                (output / "lib" / "libonnxruntime.dylib").symlink_to(f"libonnxruntime.{version}.dylib")
            report = {
                "package": "Microsoft.ML.OnnxRuntime", "version": version,
                "target": target, "rid": rid, "url": package_url(version),
                "archive_sha256": PACKAGE_SHA256[version], "files": files,
            }
            provenance = output / "provenance.json"
            provenance.write_text(json.dumps(report, indent=2) + "\n")
            provenance.chmod(0o644)
            return report
    except (OSError, zipfile.BadZipFile, RuntimeError) as error:
        if created:
            shutil.rmtree(output)
        if isinstance(error, FetchError):
            raise
        raise FetchError("failed to stage verified runtime") from error


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, choices=sorted(TARGETS))
    parser.add_argument("--output", type=Path, required=True)
    parser.add_argument("--archive", type=Path, help="optional cached package; same fixed SHA-256 is mandatory")
    args = parser.parse_args()
    os.umask(0o077)
    try:
        output = check_output(args.output)
        check_space(output.parent)
        if args.archive:
            report = extract_archive(args.archive, args.target, output)
        else:
            with tempfile.TemporaryDirectory(prefix="helixir-ort-", dir=output.parent) as temp:
                archive = Path(temp) / "runtime.nupkg"
                download_archive(TARGETS[args.target][0], archive)
                report = extract_archive(archive, args.target, output)
        print(json.dumps({key: value for key, value in report.items() if key != "files"}))
        return 0
    except FetchError as error:
        parser.exit(1, f"fetch_onnxruntime: {error}\n")


if __name__ == "__main__":
    raise SystemExit(main())
