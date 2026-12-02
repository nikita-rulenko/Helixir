"""Model-free operator safety regressions; never contacts Docker or launchd."""

import io
from pathlib import Path
import tarfile
import tempfile
import unittest
from unittest.mock import Mock, patch

import helixir_maintenance as maintenance
from maintenance_archive import create_cold_archive, extract_verified, inventory, sha256


class ArchiveTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.data = self.root / "data"
        self.data.mkdir()
        (self.data / "data.mdb").write_bytes(b"synthetic database")
        (self.data / "lock.mdb").write_bytes(b"synthetic lock")
        self.archive = self.root / "cold.tar.gz"

    def test_cold_roundtrip_hashes_and_private_mode(self):
        record = create_cold_archive(self.data, self.archive, lambda: False)
        self.assertEqual(record["sha256"], sha256(self.archive))
        self.assertEqual(self.archive.stat().st_mode & 0o777, 0o600)
        output = self.root / "restore"
        output.mkdir()
        extract_verified(self.archive, output, record["files"])
        self.assertEqual(inventory(self.data), inventory(output))

    def test_live_backup_refused_before_output(self):
        with self.assertRaisesRegex(ValueError, "live"):
            create_cold_archive(self.data, self.archive, lambda: True)
        self.assertFalse(self.archive.exists())

    def test_restarted_database_invalidates_partial_backup(self):
        running = iter([False, True])
        with self.assertRaisesRegex(ValueError, "changed"):
            create_cold_archive(self.data, self.archive, lambda: next(running))
        self.assertFalse(self.archive.exists())
        self.assertTrue(self.archive.with_name(self.archive.name + ".partial").exists())

    def test_existing_backup_never_overwritten(self):
        self.archive.write_bytes(b"keep me")
        with self.assertRaisesRegex(ValueError, "already exists"):
            create_cold_archive(self.data, self.archive, lambda: False)
        self.assertEqual(self.archive.read_bytes(), b"keep me")

    def test_source_links_and_non_database_trees_refused(self):
        (self.data / "linked").symlink_to(self.data / "data.mdb")
        with self.assertRaisesRegex(ValueError, "link"):
            inventory(self.data)
        empty = self.root / "empty"
        empty.mkdir()
        with self.assertRaisesRegex(ValueError, "no LMDB"):
            inventory(empty)

    def test_unsafe_members_rejected_before_extraction(self):
        for kind, name in [(tarfile.REGTYPE, "../escape"), (tarfile.REGTYPE, "/absolute"),
                           (tarfile.SYMTYPE, "link"), (tarfile.LNKTYPE, "hard"),
                           (tarfile.CHRTYPE, "device")]:
            with self.subTest(kind=kind, name=name):
                archive = self.root / "unsafe.tar.gz"
                with tarfile.open(archive, "w:gz") as output:
                    info = tarfile.TarInfo(name)
                    info.type = kind
                    info.linkname = "/outside"
                    output.addfile(info, io.BytesIO())
                target = self.root / "empty-restore"
                target.mkdir(exist_ok=True)
                with self.assertRaisesRegex(ValueError, "unsafe"):
                    extract_verified(archive, target, {})
                self.assertEqual(list(target.iterdir()), [])

    def test_wrong_hash_and_nonempty_restore_refused(self):
        create_cold_archive(self.data, self.archive, lambda: False)
        target = self.root / "restore"
        target.mkdir()
        with self.assertRaisesRegex(ValueError, "hashes"):
            extract_verified(self.archive, target, {"data.mdb": "wrong"})
        with self.assertRaisesRegex(ValueError, "empty"):
            extract_verified(self.archive, target, {})


def container():
    return {
        "Config": {"Env": ["HELIX_DATA_DIR=/data"], "Cmd": ["helix-container"],
                   "Labels": {"com.docker.compose.service": "app", "io.helixir.schema-fingerprint": "old"}},
        "HostConfig": {"Memory": 3 * 1024**3, "MemorySwap": 3 * 1024**3,
                       "NetworkMode": "bridge", "Binds": ["/private/operator/database:/data"],
                       "PortBindings": {"6970/tcp": [{"HostIp": "127.0.0.1", "HostPort": "6970"}]}},
        "Mounts": [{"Type": "bind", "Destination": "/data"}],
    }


class ContainerTests(unittest.TestCase):
    def test_clone_preserves_limits_bind_ports_and_not_old_image_labels(self):
        args = maintenance.clone_args(container(), "sha256:new", "db")
        self.assertEqual(args[args.index("--memory") + 1], str(3 * 1024**3))
        self.assertIn("/private/operator/database:/data", args)
        self.assertIn("127.0.0.1:6970:6970/tcp", args)
        self.assertIn("com.docker.compose.service=app", args)
        self.assertNotIn("io.helixir.schema-fingerprint=old", args)
        self.assertEqual(args[-2:], ["sha256:new", "helix-container"])
        self.assertEqual(args[args.index("--restart") + 1], "no")

    def test_lossy_or_privileged_clone_refused(self):
        for key, value in [("Privileged", True), ("NetworkMode", "host"),
                           ("CapAdd", ["SYS_ADMIN"]), ("PidsLimit", 20)]:
            with self.subTest(key=key):
                old = container()
                old["HostConfig"][key] = value
                with self.assertRaises(ValueError):
                    maintenance.clone_args(old, "image", "db")


class SessionTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.root.chmod(0o700)
        maintenance.atomic_json(self.root / "state.json", {
            "phase": "stopped", "old_id": "original", "old_image": "old-image",
            "data_bind": "/private/operator/database", "context": "explicit-context",
            "daemon_id": "expected-daemon", "services": [],
        })
        self.session = maintenance.Session(self.root)

    def test_private_state_and_broad_target_guards(self):
        self.assertEqual((self.root / "state.json").stat().st_mode & 0o777, 0o600)
        with self.assertRaises(ValueError):
            maintenance.safe_data_path(Path("/"))
        self.root.chmod(0o755)
        with self.assertRaisesRegex(ValueError, "0700"):
            maintenance.Session(self.root)

    def test_any_running_bind_consumer_blocks_backup(self):
        self.session.identity = Mock()
        self.session.docker = Mock(return_value=Mock(stdout="other-container\n"))
        self.session.inspect = Mock(return_value={"Mounts": [{"Source": "/private/operator/database"}]})
        with self.assertRaisesRegex(ValueError, "still mounts"):
            self.session.assert_stopped()

    def test_daemon_drift_refused(self):
        self.session.docker = Mock(return_value=Mock(stdout="different\n"))
        with self.assertRaisesRegex(ValueError, "identity"):
            self.session.identity()

    def test_failed_backup_automatically_recovers_old_runtime(self):
        self.session.assert_stopped = Mock()
        self.session.recover = Mock()
        with patch.object(maintenance, "create_cold_archive", side_effect=RuntimeError("disk full")):
            with self.assertRaisesRegex(RuntimeError, "disk full"):
                self.session.backup()
        self.session.recover.assert_called_once()

    def test_quiesce_failure_recovers_and_does_not_claim_stopped(self):
        self.session.state.update(phase="prepared", old_image_export_sha256="missing")
        (self.root / "old-image.tar").write_bytes(b"synthetic image")
        self.session.state["old_image_export_sha256"] = sha256(self.root / "old-image.tar")
        self.session.identity = Mock()
        self.session.old = Mock()
        self.session.stop_services = Mock(side_effect=RuntimeError("service failed"))
        self.session.recover = Mock()
        with self.assertRaisesRegex(RuntimeError, "service failed"):
            self.session.quiesce()
        self.session.recover.assert_called_once()
        self.assertNotEqual(self.session.state["phase"], "stopped")

    def test_missing_acceptance_prevents_any_container_mutation(self):
        self.session.state["phase"] = "backed_up"
        self.session.identity = Mock()
        self.session.assert_stopped = Mock()
        self.session.verify_backup = Mock()
        self.session.state["backup"] = {"engine_restore_verified": True}
        self.session.docker = Mock()
        with self.assertRaisesRegex(ValueError, "immutable"):
            self.session.deploy("mutable:tag", self.root, self.root / "receipt.json")
        self.session.docker.assert_not_called()

    def test_atomic_pointer_preserves_old_target(self):
        old = self.root / "old"
        new = self.root / "new"
        old.mkdir()
        new.mkdir()
        link = self.root / "current"
        link.symlink_to(old)
        self.session.state["current_link"] = str(link)
        self.session.set_pointer(new)
        self.assertEqual(link.resolve(), new.resolve())
        self.assertTrue(old.exists())

    def test_snapshot_comparison_ignores_row_order_not_content(self):
        first = {"rows": [{"id": "b", "count": 2}, {"id": "a", "count": 1}]}
        second = {"rows": list(reversed(first["rows"]))}
        self.assertEqual(maintenance.canonical(first), maintenance.canonical(second))
        second["rows"][0] = {"id": "a", "count": 999}
        self.assertNotEqual(maintenance.canonical(first), maintenance.canonical(second))

    def test_configuration_recovery_preserves_changed_file(self):
        config = self.root / "config.toml"
        backup = self.root / "old-config-0"
        backup.write_bytes(b"previous private settings")
        config.write_bytes(b"changed private settings")
        self.session.state["config_files"] = [{"path": str(config), "backup": backup.name,
                                                "sha256": sha256(backup)}]
        self.session.restore_configs()
        self.assertEqual(config.read_bytes(), backup.read_bytes())
        self.assertEqual((self.root / "changed-config-0").read_bytes(), b"changed private settings")
        self.assertEqual(config.stat().st_mode & 0o777, 0o600)

    def test_configuration_backup_corruption_blocks_restore(self):
        config = self.root / "config.toml"
        backup = self.root / "old-config-0"
        config.write_bytes(b"keep current")
        backup.write_bytes(b"corrupted")
        self.session.state["config_files"] = [{"path": str(config), "backup": backup.name,
                                                "sha256": "not the checksum"}]
        with self.assertRaisesRegex(ValueError, "backup drift"):
            self.session.restore_configs()
        self.assertEqual(config.read_bytes(), b"keep current")

    def test_service_shutdown_waits_for_removal_without_repeated_bootout(self):
        self.session.state["services"] = [{"label": "com.helixir.watchdog"}]
        self.session.service_loaded = Mock(side_effect=[True, True, False])
        with patch.object(maintenance, "run") as run, patch.object(maintenance.time, "sleep"):
            self.session.stop_services()
        self.assertEqual(run.call_count, 1)
        self.assertEqual(run.call_args.args[0][1], "bootout")

    def test_service_shutdown_deadline_is_fail_closed(self):
        self.session.state["services"] = [{"label": "com.helixir.watchdog"}]
        self.session.service_loaded = Mock(return_value=True)
        with patch.object(maintenance, "run") as run, patch.object(maintenance.time, "monotonic", side_effect=[0, 21]):
            with self.assertRaisesRegex(ValueError, "20 seconds"):
                self.session.stop_services()
        self.assertEqual(run.call_count, 1)


if __name__ == "__main__":
    unittest.main()
