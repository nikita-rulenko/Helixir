"""Guarded workload execution and optional post-workload quiescence."""

from __future__ import annotations

import os
import signal
import subprocess
import time
from pathlib import Path
from typing import Any

from .contract import ROOT, docker_env
from .profiling import hooks_for, start_profiler, stop_process, stop_profiler
from .reporting import collect_profiler_artifacts
from .quiescence import anonymous_bytes, observe_quiescence
from .runtime import (
    docker_cgroup,
    guard_reason,
    reset_target,
    sample,
    scenario_env,
    workload_identity,
)


def _monitor_profiler(
    hook: dict[str, Any],
    workload: subprocess.Popen[bytes],
    target: dict[str, Any],
    scenario: dict[str, Any],
    initial: dict[str, Any],
    trace: dict[str, Any],
    output: Path,
    docker: dict[str, str],
    workload_env: dict[str, str],
    samples: list[dict[str, Any]],
    started: float,
) -> str | None:
    attach = hook["mode"] == "attach"
    item = sample(
        target,
        workload,
        scenario,
        docker,
        time.monotonic() - started,
        require_workload_live=attach,
    )
    samples.append(item)
    if reason := guard_reason(item, initial, trace):
        return reason
    workload_pid = item["workload_state"]["pid"] if attach else None
    database_pid = int(initial["State"].get("Pid", 0)) if attach else None
    profiler = start_profiler(
        hook,
        workload_pid,
        output,
        workload_env,
        database_pid,
    )
    try:
        while profiler.poll() is None:
            item = sample(
                target,
                workload,
                scenario,
                docker,
                time.monotonic() - started,
                require_workload_live=attach,
            )
            samples.append(item)
            if reason := guard_reason(item, initial, trace):
                return reason
            if time.monotonic() - started >= int(
                trace.get("sampling", {}).get("max_seconds", 600)
            ):
                return "timeout"
            time.sleep(int(trace.get("sampling", {}).get("interval_ms", 1000)) / 1000)
        if profiler.returncode != 0:
            return "profiler_failure"
        item = sample(
            target,
            workload,
            scenario,
            docker,
            time.monotonic() - started,
            require_workload_live=attach,
        )
        samples.append(item)
        return guard_reason(item, initial, trace)
    finally:
        stop_profiler(profiler)


def run_scenario(
    trace: dict[str, Any],
    scenario: dict[str, Any],
    output: Path,
    prior_started: str | None,
) -> tuple[dict[str, Any], str]:
    env = docker_env(trace)
    target = trace["targets"][scenario["target"]]
    initial, cold_files = reset_target(target, env, prior_started)
    started_at = initial["State"]["StartedAt"]
    idle_seconds = scenario.get("quiescence_seconds")
    baseline_anon = (
        anonymous_bytes(docker_cgroup(target["container"], env))
        if idle_seconds is not None
        else None
    )
    workload_env = {**docker_env(trace), **scenario_env(scenario, output)}
    fd = os.open(
        output / f"{scenario['name']}.workload.log",
        os.O_WRONLY | os.O_CREAT | os.O_EXCL,
        0o600,
    )
    samples: list[dict[str, Any]] = []
    aborted = None
    quiescence = None
    started = time.monotonic()
    with os.fdopen(fd, "wb") as log:
        process = subprocess.Popen(
            scenario["command"],
            cwd=scenario.get("cwd") or ROOT,
            env=workload_env,
            stdout=log,
            stderr=subprocess.STDOUT,
        )
        active: list[subprocess.Popen[bytes]] = []
        pause_host = not scenario.get("workload_container")
        try:
            if pause_host:
                process.send_signal(signal.SIGSTOP)
            for hook in hooks_for(scenario, "before"):
                aborted = _monitor_profiler(
                    hook,
                    process,
                    target,
                    scenario,
                    initial,
                    trace,
                    output,
                    env,
                    workload_env,
                    samples,
                    started,
                )
                if aborted:
                    break
            if not aborted:
                pid = workload_identity(scenario, process, env)["pid"]
                database_pid = int(initial["State"].get("Pid", 0))
                during_hooks = hooks_for(scenario, "during")
                active = [
                    start_profiler(hook, pid, output, workload_env, database_pid)
                    for hook in during_hooks
                ]
                startup_delay_ms = max(
                    (int(hook.get("startup_delay_ms", 0)) for hook in during_hooks),
                    default=0,
                )
                if startup_delay_ms > 0:
                    time.sleep(startup_delay_ms / 1000)
                if any(profiler.poll() not in (None, 0) for profiler in active):
                    aborted = "profiler_failure"
                if pause_host:
                    process.send_signal(signal.SIGCONT)
            while True:
                item = sample(
                    target, process, scenario, env, time.monotonic() - started
                )
                samples.append(item)
                if aborted or (aborted := guard_reason(item, initial, trace)):
                    break
                if any(profiler.poll() not in (None, 0) for profiler in active):
                    aborted = "profiler_failure"
                    break
                if process.poll() is not None:
                    break
                if time.monotonic() - started >= int(
                    trace.get("sampling", {}).get("max_seconds", 600)
                ):
                    aborted = "timeout"
                    break
                time.sleep(
                    int(trace.get("sampling", {}).get("interval_ms", 1000)) / 1000
                )
        finally:
            if pause_host and process.poll() is None:
                process.send_signal(signal.SIGCONT)
            for profiler in active:
                stop_profiler(profiler)
            stop_process(process)
        if not aborted:
            for hook in hooks_for(scenario, "after"):
                aborted = _monitor_profiler(
                    hook,
                    process,
                    target,
                    scenario,
                    initial,
                    trace,
                    output,
                    env,
                    workload_env,
                    samples,
                    started,
                )
                if aborted:
                    break
        if not aborted and process.returncode == 0 and idle_seconds is not None:
            quiescence, aborted = observe_quiescence(
                idle_seconds,
                baseline_anon,
                int(trace.get("sampling", {}).get("interval_ms", 1000)) / 1000,
                lambda: sample(
                    target, process, scenario, env, time.monotonic() - started,
                    require_workload_live=False,
                ),
                lambda item: guard_reason(item, initial, trace),
                samples,
            )
    after, after_cold = reset_target(target, env, started_at)
    artifacts = collect_profiler_artifacts(scenario, trace, output)
    lane = trace["run"]["evidence_lane"]
    result = {
        "name": scenario["name"],
        "target": scenario["target"],
        "target_kind": target["kind"],
        "command": scenario["command"],
        "exit_code": process.returncode,
        "aborted": aborted,
        "quiescence": quiescence,
        "verdict": "pass" if not aborted and process.returncode == 0 else "fail",
        "canonical": lane == "faithful",
        "evidence_lane": lane,
        "allocator": trace["run"]["allocator"],
        "profiler_artifacts": artifacts,
        "cold_files_before": cold_files,
        "cold_files_after": after_cold,
        "samples": samples,
        "configured_limits": samples[0]["configured_limits"],
        "database_identity": {
            "container_id": initial["Id"],
            "image_id": initial["Image"],
            "name": initial["Name"],
        },
        "clean_restart": {
            "container_id": after["Id"],
            "started_at": after["State"]["StartedAt"],
            "image_id": after["Image"],
        },
    }
    return result, after["State"]["StartedAt"]

