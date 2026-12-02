"""Fail-closed retained-anonymous-memory gate, without restarting the database."""

from __future__ import annotations

import math
import time
from collections.abc import Callable
from typing import Any

from .contract import HarnessError


def anonymous_bytes(database: dict[str, Any] | None) -> int:
    """Reject absent anonymous accounting rather than interpreting it as zero."""
    value = (database or {}).get("anon")
    if not isinstance(value, int) or isinstance(value, bool) or value < 0:
        raise HarnessError("quiescent gate requires database anonymous memory accounting")
    return value


def observe_quiescence(
    seconds: int,
    baseline_anon: int,
    interval_seconds: float,
    capture: Callable[[], dict[str, Any]],
    check_guard: Callable[[dict[str, Any]], str | None],
    samples: list[dict[str, Any]],
) -> tuple[dict[str, Any], str | None]:
    """Keep normal guards live during idle, then enforce the fixed #177 bound.

    The workload has already exited. The timeout belongs to this idle phase,
    independently of the workload timeout. No collector or reset runs here.
    Compare independent clocks and sampling cadence: a suspended host or a
    stalled observer cannot establish an uninterrupted acceptance window.
    """
    started = time.monotonic()
    wall_started = time.time()
    previous_elapsed = 0.0
    previous_wall_elapsed = 0.0
    clock_tolerance = 5.0
    gap_limit = max(5.0, 3 * interval_seconds)
    limit = max(2 * baseline_anon, 512 * 1024 * 1024)
    report = {
        "required_seconds": seconds,
        "baseline_anon_bytes": baseline_anon,
        "limit_anon_bytes": limit,
        "verdict": "fail",
        "continuity_verified": False,
        "clock_tolerance_seconds": clock_tolerance,
        "sample_gap_limit_seconds": gap_limit,
        "max_sample_gap_seconds": 0.0,
        "max_clock_skew_seconds": 0.0,
    }
    while True:
        item = capture()
        item["phase"] = "quiescent"
        samples.append(item)
        elapsed = time.monotonic() - started
        wall_elapsed = time.time() - wall_started
        if not all(math.isfinite(value) for value in (elapsed, wall_elapsed)):
            return report, "quiescence_clock_discontinuity"
        report["observed_seconds"] = round(elapsed, 3)
        report["wall_observed_seconds"] = round(wall_elapsed, 3)
        if reason := check_guard(item):
            return report, reason
        monotonic_gap = elapsed - previous_elapsed
        wall_gap = wall_elapsed - previous_wall_elapsed
        skew = max(abs(wall_elapsed - elapsed), abs(wall_gap - monotonic_gap))
        gap = max(monotonic_gap, wall_gap)
        report["max_clock_skew_seconds"] = round(
            max(report["max_clock_skew_seconds"], skew), 3
        )
        report["max_sample_gap_seconds"] = round(
            max(report["max_sample_gap_seconds"], gap), 3
        )
        item["quiescence_wall_elapsed_seconds"] = round(wall_elapsed, 3)
        item["quiescence_monotonic_elapsed_seconds"] = round(elapsed, 3)
        if monotonic_gap < 0 or wall_gap < 0 or skew > clock_tolerance:
            return report, "quiescence_clock_discontinuity"
        if gap > gap_limit:
            return report, "quiescence_sampling_gap"
        previous_elapsed = elapsed
        previous_wall_elapsed = wall_elapsed
        final_anon = anonymous_bytes(item["database"])
        report["final_anon_bytes"] = final_anon
        if elapsed >= seconds and wall_elapsed >= seconds:
            report["continuity_verified"] = True
            if final_anon > limit:
                return report, "retained_anonymous_memory"
            report["verdict"] = "pass"
            return report, None
        time.sleep(min(interval_seconds, max(seconds - elapsed, seconds - wall_elapsed)))
