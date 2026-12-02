from __future__ import annotations

import copy
import datetime as dt
import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from tools import verify_release_memory_evidence as verifier


SHA_A = "a" * 64
SHA_B = "b" * 64
SHA_C = "c" * 64
SHA_D = "d" * 64
IMAGE = "sha256:" + "e" * 64
NOW = dt.datetime(2026, 8, 25, 12, 0, tzinfo=dt.timezone.utc)


class ReleaseMemoryEvidenceTests(unittest.TestCase):
    def setUp(self) -> None:
        self.temp = tempfile.TemporaryDirectory()
        self.root = Path(self.temp.name)
        (self.root / "runtime").mkdir()
        (self.root / "runtime/a.rs").write_text("fn a() {}\n", encoding="utf-8")
        digest, count = verifier.runtime_source_fingerprint(self.root, ["runtime"])
        self.evidence = {
            "schema_version": 1,
            "release_tag": "v0.18.0",
            "observed_at": "2026-08-24T18:38:54Z",
            "max_age_days": 14,
            "evidence_lane": "faithful",
            "canonical_verdict": "pass",
            "instrumentation": "none",
            "limits_policy": {
                "max_database_bytes": 3 * verifier.GIB,
                "max_workload_bytes": verifier.GIB,
                "max_abort_fraction": 0.85,
            },
            "runtime_source": {
                "algorithm": "sha256-nonignored-path-nul-content-nul-v2",
                "includes": ["runtime"],
                "sha256": digest,
                "file_count": count,
            },
            "required_scenarios": ["daemon-full-pass"],
            "repeated_scenario": "daemon-full-pass",
            "runs": [self.make_run("primary", SHA_A), self.make_run("repeat", SHA_B)],
        }
        self.path = self.root / "evidence.json"
        self.write()

    def tearDown(self) -> None:
        self.temp.cleanup()

    @staticmethod
    def make_run(name: str, trace_digest: str) -> dict:
        return {
            "id": name,
            "verdict": "pass",
            "evidence_lane": "faithful",
            "instrumentation": "none",
            "build_profile": "profiling",
            "allocator": "mimalloc",
            "tested_git_commit": "1" * 40,
            "private_report_sha256": SHA_C if name == "primary" else SHA_D,
            "trace_digest": trace_digest,
            "tested_candidate_source_sha256": SHA_A,
            "candidate_binary_sha256": SHA_B,
            "backend_image_id": IMAGE,
            "cold_state_sha256": SHA_C,
            "scenarios": [
                {
                    "name": "daemon-full-pass",
                    "verdict": "pass",
                    "exit_code": 0,
                    "aborted": False,
                    "database_limit_bytes": 3 * verifier.GIB,
                    "workload_limit_bytes": verifier.GIB,
                    "abort_fraction": 0.85,
                    "database_peak_bytes": 128 * 1024**2,
                    "workload_peak_bytes": 700 * 1024**2,
                    "oom_events": 0,
                    "oom_kill_events": 0,
                    "restarts": 0,
                    "clean_restart": True,
                    "separate_measurements": True,
                    "cold_checksum_before": SHA_C,
                    "cold_checksum_after": SHA_C,
                    "backend_image_before": IMAGE,
                    "backend_image_after": IMAGE,
                }
            ],
        }

    def write(self) -> None:
        self.path.write_text(json.dumps(self.evidence), encoding="utf-8")

    def assert_rejected(self, pattern: str) -> None:
        self.write()
        with self.assertRaisesRegex(verifier.EvidenceError, pattern):
            verifier.verify_evidence(self.path, self.root, "v0.18.0", now=NOW)

    def test_accepts_two_faithful_runs_bound_to_runtime_source(self) -> None:
        result = verifier.verify_evidence(self.path, self.root, "v0.18.0", now=NOW)
        self.assertEqual(result["faithful_runs"], 2)
        self.assertEqual(result["verified_scenarios"], 2)

    def provider_evidence(self, provider="deepseek", model="deepseek-flash") -> None:
        self.evidence.update(schema_version=2, release_tag="v0.18.1",
                             llm_runtime={"provider": provider, "model": model})
        for run in self.evidence["runs"]:
            run["llm_runtime"] = dict(self.evidence["llm_runtime"])
        self.write()

    def test_new_release_accepts_explicit_provider_coverage(self) -> None:
        for provider, model in (("deepseek", "deepseek-flash"),
                                ("deepseek", "deepseek-v4-flash"),
                                ("cerebras", "gpt-oss-120b")):
            with self.subTest(provider=provider, model=model):
                self.provider_evidence(provider, model)
                result = verifier.verify_evidence(self.path, self.root, "v0.18.1", now=NOW)
                self.assertEqual(result["llm_runtime"], {"provider": provider, "model": model})

    def test_new_release_cannot_reuse_legacy_implicit_provider_schema(self) -> None:
        self.evidence["release_tag"] = "v0.18.1"
        self.write()
        with self.assertRaisesRegex(verifier.EvidenceError, "schema_version 2"):
            verifier.verify_evidence(self.path, self.root, "v0.18.1", now=NOW)

    def test_new_release_rejects_missing_or_unapproved_provider_coverage(self) -> None:
        for runtime in (None, {}, {"provider": "deepseek", "model": "unknown"},
                        {"provider": "cerebras", "model": "deepseek-flash"},
                        {"provider": "deepseek", "model": []}):
            with self.subTest(runtime=runtime):
                self.provider_evidence()
                self.evidence["llm_runtime"] = runtime
                self.write()
                with self.assertRaisesRegex(verifier.EvidenceError, "LLM provider/model"):
                    verifier.verify_evidence(self.path, self.root, "v0.18.1", now=NOW)

    def test_repeat_cannot_change_or_omit_provider(self) -> None:
        for runtime in (None, {"provider": "cerebras", "model": "gpt-oss-120b"}):
            with self.subTest(runtime=runtime):
                self.provider_evidence()
                self.evidence["runs"][1]["llm_runtime"] = runtime
                self.write()
                with self.assertRaisesRegex(verifier.EvidenceError, "LLM coverage differs"):
                    verifier.verify_evidence(self.path, self.root, "v0.18.1", now=NOW)

    def test_direct_script_entrypoint_accepts_clean_pythonpath(self) -> None:
        import os
        env = dict(os.environ)
        env.pop("PYTHONPATH", None)
        result = subprocess.run([sys.executable, str(Path(verifier.__file__)), "--help"],
                                cwd=self.root, env=env, capture_output=True, text=True)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_missing_evidence_fails_closed(self) -> None:
        with self.assertRaisesRegex(verifier.EvidenceError, "missing"):
            verifier.verify_evidence(
                self.root / "absent.json", self.root, "v0.18.0", now=NOW
            )

    def test_tag_mismatch_fails_closed(self) -> None:
        with self.assertRaisesRegex(verifier.EvidenceError, "requested release tag"):
            verifier.verify_evidence(self.path, self.root, "v0.18.1", now=NOW)

    def test_stale_evidence_fails_closed(self) -> None:
        self.evidence["observed_at"] = "2026-07-01T00:00:00Z"
        self.assert_rejected("stale")

    def test_runtime_source_drift_fails_closed(self) -> None:
        (self.root / "runtime/a.rs").write_text("fn changed() {}\n", encoding="utf-8")
        with self.assertRaisesRegex(verifier.EvidenceError, "fingerprint drifted"):
            verifier.verify_evidence(self.path, self.root, "v0.18.0", now=NOW)

    def test_vendored_engine_dependency_cannot_be_omitted(self) -> None:
        vendor = self.root / "helixdb/vendor/lmdb-master3-sys"
        vendor.mkdir(parents=True)
        (vendor / "mdb.c").write_text("/* synthetic C fixture */\n", encoding="utf-8")
        self.assert_rejected("vendored dependencies")

    def test_vendored_engine_dependency_changes_invalidate_evidence(self) -> None:
        vendor = self.root / "helixdb/vendor/lmdb-master3-sys"
        vendor.mkdir(parents=True)
        source = vendor / "mdb.c"
        source.write_text("/* original C fixture */\n", encoding="utf-8")
        includes = ["runtime", "helixdb/vendor"]
        digest, count = verifier.runtime_source_fingerprint(self.root, includes)
        self.evidence["runtime_source"].update(includes=includes, sha256=digest, file_count=count)
        self.write()
        verifier.verify_evidence(self.path, self.root, "v0.18.0", now=NOW)
        source.write_text("/* changed C fixture */\n", encoding="utf-8")
        self.assert_rejected("fingerprint drifted")

    def test_ignored_machine_artifacts_do_not_change_runtime_fingerprint(self) -> None:
        subprocess.run(
            ["git", "init", "--quiet", str(self.root)],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        (self.root / ".gitignore").write_text(
            ".DS_Store\n__pycache__/\n*.pyc\n", encoding="utf-8"
        )
        subprocess.run(
            ["git", "-C", str(self.root), "add", ".gitignore", "runtime/a.rs"],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        before = verifier.runtime_source_fingerprint(self.root, ["runtime"])
        (self.root / "runtime/.DS_Store").write_bytes(b"host metadata")
        cache = self.root / "runtime/__pycache__"
        cache.mkdir()
        (cache / "a.cpython-313.pyc").write_bytes(b"bytecode")
        self.assertEqual(
            verifier.runtime_source_fingerprint(self.root, ["runtime"]), before
        )

    def test_nonignored_untracked_source_changes_runtime_fingerprint(self) -> None:
        before = verifier.runtime_source_fingerprint(self.root, ["runtime"])
        (self.root / "runtime/new.rs").write_text("fn new() {}\n", encoding="utf-8")
        after = verifier.runtime_source_fingerprint(self.root, ["runtime"])
        self.assertNotEqual(after, before)

    def test_failed_verdict_fails_closed(self) -> None:
        self.evidence["canonical_verdict"] = "fail"
        self.assert_rejected("verdict is not pass")

    def test_limit_or_abort_weakening_fails_closed(self) -> None:
        scenario = self.evidence["runs"][0]["scenarios"][0]
        for field, value, pattern in (
            ("database_limit_bytes", 3 * verifier.GIB + 1, "3 GiB"),
            ("workload_limit_bytes", verifier.GIB + 1, "1 GiB"),
            ("abort_fraction", 0.86, "0.85"),
        ):
            with self.subTest(field=field):
                prior = scenario[field]
                scenario[field] = value
                self.assert_rejected(pattern)
                scenario[field] = prior

    def test_abort_oom_and_restart_each_fail_closed(self) -> None:
        scenario = self.evidence["runs"][0]["scenarios"][0]
        for field, value, pattern in (
            ("aborted", "database_memory_guard", "abort guard"),
            ("oom_events", 1, "OOM event"),
            ("oom_kill_events", 1, "OOM event"),
            ("restarts", 1, "cleanly restart"),
            ("clean_restart", False, "cleanly restart"),
        ):
            with self.subTest(field=field):
                prior = scenario[field]
                scenario[field] = value
                self.assert_rejected(pattern)
                scenario[field] = prior

    def test_cold_and_image_checksum_drift_fail_closed(self) -> None:
        scenario = self.evidence["runs"][0]["scenarios"][0]
        scenario["cold_checksum_after"] = SHA_D
        self.assert_rejected("cold-state checksum drifted")
        scenario["cold_checksum_after"] = SHA_C
        scenario["backend_image_after"] = "sha256:" + "f" * 64
        self.assert_rejected("backend image checksum drifted")

    def test_repeat_must_use_same_candidate_and_distinct_trace(self) -> None:
        self.evidence["runs"][1]["candidate_binary_sha256"] = SHA_D
        self.assert_rejected("repeat run checksum drifted")
        self.evidence["runs"][1]["candidate_binary_sha256"] = SHA_B
        self.evidence["runs"][1]["trace_digest"] = SHA_A
        self.assert_rejected("checksums are duplicated")

    def test_private_paths_and_raw_fields_are_rejected(self) -> None:
        for mutation in (
            {"candidate_binary_path": "/private/bin"},
            {"note": "/Users/operator/private"},
            {"request_body": "redacted"},
        ):
            with self.subTest(mutation=mutation):
                original = copy.deepcopy(self.evidence)
                self.evidence.update(mutation)
                self.assert_rejected("forbidden|private path")
                self.evidence = original


class OperatorWaiverTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        (self.root / "runtime").mkdir()
        (self.root / "runtime/app.rs").write_text("fn app() {}")
        (self.root / "helixdb/vendor").mkdir(parents=True)
        (self.root / "helixdb/vendor/fix.c").write_text("/* maintained fix */")
        includes = ["runtime", "helixdb/vendor"]
        digest, count = verifier.runtime_source_fingerprint(self.root, includes)
        self.waiver = {
            "schema_version": 1, "kind": "operator_memory_check_waiver",
            "release_tag": "v0.18.1", "authority": "repository_owner",
            "status": "waived_by_operator", "memory_gate_run": False,
            "skipped_checks": ["faithful_memory_primary", "faithful_memory_repeat", "long_idle_observation"],
            "runtime_source": {"algorithm": "sha256-nonignored-path-nul-content-nul-v2",
                               "includes": includes, "sha256": digest, "file_count": count},
            "completed_functional_checks": {"live_executions": 63, "unique_live_tests": 61,
                "optimized_cases": 2, "full_live_report_sha256": SHA_A, "optimized_report_sha256": SHA_B},
        }
        self.path = self.root / "waiver.json"

    def verify(self, tag="v0.18.1"):
        self.path.write_text(json.dumps(self.waiver))
        return verifier.verify_operator_waiver(self.path, self.root, tag)

    def test_explicit_exception_reports_zero_faithful_runs(self):
        result = self.verify()
        self.assertEqual(result["memory_gate_status"], "waived_by_operator")
        self.assertEqual(result["faithful_runs"], 0)
        self.assertNotIn("canonical_verdict", result)
        with self.assertRaises(verifier.EvidenceError):
            verifier.verify_evidence(self.path, self.root, "v0.18.1")

    def test_exception_cannot_authorize_another_release(self):
        self.waiver["release_tag"] = "v0.18.2"
        with self.assertRaises(verifier.EvidenceError): self.verify("v0.18.2")

    def test_cannot_claim_a_memory_pass_or_completed_run(self):
        for field, value in (("canonical_verdict", "pass"), ("memory_gate_run", True), ("status", "pass")):
            original = copy.deepcopy(self.waiver)
            self.waiver[field] = value
            with self.assertRaises(verifier.EvidenceError): self.verify()
            self.waiver = original

    def test_source_drift_invalidates_the_exception(self):
        (self.root / "runtime/app.rs").write_text("fn changed() {}")
        with self.assertRaises(verifier.EvidenceError): self.verify()

    def test_other_checks_cannot_be_waived(self):
        self.waiver["skipped_checks"].append("package_validation")
        with self.assertRaises(verifier.EvidenceError): self.verify()

    def test_functional_reports_remain_required(self):
        self.waiver["completed_functional_checks"]["full_live_report_sha256"] = "missing"
        with self.assertRaises(verifier.EvidenceError): self.verify()

    def test_private_artifacts_are_rejected(self):
        self.waiver["raw_log"] = "private"
        with self.assertRaises(verifier.EvidenceError): self.verify()

    def test_direct_cli_uses_explicit_exception(self):
        self.verify()
        result = subprocess.run([sys.executable, str(Path(verifier.__file__)),
            "--repo-root", str(self.root), "--release-tag", "v0.18.1", "--operator-waiver", str(self.path)],
            capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(json.loads(result.stdout)["faithful_runs"], 0)


if __name__ == "__main__":
    unittest.main()
