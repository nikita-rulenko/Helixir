#!/usr/bin/env python3
"""Model-free regressions for the guarded ten-minute retained-heap phase."""

from __future__ import annotations

import copy
import tempfile
import unittest
from contextlib import ExitStack
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import Mock, patch

from tools import memory_boundary_lib as mb
from tools.memory_boundary_lib.quiescence import anonymous_bytes, observe_quiescence
from tools.memory_boundary_lib.runtime import docker_cgroup
from tools.test_memory_boundary import trace

MIB = 1024 * 1024


class Clock:
    def __init__(self) -> None:
        self.now = 0.0
        self.wall_offset = 0.0

    def monotonic(self) -> float:
        return self.now

    def sleep(self, seconds: float) -> None:
        self.now += seconds

    def wall_time(self) -> float:
        return self.now + self.wall_offset


def memory(anon: int = 16 * MIB) -> dict:
    return {
        "database": {"anon": anon, "current": anon, "events": {}},
        "database_state": {"oom": False, "running": True, "restarts": 0},
        "configured_limits": {"database_bytes": 3 * 1024 * MIB, "workload_bytes": 128 * MIB},
        "workload_cgroup": None,
        "workload_process": None,
        "workload_state": {"running": False},
        "elapsed_seconds": 0,
    }


class QuiescenceTests(unittest.TestCase):
    def observe(self, final_anon: int, baseline: int = 16 * MIB, reason=None):
        clock = Clock()
        samples = []
        with (
            patch("tools.memory_boundary_lib.quiescence.time.monotonic", clock.monotonic),
            patch("tools.memory_boundary_lib.quiescence.time.time", clock.wall_time),
            patch("tools.memory_boundary_lib.quiescence.time.sleep", clock.sleep),
        ):
            report, aborted = observe_quiescence(
                600, baseline, 300, lambda: memory(final_anon), lambda _: reason, samples
            )
        return report, aborted, samples

    def test_retained_heap_fails_despite_successful_workload(self) -> None:
        report, aborted, samples = self.observe(513 * MIB)
        self.assertEqual(aborted, "retained_anonymous_memory")
        self.assertEqual(report["verdict"], "fail")
        self.assertEqual(report["observed_seconds"], 600)
        self.assertEqual(len(samples), 3)
        self.assertTrue(all(row["phase"] == "quiescent" for row in samples))

    def test_fixed_floor_and_twice_baseline_are_inclusive(self) -> None:
        for baseline, final in ((16 * MIB, 512 * MIB), (300 * MIB, 600 * MIB)):
            with self.subTest(baseline=baseline):
                report, aborted, _ = self.observe(final, baseline)
                self.assertIsNone(aborted)
                self.assertEqual(report["verdict"], "pass")
                self.assertEqual(report["limit_anon_bytes"], final)
                self.assertTrue(report["continuity_verified"])
                self.assertEqual(report["wall_observed_seconds"], 600)
                self.assertEqual(report["max_clock_skew_seconds"], 0)

    def discontinuous_observation(self, sleep):
        clock = Clock()
        samples = []
        with (
            patch("tools.memory_boundary_lib.quiescence.time.monotonic", clock.monotonic),
            patch("tools.memory_boundary_lib.quiescence.time.time", clock.wall_time),
            patch("tools.memory_boundary_lib.quiescence.time.sleep", lambda seconds: sleep(clock, seconds)),
        ):
            report, aborted = observe_quiescence(
                600, 16 * MIB, 1, memory, lambda _: None, samples
            )
        self.assertEqual(report["verdict"], "fail")
        self.assertFalse(report["continuity_verified"])
        return report, aborted, samples

    def test_suspend_hidden_from_monotonic_clock_fails_closed(self) -> None:
        def suspend(clock, seconds):
            clock.sleep(seconds)
            clock.wall_offset += 3600

        report, aborted, samples = self.discontinuous_observation(suspend)
        self.assertEqual(aborted, "quiescence_clock_discontinuity")
        self.assertEqual(report["max_clock_skew_seconds"], 3600)
        self.assertEqual(len(samples), 2)

    def test_backward_wall_clock_step_fails_closed(self) -> None:
        def step(clock, seconds):
            clock.sleep(seconds)
            clock.wall_offset -= 20

        _, aborted, _ = self.discontinuous_observation(step)
        self.assertEqual(aborted, "quiescence_clock_discontinuity")

    def test_cumulative_clock_drift_cannot_hide_behind_small_steps(self) -> None:
        def drift(clock, seconds):
            clock.sleep(seconds)
            clock.wall_offset += 1

        report, aborted, _ = self.discontinuous_observation(drift)
        self.assertEqual(aborted, "quiescence_clock_discontinuity")
        self.assertEqual(report["max_clock_skew_seconds"], 6)

    def test_sampling_stall_fails_even_when_both_clocks_advance(self) -> None:
        report, aborted, _ = self.discontinuous_observation(
            lambda clock, _: clock.sleep(20)
        )
        self.assertEqual(aborted, "quiescence_sampling_gap")
        self.assertEqual(report["max_sample_gap_seconds"], 20)
        self.assertEqual(report["max_clock_skew_seconds"], 0)

    def test_capture_stall_before_first_sample_fails_closed(self) -> None:
        clock = Clock()

        def capture():
            clock.sleep(20)
            return memory()

        with (
            patch("tools.memory_boundary_lib.quiescence.time.monotonic", clock.monotonic),
            patch("tools.memory_boundary_lib.quiescence.time.time", clock.wall_time),
        ):
            report, aborted = observe_quiescence(600, 16 * MIB, 1, capture, lambda _: None, [])
        self.assertEqual(aborted, "quiescence_sampling_gap")
        self.assertFalse(report["continuity_verified"])

    def test_small_clock_skew_does_not_shorten_either_acceptance_clock(self) -> None:
        clock = Clock()

        def sleep(seconds):
            clock.sleep(seconds)
            clock.wall_offset = -1

        with (
            patch("tools.memory_boundary_lib.quiescence.time.monotonic", clock.monotonic),
            patch("tools.memory_boundary_lib.quiescence.time.time", clock.wall_time),
            patch("tools.memory_boundary_lib.quiescence.time.sleep", sleep),
        ):
            report, aborted = observe_quiescence(600, 16 * MIB, 1, memory, lambda _: None, [])
        self.assertIsNone(aborted)
        self.assertEqual(report["observed_seconds"], 601)
        self.assertEqual(report["wall_observed_seconds"], 600)
        self.assertTrue(report["continuity_verified"])

    def test_memory_or_oom_guard_aborts_idle_immediately(self) -> None:
        for reason in ("database_memory_guard", "oom_event", "database_failure"):
            with self.subTest(reason=reason):
                report, aborted, samples = self.observe(16 * MIB, reason=reason)
                self.assertEqual(aborted, reason)
                self.assertEqual(report["observed_seconds"], 0)
                self.assertEqual(len(samples), 1)

    def test_missing_anonymous_accounting_fails_closed(self) -> None:
        for database in (None, {}, {"anon": None}, {"anon": -1}, {"anon": True}):
            with self.subTest(database=database), self.assertRaises(mb.HarnessError):
                anonymous_bytes(database)

    def test_sampler_never_substitutes_zero_for_absent_cgroup_accounting(self) -> None:
        for missing in ("missing 0", "0 missing"):
            with self.subTest(missing=missing), patch(
                "tools.memory_boundary_lib.runtime.run_checked",
                return_value=f"100 200 0 {missing} 4096\noom=0 oom_kill=0",
            ), self.assertRaisesRegex(mb.HarnessError, "accounting is unavailable"):
                docker_cgroup("disposable-db", {})

    def test_idle_cannot_be_shortened_below_acceptance_window(self) -> None:
        for seconds in (0, 599, 3601, True, "600"):
            value = trace()
            value["scenarios"][0]["quiescence_seconds"] = seconds
            with self.subTest(seconds=seconds), self.assertRaisesRegex(
                mb.HarnessError, "quiescence_seconds"
            ):
                mb.validate_trace(value)
        value["scenarios"][0]["quiescence_seconds"] = 600
        mb.validate_trace(value)


