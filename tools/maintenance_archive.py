"""Private, checksummed cold-bind archives for the maintenance operator tool."""

from __future__ import annotations

import hashlib
import os
from pathlib import Path, PurePosixPath
import tarfile


def sha256(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as source:
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
    return digest.hexdigest()


def inventory(root: Path) -> dict[str, str]:
    """Reject links/special files: a local LMDB bind needs only files/directories."""
    result = {}
    for path in sorted(root.rglob("*")):
        if path.is_symlink() or not (path.is_file() or path.is_dir()):
            raise ValueError("database bind contains a link or special file")
        if path.is_file():
            result[str(path.relative_to(root))] = sha256(path)
    if not result or not any(name.endswith("data.mdb") for name in result):
        raise ValueError("database bind has no LMDB data file")
    return result


def extract_verified(archive: Path, destination: Path, expected: dict[str, str]) -> None:
    """Extract only a bounded regular-file tree into an existing empty directory."""
    if destination.is_symlink() or not destination.is_dir() or any(destination.iterdir()):
        raise ValueError("restore destination must be an empty real directory")
    with tarfile.open(archive, "r:gz") as bundle:
        members = bundle.getmembers()
        names = set()
        total = 0
        for member in members:
            name = PurePosixPath(member.name)
            if (name.is_absolute() or ".." in name.parts or member.name in names
                    or not (member.isfile() or member.isdir())):
                raise ValueError("unsafe or duplicate backup member")
            names.add(member.name)
            total += member.size
        if total > 64 * 1024**3:
            raise ValueError("backup exceeds the supported 64 GiB restore bound")
        # Types/paths are validated explicitly, including on Python <3.12.
        for member in members:
            target = destination.joinpath(*PurePosixPath(member.name).parts)
            if member.isdir():
                target.mkdir(parents=True, exist_ok=True, mode=0o700)
            else:
                target.parent.mkdir(parents=True, exist_ok=True, mode=0o700)
                with bundle.extractfile(member) as source, target.open("xb") as output:
                    for block in iter(lambda: source.read(1024 * 1024), b""):
                        output.write(block)
                target.chmod(0o600)
    if inventory(destination) != expected:
        raise ValueError("restored file hashes do not match the cold backup")


def create_cold_archive(data: Path, archive: Path, is_running) -> dict:
    """The caller supplies an exact-container liveness check, before and after."""
    if is_running():
        raise ValueError("refusing a live database backup")
    before = inventory(data)
    temporary = archive.with_name(archive.name + ".partial")
    if archive.exists() or temporary.exists():
        raise ValueError("backup output already exists; never overwrite a snapshot")
    with temporary.open("xb") as stream:
        os.chmod(temporary, 0o600)
        with tarfile.open(fileobj=stream, mode="w:gz") as bundle:
            for name in before:
                bundle.add(data / name, arcname=name, recursive=False)
        stream.flush()
        os.fsync(stream.fileno())
    if is_running() or inventory(data) != before:
        raise ValueError("database changed during cold backup; partial evidence preserved")
    os.replace(temporary, archive)
    return {"sha256": sha256(archive), "files": before, "bytes": archive.stat().st_size}
