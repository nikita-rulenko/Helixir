#!/usr/bin/env python3
"""Offline integrity and layout contracts for the official runtime fetcher."""

import hashlib
import json
from pathlib import Path
import stat
import tempfile
import unittest
from unittest import mock
import zipfile

import fetch_onnxruntime as runtime


class RuntimeFetchTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.root = Path(self.temporary.name).resolve()
        self.space = mock.patch.object(runtime, "check_space")
        self.space.start()
        self.addCleanup(self.space.stop)

    def fixture(self, target, *, omit=None, extra=None):
        version, rid = runtime.TARGETS[target]
        archive = self.root / "fixture.nupkg"
        with zipfile.ZipFile(archive, "w") as package:
            for name in runtime.native_names(rid):
                path = f"runtimes/{rid}/native/{name}"
                if name != omit:
                    package.writestr(path, f"{version}:{rid}:{name}".encode())
            for name in runtime.LICENSES:
                if name != omit:
                    package.writestr(name, "Microsoft license fixture")
            package.writestr("irrelevant/managed.dll", "must never extract")
            if extra:
                package.writestr(*extra)
        pin = mock.patch.dict(runtime.PACKAGE_SHA256, {version: hashlib.sha256(archive.read_bytes()).hexdigest()})
        pin.start()
        self.addCleanup(pin.stop)
        return archive

    def test_existing_version_and_target_contract_is_preserved(self):
        self.assertEqual(runtime.TARGETS, {
            "x86_64-unknown-linux-gnu": ("1.24.2", "linux-x64"),
            "aarch64-unknown-linux-gnu": ("1.24.2", "linux-arm64"),
            "x86_64-apple-darwin": ("1.23.2", "osx-x64"),
            "aarch64-apple-darwin": ("1.23.2", "osx-arm64"),
            "x86_64-pc-windows-msvc": ("1.24.2", "win-x64"),
        })
        self.assertEqual(runtime.PACKAGE_SHA256, {
            "1.23.2": "25fe172f7fcdf34f2b5b02c8b997f6b88abc282956849d4af4335af23d0c4e4a",
            "1.24.2": "782564d3d68e87269ea1812cc94710ad06fe014faf093f01a6f89d0bd58719d3",
        })

    def test_all_five_layouts_have_correct_loader_names_and_licenses(self):
        for index, target in enumerate(runtime.TARGETS):
            with self.subTest(target=target):
                archive = self.fixture(target)
                output = self.root / f"output-{index}"
                report = runtime.extract_archive(archive, target, output)
                version, rid = runtime.TARGETS[target]
                self.assertEqual(report["version"], version)
                self.assertEqual(json.loads((output / "provenance.json").read_text()), report)
                self.assertFalse((output / "irrelevant").exists())
                for name in runtime.LICENSES:
                    self.assertTrue((output / "licenses/onnxruntime" / name).is_file())
                if rid.startswith("linux"):
                    for alias in ("libonnxruntime.so", "libonnxruntime.so.1"):
                        self.assertEqual((output / "lib" / alias).readlink(), Path(f"libonnxruntime.so.{version}"))
                        self.assertTrue((output / "lib" / alias).is_file())
                elif rid.startswith("osx"):
                    self.assertEqual((output / "lib/libonnxruntime.dylib").readlink(), Path(f"libonnxruntime.{version}.dylib"))
                else:
                    self.assertTrue((output / "lib/onnxruntime.lib").is_file())
                    self.assertTrue((output / "lib/onnxruntime_providers_shared.dll").is_file())

    def test_bad_checksum_creates_no_output(self):
        archive = self.fixture("aarch64-apple-darwin")
        archive.write_bytes(archive.read_bytes() + b"tampered")
        output = self.root / "output"
        with self.assertRaisesRegex(runtime.FetchError, "SHA-256 mismatch"):
            runtime.extract_archive(archive, "aarch64-apple-darwin", output)
        self.assertFalse(output.exists())

    def test_missing_native_or_license_creates_no_output(self):
        for omit in ("libonnxruntime.dylib", "LICENSE"):
            with self.subTest(omit=omit):
                archive = self.fixture("aarch64-apple-darwin", omit=omit)
                output = self.root / "output"
                with self.assertRaisesRegex(runtime.FetchError, "missing"):
                    runtime.extract_archive(archive, "aarch64-apple-darwin", output)
                self.assertFalse(output.exists())

    def test_unsupported_target_and_existing_output_are_rejected(self):
        archive = self.fixture("aarch64-apple-darwin")
        output = self.root / "output"
        with self.assertRaisesRegex(runtime.FetchError, "unsupported target"):
            runtime.extract_archive(archive, "invented-target", output)
        output.mkdir()
        marker = output / "keep"
        marker.write_text("existing output")
        with self.assertRaisesRegex(runtime.FetchError, "never overwritten"):
            runtime.extract_archive(archive, "aarch64-apple-darwin", output)
        self.assertEqual(marker.read_text(), "existing output")

    def test_output_and_archive_symlinks_are_rejected(self):
        archive = self.fixture("aarch64-apple-darwin")
        link = self.root / "parent-link"
        link.symlink_to(self.root, target_is_directory=True)
        with self.assertRaisesRegex(runtime.FetchError, "ancestors"):
            runtime.extract_archive(archive, "aarch64-apple-darwin", link / "output")
        link.unlink()
        link.symlink_to(self.root / "missing")
        with self.assertRaisesRegex(runtime.FetchError, "new"):
            runtime.extract_archive(archive, "aarch64-apple-darwin", link)
        archive_link = self.root / "archive-link"
        archive_link.symlink_to(archive)
        with self.assertRaisesRegex(runtime.FetchError, "regular file"):
            runtime.extract_archive(archive_link, "aarch64-apple-darwin", self.root / "output")

    def test_archive_path_traversal_absolute_and_symlink_members_are_rejected(self):
        link = zipfile.ZipInfo("native-link")
        link.create_system = 3
        link.external_attr = (stat.S_IFLNK | 0o777) << 16
        for name in ("../escape", "/absolute", "C:/drive", "windows\\escape", link):
            with self.subTest(name=str(name)):
                archive = self.fixture("aarch64-apple-darwin", extra=(name, "bad"))
                output = self.root / "output"
                with self.assertRaisesRegex(runtime.FetchError, "unsafe"):
                    runtime.extract_archive(archive, "aarch64-apple-darwin", output)
                self.assertFalse(output.exists())

    def test_download_is_bounded_and_uses_verified_https_official_url(self):
        archive = self.root / "runtime.nupkg"
        with mock.patch.object(runtime.subprocess, "run") as run:
            runtime.download_archive("1.23.2", archive)
        argv = run.call_args.args[0]
        self.assertEqual(argv[:2], ["curl", "--disable"])
        self.assertEqual(argv[argv.index("--proto") + 1], "=https")
        self.assertEqual(argv[argv.index("--proto-redir") + 1], "=https")
        self.assertEqual(argv[argv.index("--max-filesize") + 1], str(150 * 1024**2))
        self.assertEqual(run.call_args.kwargs["timeout"], 120)
        self.assertEqual(argv[-1], runtime.package_url("1.23.2"))
        self.assertNotIn("--insecure", argv)

    def test_oversized_archive_and_expanded_member_are_rejected(self):
        archive = self.fixture("aarch64-apple-darwin")
        with mock.patch.object(runtime, "MAX_ARCHIVE_BYTES", 1):
            with self.assertRaisesRegex(runtime.FetchError, "150 MiB"):
                runtime.extract_archive(archive, "aarch64-apple-darwin", self.root / "archive-output")
        with mock.patch.object(runtime, "MAX_MEMBER_BYTES", 1):
            with self.assertRaisesRegex(runtime.FetchError, "64 MiB"):
                runtime.extract_archive(archive, "aarch64-apple-darwin", self.root / "member-output")
        self.assertFalse((self.root / "archive-output").exists())
        self.assertFalse((self.root / "member-output").exists())

    def test_partial_output_is_removed_after_extraction_error(self):
        archive = self.fixture("aarch64-apple-darwin")
        with mock.patch.object(runtime.shutil, "copyfileobj", side_effect=OSError("injected disk failure")):
            with self.assertRaisesRegex(runtime.FetchError, "failed to stage"):
                runtime.extract_archive(archive, "aarch64-apple-darwin", self.root / "output")
        self.assertFalse((self.root / "output").exists())

    def test_duplicate_member_is_rejected(self):
        archive = self.fixture("aarch64-apple-darwin")
        with zipfile.ZipFile(archive) as package:
            duplicate = package.infolist()[0]
            with self.assertRaisesRegex(runtime.FetchError, "duplicate"):
                with mock.patch.object(package, "infolist", return_value=[duplicate, duplicate]):
                    runtime.safe_members(package)

    def test_disk_reserve_refuses_before_staging(self):
        self.space.stop()
        with mock.patch.object(runtime.shutil, "disk_usage", return_value=mock.Mock(free=runtime.MIN_FREE_BYTES - 1)):
            with self.assertRaisesRegex(runtime.FetchError, "20 GiB"):
                runtime.check_space(self.root)


if __name__ == "__main__":
    unittest.main()