class ScenarioQuiescenceTests(unittest.TestCase):
    def run_scenario(self, *, exit_code=0, retained=16 * MIB, enabled=True):
        value = trace()
        value["sampling"]["interval_ms"] = 300000
        scenario = value["scenarios"][0]
        if enabled:
            scenario["quiescence_seconds"] = 600
        clock = Clock()
        events = []
        initial = {
            "State": {"StartedAt": "cold-start", "Pid": 1},
            "Id": "database-id", "Image": "sha256:mock", "Name": "boundary-mock",
        }
        process = SimpleNamespace(
            pid=123, returncode=exit_code, poll=lambda: exit_code, send_signal=Mock()
        )

        def reset(*_):
            events.append(("reset", clock.now))
            return copy.deepcopy(initial), []

        def capture(*_, require_workload_live=True):
            events.append(("sample" if require_workload_live else "idle", clock.now))
            return memory(16 * MIB if require_workload_live else retained)

        module = "tools.memory_boundary_lib.scenario"
        with tempfile.TemporaryDirectory() as directory, ExitStack() as stack:
            for name, replacement in (
                ("reset_target", reset), ("sample", capture),
                ("docker_cgroup", lambda *_: {"anon": 16 * MIB}),
                ("scenario_env", lambda *_: {}),
                ("workload_identity", lambda *_: {"pid": 123}),
                ("subprocess.Popen", lambda *_, **__: process),
                ("time.monotonic", clock.monotonic), ("time.sleep", clock.sleep),
                ("time.time", clock.wall_time),
            ):
                stack.enter_context(patch(f"{module}.{name}", replacement))
            result, _ = mb.run_scenario(value, scenario, Path(directory), None)
        return result, events

    def test_reset_occurs_only_after_full_idle_and_retained_heap_fails_run(self) -> None:
        result, events = self.run_scenario(retained=513 * MIB)
        self.assertEqual(result["exit_code"], 0)
        self.assertEqual(result["verdict"], "fail")
        self.assertEqual(result["aborted"], "retained_anonymous_memory")
        self.assertEqual(result["quiescence"]["observed_seconds"], 600)
        self.assertEqual([event for event in events if event[0] == "reset"],
                         [("reset", 0), ("reset", 600)])
        self.assertEqual(events[-2:], [("idle", 600), ("reset", 600)])

    def test_successful_idle_passes_and_has_separate_workload_timeout(self) -> None:
        result, _ = self.run_scenario()
        self.assertEqual(result["verdict"], "pass")
        self.assertEqual(result["quiescence"]["observed_seconds"], 600)

    def test_failed_workload_or_opt_out_does_not_run_idle(self) -> None:
        for options in ({"exit_code": 7}, {"enabled": False}):
            with self.subTest(options=options):
                result, events = self.run_scenario(**options)
                self.assertIsNone(result["quiescence"])
                self.assertFalse(any(event[0] == "idle" for event in events))
                self.assertEqual(result["verdict"], "fail" if options.get("exit_code") else "pass")


if __name__ == "__main__":
    unittest.main()
