"""Model-free deploy/recovery fault injection for the maintenance session."""

from __future__ import annotations

import copy
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import Mock, patch

import helixir_maintenance as maintenance
from maintenance_archive import create_cold_archive, extract_verified, inventory, sha256


class Result:
    def __init__(self, stdout="", returncode=0, stderr=""):
        self.stdout = stdout
        self.returncode = returncode
        self.stderr = stderr


class FakeDocker:
    """Small stateful Docker model; it never invokes a subprocess."""

    def __init__(self, old, daemon_id):
        self.rows = {old["Id"]: old}
        self.daemon_id = daemon_id
        self.commands = []
        self.fail_create = False
        self.exec_payloads = {}

    def _find(self, identity):
        if identity in self.rows:
            return self.rows[identity]
        wanted = "/" + identity.lstrip("/")
        return next((row for row in self.rows.values() if row["Name"] == wanted), None)

    def __call__(self, *args, check=True, timeout=60):
        del timeout
        self.commands.append(tuple(args))
        if args[:3] == ("info", "--format", "{{.ID}}"):
            return Result(self.daemon_id + "\n")
        if args[:2] == ("ps", "-q"):
            running = [identity for identity, row in self.rows.items() if row["State"]["Running"]]
            return Result("\n".join(running) + ("\n" if running else ""))
        if args[0] == "inspect":
            row = self._find(args[1])
            if row is None:
                if check:
                    raise RuntimeError("fake inspect failed")
                return Result(returncode=1, stderr="not found")
            return Result(json.dumps([row]))
        if args[0] == "rename":
            row = self._find(args[1])
            if row is None:
                raise RuntimeError("fake rename target missing")
            row["Name"] = "/" + args[2].lstrip("/")
            return Result()
        if args[0] == "create":
            if self.fail_create:
                raise RuntimeError("forced candidate create failure")
            name = args[args.index("--name") + 1]
            image = next(value for value in reversed(args) if value.startswith("sha256:"))
            old = next(iter(self.rows.values()))
            candidate = copy.deepcopy(old)
            candidate.update(Id="candidate", Name="/" + name, Image=image)
            candidate["State"] = {"Running": False, "OOMKilled": False}
            self.rows[candidate["Id"]] = candidate
            return Result("candidate\n")
        if args[0] in {"start", "stop"}:
            row = self._find(args[-1])
            if row is None:
                raise RuntimeError("fake lifecycle target missing")
            row["State"]["Running"] = args[0] == "start"
            return Result()
        if args[0] == "update":
            return Result()
        if args[0] == "exec":
            script = args[-1]
            query = script.split("POST /", 1)[1].split(" ", 1)[0]
            payload = self.exec_payloads[query]
            return Result("HTTP/1.0 200 OK\r\nContent-Type: application/json\r\n\r\n"
                          + json.dumps(payload))
        raise AssertionError(f"unexpected fake Docker command: {args!r}")


class MaintenanceRecoveryTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.base = Path(self.temp.name)
        self.session_dir = self.base / "private" / "session-192"
        self.session_dir.mkdir(parents=True, mode=0o700)
        self.data = self.base / "operator" / "helixir" / "database"
        self.data.mkdir(parents=True)
        (self.data / "data.mdb").write_bytes(b"known-old-database")
        (self.data / "lock.mdb").write_bytes(b"known-old-lock")
        self.original_inventory = inventory(self.data)

        archive = self.session_dir / "database.tar.gz"
        backup = create_cold_archive(self.data, archive, lambda: False)
        backup["file_restore_verified"] = True
        backup["engine_restore_verified"] = True

        self.old_native = self.base / "native" / "old"
        self.old_native.mkdir(parents=True)
        (self.old_native / "helixir").write_bytes(b"old helixir")
        (self.old_native / "helixir-mcp").write_bytes(b"old mcp")
        self.old_native_hashes = {
            name: sha256(self.old_native / name) for name in ("helixir", "helixir-mcp")
        }
        self.candidate_native = self.base / "native" / "candidate"
        self.candidate_native.mkdir()
        for name, content in {
            "helixir": b"candidate helixir",
            "helixir-mcp": b"candidate mcp",
            "libonnxruntime.1.23.2.dylib": b"candidate ort",
        }.items():
            (self.candidate_native / name).write_bytes(content)
        self.current = self.base / "native" / "current"
        self.current.symlink_to(self.old_native, target_is_directory=True)

        self.evidence = self.session_dir / "acceptance.json"
        self.evidence.write_text("synthetic checksummed evidence")
        self.image = "sha256:" + "a" * 64
        self.receipt = self.session_dir / "receipt.json"
        self.receipt.write_text(json.dumps({
            "passed": True,
            "image_id": self.image,
            "native_files": {
                name: sha256(self.candidate_native / name)
                for name in ("helixir", "helixir-mcp", "libonnxruntime.1.23.2.dylib")
            },
            "evidence": [{"path": str(self.evidence), "sha256": sha256(self.evidence)}],
        }))

        old = {
            "Id": "original",
            "Name": "/helixir-db",
            "Image": "sha256:" + "b" * 64,
            "State": {"Running": False, "OOMKilled": False},
            "Config": {"Env": ["HELIX_DATA_DIR=/data"], "Cmd": ["helix-container"], "Labels": {}},
            "HostConfig": {
                "Memory": 3 * 1024**3,
                "MemorySwap": 3 * 1024**3,
                "NetworkMode": "bridge",
                "Binds": [f"{self.data}:/data"],
                "PortBindings": {"6970/tcp": [{"HostIp": "127.0.0.1", "HostPort": "6970"}]},
                "RestartPolicy": {"Name": "unless-stopped"},
            },
            "Mounts": [{"Type": "bind", "Source": str(self.data), "Destination": "/data"}],
        }
        maintenance.atomic_json(self.session_dir / "state.json", {
            "format_version": 1,
            "phase": "backed_up",
            "session_id": self.session_dir.name,
            "container": "helixir-db",
            "old_id": old["Id"],
            "old_image": old["Image"],
            "context": "fake-context",
            "daemon_id": "expected-daemon",
            "data_bind": str(self.data),
            "current_link": str(self.current),
            "old_native_target": str(self.old_native),
            "old_native_hashes": self.old_native_hashes,
            "base_url": "http://127.0.0.1:6970",
            "services": [],
            "backup": backup,
            "baseline": {"synthetic": "baseline"},
        })
        self.session = maintenance.Session(self.session_dir)
        self.fake = FakeDocker(old, "expected-daemon")
        self.session.docker = self.fake
        self.session.stop_services = Mock()
        self.session.start_services = Mock()

    def assert_no_destructive_docker(self):
        forbidden = {"rm", "rmi", "prune", "system", "volume"}
        self.assertFalse(any(command and command[0] in forbidden for command in self.fake.commands))

    def prepare_rehearsal(self, baseline):
        restored = self.session_dir / "file-restore-rehearsal"
        restored.mkdir(mode=0o700)
        extract_verified(
            self.session_dir / "database.tar.gz", restored, self.session.state["backup"]["files"]
        )
        self.session.state["backup"]["engine_restore_verified"] = False
        self.session.state["baseline"] = baseline
        self.session.save()
        self.fake.exec_payloads = copy.deepcopy(baseline)
        return restored

    def assert_old_runtime_exact(self):
        old = self.fake.rows["original"]
        self.assertEqual(old["Id"], "original")
        self.assertEqual(old["Image"], "sha256:" + "b" * 64)
        self.assertEqual(old["Name"], "/helixir-db")
        self.assertTrue(old["State"]["Running"])
        self.assertEqual(self.current.resolve(), self.old_native.resolve())
        self.assertEqual(inventory(self.data), self.original_inventory)
        self.assertEqual(
            {name: sha256(self.old_native / name) for name in self.old_native_hashes},
            self.old_native_hashes,
        )
        self.assert_no_destructive_docker()

    def test_deploy_success_uses_candidate_without_destroying_old_runtime(self):
        self.session.wait_baseline = Mock()
        self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.assertEqual(self.session.state["phase"], "candidate_running")
        self.assertEqual(self.fake.rows["original"]["Name"], "/helixir-db-rollback-session-192")
        self.assertTrue(self.fake.rows["candidate"]["State"]["Running"])
        self.assertEqual(self.current.resolve(), self.candidate_native.resolve())
        self.assertEqual(inventory(self.data), self.original_inventory)
        self.session.finish()
        self.assertEqual(self.session.state["phase"], "completed")
        self.assertTrue(self.old_native.exists())
        self.assert_no_destructive_docker()

    def test_rehearse_uses_old_engine_private_copy_without_network_or_ports(self):
        baseline = {
            "getSchemaNodeCensus": {"rows": [{"type": "Memory", "count": 3}]},
            "getRbacPolicySnapshot": {"rows": [{"principal": "codex", "role": "groupadmin"}]},
        }
        restored = self.prepare_rehearsal(baseline)
        self.session.rehearse()

        self.assertTrue(self.session.state["backup"]["engine_restore_verified"])
        identity = self.session.state["backup"]["rehearsal_container"]
        self.assertFalse(self.fake.rows[identity]["State"]["Running"])
        create = next(command for command in self.fake.commands if command[0] == "create")
        self.assertEqual(create[1:3], ("--network", "none"))
        self.assertNotIn("--publish", create)
        self.assertEqual(create[create.index("--volume") + 1], f"{restored.resolve()}:/data")
        self.assertIn(self.session.state["old_image"], create)
        self.assertEqual(inventory(restored), self.original_inventory)
        self.assert_no_destructive_docker()

    def test_rehearse_refuses_restore_checksum_drift_before_container_creation(self):
        restored = self.prepare_rehearsal({"getSchemaNodeCensus": {"rows": []}})
        (restored / "data.mdb").write_bytes(b"drift")
        with self.assertRaisesRegex(ValueError, "copy drift"):
            self.session.rehearse()
        self.assertFalse(any(command[0] == "create" for command in self.fake.commands))
        self.assertFalse(self.session.state["backup"]["engine_restore_verified"])

    def test_rehearse_baseline_mismatch_stops_owned_container_and_does_not_gate(self):
        baseline = {"getSchemaNodeCensus": {"rows": [{"count": 3}]}}
        self.prepare_rehearsal(baseline)
        self.fake.exec_payloads = {"getSchemaNodeCensus": {"rows": [{"count": 999}]}}
        monotonic = iter((100.0, 161.0))
        with patch.object(maintenance.time, "monotonic", side_effect=lambda: next(monotonic)), \
                patch.object(maintenance.time, "sleep"):
            with self.assertRaisesRegex(ValueError, "real-engine restore rehearsal failed"):
                self.session.rehearse()
        identity = self.session.state["backup"]["rehearsal_container"]
        self.assertFalse(self.fake.rows[identity]["State"]["Running"])
        self.assertFalse(self.session.state["backup"]["engine_restore_verified"])
        self.assert_no_destructive_docker()

    def test_failed_candidate_baseline_restores_and_preserves_failed_data(self):
        calls = 0

        def baseline():
            nonlocal calls
            calls += 1
            if calls == 1:
                (self.data / "data.mdb").write_bytes(b"candidate-mutated-database")
                (self.data / "candidate-only").write_bytes(b"preserve me")
                raise RuntimeError("forced candidate baseline failure")
            self.assertEqual(inventory(self.data), self.original_inventory)

        self.session.wait_baseline = baseline
        with self.assertRaisesRegex(RuntimeError, "forced candidate baseline failure"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.assertEqual(self.session.state["phase"], "rolled_back")
        failed = Path(self.session.state["preserved_failed_data"])
        self.assertTrue(failed.is_dir())
        self.assertEqual((failed / "data.mdb").read_bytes(), b"candidate-mutated-database")
        self.assertEqual((failed / "candidate-only").read_bytes(), b"preserve me")
        self.assertFalse(self.fake.rows["candidate"]["State"]["Running"])
        self.assertEqual(self.fake.rows["candidate"]["Name"], "/helixir-db-failed-session-192")
        self.assert_old_runtime_exact()

    def test_create_failure_after_old_rename_auto_recovers(self):
        self.fake.fail_create = True
        self.session.wait_baseline = Mock()
        with self.assertRaisesRegex(RuntimeError, "forced candidate create failure"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.assertEqual(self.session.state["phase"], "rolled_back")
        self.assert_old_runtime_exact()

    def test_recovery_resumes_between_data_renames(self):
        quarantine = self.data.with_name(self.data.name + ".failed-" + self.session_dir.name)
        restored = Path(tempfile.mkdtemp(prefix=self.data.name + ".restore-", dir=self.data.parent))
        extract_verified(self.session_dir / "database.tar.gz", restored, self.original_inventory)
        self.data.rename(quarantine)
        (quarantine / "data.mdb").write_bytes(b"failed candidate state")
        self.session.state.update(
            phase="replacing",
            replacement_attempted=True,
            candidate_image=self.image,
            restore_target=str(restored),
        )
        self.session.save()
        self.session.wait_baseline = Mock()
        self.session.recover()
        self.assertEqual((quarantine / "data.mdb").read_bytes(), b"failed candidate state")
        self.assert_old_runtime_exact()

    def test_identity_bind_and_acceptance_proof_fail_before_mutation(self):
        cases = []

        self.fake.daemon_id = "wrong-daemon"
        cases.append(("Docker daemon identity changed", lambda: self.session.deploy(
            self.image, self.candidate_native, self.receipt)))

        for message, action in cases:
            with self.subTest(message=message), self.assertRaisesRegex(ValueError, message):
                action()
        self.fake.daemon_id = "expected-daemon"

        original_mount = self.fake.rows["original"]["Mounts"][0]["Source"]
        self.fake.rows["original"]["Mounts"][0]["Source"] = str(self.data) + "-wrong"
        with self.assertRaisesRegex(ValueError, "bind drift"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.fake.rows["original"]["Mounts"][0]["Source"] = original_mount

        original_image = self.fake.rows["original"]["Image"]
        self.fake.rows["original"]["Image"] = "sha256:" + "d" * 64
        with self.assertRaisesRegex(ValueError, "image drift"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.fake.rows["original"]["Image"] = original_image

        self.evidence.write_text("drifted acceptance evidence")
        with self.assertRaisesRegex(ValueError, "evidence drift"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)
        self.evidence.write_text("synthetic checksummed evidence")

        proof = json.loads(self.receipt.read_text())
        proof["image_id"] = "sha256:" + "c" * 64
        self.receipt.write_text(json.dumps(proof))
        with self.assertRaisesRegex(ValueError, "receipt mismatch"):
            self.session.deploy(self.image, self.candidate_native, self.receipt)

        self.assertEqual(self.fake.rows["original"]["Name"], "/helixir-db")
        self.assertNotIn("candidate", self.fake.rows)
        self.assertEqual(self.current.resolve(), self.old_native.resolve())
        self.assertEqual(inventory(self.data), self.original_inventory)
        self.assert_no_destructive_docker()


if __name__ == "__main__":
    unittest.main()
