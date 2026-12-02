#!/usr/bin/env python3
"""Guarded macOS/local-bind Helixir maintenance, with preserved-container rollback.

No command prunes data/images or changes memory limits. Mutations require an
explicit session confirmation. State and rollback material are private; never
commit a session directory. This is operator tooling, not an agent MCP tool.
"""

from __future__ import annotations

import argparse
import copy
from contextlib import contextmanager
import fcntl
import json
import os
from pathlib import Path
import plistlib
import re
import shutil
import subprocess
import sys
import tempfile
import time
import urllib.request

from maintenance_archive import create_cold_archive, extract_verified, inventory, sha256
from maintenance_container import clone_args


def require(condition, message):
    if not condition:
        raise ValueError(message)


def run(argv, *, check=True, timeout=60):
    env = {k: v for k, v in os.environ.items() if k not in {
        "DOCKER_HOST", "DOCKER_CONTEXT", "DOCKER_TLS_VERIFY", "DOCKER_CERT_PATH"}}
    result = subprocess.run(argv, env=env, capture_output=True, text=True, timeout=timeout)
    if check and result.returncode:
        # Never include command arguments, environment, or raw Docker output.
        raise RuntimeError(f"{argv[0]} command failed (exit {result.returncode})")
    return result


def atomic_json(path, value):
    temporary = path.with_name(path.name + ".next")
    with temporary.open("w", encoding="utf-8") as stream:
        os.chmod(temporary, 0o600)
        json.dump(value, stream, indent=2)
        stream.write("\n")
        stream.flush()
        os.fsync(stream.fileno())
    os.replace(temporary, path)


def safe_data_path(path):
    require(path.is_absolute() and not path.is_symlink(), "bind must be a real absolute path")
    resolved = path.resolve(strict=True)
    require(len(resolved.parts) >= 5 and resolved != Path.home(), "broad bind path refused")
    require(resolved.is_dir(), "database bind is not a directory")
    require(not (resolved / ".git").exists(), "repository root cannot be a database bind")
    return resolved


def canonical(value):
    if isinstance(value, dict):
        return {k: canonical(v) for k, v in sorted(value.items())}
    if isinstance(value, list):
        return sorted((canonical(v) for v in value), key=lambda v: json.dumps(v, sort_keys=True))
    return value


class Session:
    def __init__(self, directory):
        self.directory = directory.resolve(strict=True)
        require(not directory.is_symlink(), "session symlink refused")
        require(self.directory.stat().st_mode & 0o077 == 0, "session must have mode 0700")
        self.path = self.directory / "state.json"
        require(self.path.stat().st_mode & 0o077 == 0, "state must be private")
        self.state = json.loads(self.path.read_text())

    def save(self):
        atomic_json(self.path, self.state)

    def docker(self, *args, check=True, timeout=60):
        return run(["docker", "--context", self.state["context"], *args], check=check, timeout=timeout)

    def inspect(self, identity):
        return json.loads(self.docker("inspect", identity).stdout)[0]

    def identity(self):
        require(self.docker("info", "--format", "{{.ID}}").stdout.strip() == self.state["daemon_id"],
                "Docker daemon identity changed")

    def assert_stopped(self):
        """No running container may mount this exact protected data bind."""
        self.identity()
        ids = self.docker("ps", "-q").stdout.split()
        for identity in ids:
            row = self.inspect(identity)
            require(not any(m.get("Source") == self.state["data_bind"] for m in row["Mounts"]),
                    "a running container still mounts the database bind")

    def old(self):
        row = self.inspect(self.state["old_id"])
        require(row["Image"] == self.state["old_image"], "rollback container image drift")
        require(any(m["Type"] == "bind" and m["Source"] == self.state["data_bind"]
                    and m["Destination"] == "/data" for m in row["Mounts"]), "rollback bind drift")
        return row

    def service_loaded(self, service):
        result = run(["launchctl", "print", f"gui/{os.getuid()}/{service['label']}"], check=False)
        if result.returncode:
            require("Could not find service" in result.stderr or "could not find service" in result.stderr,
                    "cannot establish launchd service state")
            return False
        return True

    def stop_services(self):
        for service in self.state["services"]:
            if self.service_loaded(service):
                run(["launchctl", "bootout", f"gui/{os.getuid()}/{service['label']}"])
            # launchd may still expose the terminating job briefly after a
            # successful bootout. Observe removal; never send repeated stops.
            deadline = time.monotonic() + 20
            while self.service_loaded(service):
                require(time.monotonic() < deadline, "service did not stop within 20 seconds")
                time.sleep(0.2)

    def start_services(self):
        for service in reversed(self.state["services"]):
            require(sha256(Path(service["path"])) == service["sha256"], "service definition drift")
            if service["loaded"] and not self.service_loaded(service):
                run(["launchctl", "bootstrap", f"gui/{os.getuid()}", service["path"]])

    def snapshot(self):
        result = {}
        # No memory bodies, vectors or credentials are requested or recorded.
        for query in ("getSchemaNodeCensus", "getSchemaVectorCensus", "getSchemaEdgeCensus", "getRbacPolicySnapshot"):
            request = urllib.request.Request(self.state["base_url"] + "/" + query,
                                             data=b"{}", headers={"Content-Type": "application/json"})
            opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
            with opener.open(request, timeout=15) as response:
                require(response.status == 200, "baseline query failed")
                value = json.load(response)
                require(isinstance(value, dict) and value and "error" not in value, "invalid baseline response")
                if query == "getRbacPolicySnapshot":
                    require(isinstance(value.get("config"), dict)
                            and value["config"].get("enabled") == 1
                            and value["config"].get("migration_state") == "active"
                            and all(isinstance(value.get(k), list) for k in ("groups", "assignments", "dedup_groups", "dedup_links")),
                            "RBAC baseline is not enabled/active")
                else:
                    require(all(key.endswith("_count") and type(count) is int and count >= 0
                                for key, count in value.items()), "invalid census baseline")
                result[query] = canonical(value)
        return result

    def wait_baseline(self):
        deadline = time.monotonic() + 60
        while True:
            try:
                require(self.snapshot() == self.state["baseline"], "census or RBAC changed")
                return
            except (OSError, ValueError) as error:
                if time.monotonic() >= deadline:
                    raise RuntimeError("backend baseline verification failed") from error
                time.sleep(1)

    def quiesce(self):
        require(self.state["phase"] == "prepared", "quiesce requires a prepared session")
        require(sha256(self.directory / "old-image.tar") == self.state["old_image_export_sha256"],
                "rollback image export missing or changed")
        self.identity()
        self.old()
        self.state["phase"] = "quiescing"
        self.save()
        try:
            self.stop_services()  # Watchdog first, gateway second.
            self.state["baseline"] = self.snapshot()
            self.save()
            self.docker("stop", "--time", "20", self.state["old_id"], timeout=45)
            self.assert_stopped()
            self.state["phase"] = "stopped"
            self.save()
        except BaseException:
            self.recover()
            raise

    def backup(self):
        require(self.state["phase"] == "stopped", "backup requires a stopped database")
        self.assert_stopped()
        try:
            record = create_cold_archive(Path(self.state["data_bind"]), self.directory / "database.tar.gz",
                                         lambda: self.old()["State"]["Running"])
            self.state["backup"] = record
            self.save()
            rehearsal = self.directory / "file-restore-rehearsal"
            rehearsal.mkdir(mode=0o700)
            extract_verified(self.directory / "database.tar.gz", rehearsal, record["files"])
            self.state["backup"]["file_restore_verified"] = True
            self.state["phase"] = "backed_up"
            self.save()
        except BaseException:
            self.recover()
            raise

    def verify_backup(self):
        record = self.state["backup"]
        require(record["file_restore_verified"], "backup restore verification missing")
        require(sha256(self.directory / "database.tar.gz") == record["sha256"], "backup checksum mismatch")

    def rehearse(self):
        """Open the restored copy with the old engine, without any network route."""
        require(self.state["phase"] == "backed_up", "rehearsal requires a cold backup")
        self.identity()
        self.assert_stopped()
        self.verify_backup()
        require(not self.state["backup"].get("engine_restore_verified"), "engine rehearsal already completed")
        restored = self.directory / "file-restore-rehearsal"
        require(inventory(restored) == self.state["backup"]["files"], "rehearsal copy drift")
        old = copy.deepcopy(self.old())
        old["HostConfig"]["Binds"] = [str(restored) + ":/data"]
        old["HostConfig"]["PortBindings"] = {}
        name = self.state["container"] + "-rehearsal-" + self.state["session_id"]
        args = clone_args(old, self.state["old_image"], name)
        args[1:1] = ["--network", "none"]
        identity = None
        try:
            identity = self.docker(*args).stdout.strip()
            self.state["backup"]["rehearsal_container"] = identity
            self.save()
            self.docker("start", identity)
            # Debian's bash TCP redirection queries the container's own loopback;
            # no helper image, host port, external network, or LLM is involved.
            port = self.state["base_url"].rsplit(":", 1)[1]
            deadline = time.monotonic() + 60
            while True:
                observed = {}
                try:
                    for query in self.state["baseline"]:
                        request = (f"POST /{query} HTTP/1.0\\r\\nHost: localhost\\r\\n"
                                   "Content-Type: application/json\\r\\nContent-Length: 2\\r\\n"
                                   "Connection: close\\r\\n\\r\\n{}")
                        script = f"exec 3<>/dev/tcp/127.0.0.1/{port}; printf '{request}' >&3; cat <&3"
                        raw = self.docker("exec", identity, "/bin/bash", "-c", script, timeout=15).stdout
                        headers, body = raw.replace("\r\n", "\n").split("\n\n", 1)
                        require(headers.splitlines()[0].split()[1] == "200", "rehearsal query failed")
                        observed[query] = canonical(json.loads(body))
                    require(observed == self.state["baseline"], "restored engine census/RBAC mismatch")
                    break
                except (ValueError, RuntimeError, IndexError):
                    require(time.monotonic() < deadline, "real-engine restore rehearsal failed")
                    time.sleep(1)
            self.state["backup"]["engine_restore_verified"] = True
            self.save()
        finally:
            if identity:
                self.docker("stop", "--time", "20", identity, timeout=45)

    def set_pointer(self, target):
        link = Path(self.state["current_link"])
        require(link.is_symlink(), "current pointer is not a symlink")
        temporary = link.with_name(link.name + ".maintenance-next")
        require(not temporary.exists() and not temporary.is_symlink(), "pending pointer already exists")
        temporary.symlink_to(target, target_is_directory=True)
        os.replace(temporary, link)

    def restore_configs(self):
        for index, record in enumerate(self.state.get("config_files", [])):
            path = Path(record["path"])
            backup = self.directory / record["backup"]
            require(sha256(backup) == record["sha256"], "configuration backup drift")
            require(not path.is_symlink(), "configuration path became a symlink")
            if not path.exists() or sha256(path) != record["sha256"]:
                if path.exists():
                    preserved = self.directory / f"changed-config-{index}"
                    require(not preserved.exists(), "changed configuration already preserved")
                    shutil.copy2(path, preserved)
                    preserved.chmod(0o600)
                temporary = path.with_name(path.name + ".maintenance-next")
                require(not temporary.exists(), "pending configuration restore already exists")
                shutil.copy2(backup, temporary)
                temporary.chmod(0o600)
                os.replace(temporary, path)

    def recover(self):
        """Recover the original container/binaries; preserve any failed data tree."""
        self.identity()
        self.stop_services()
        old = self.old()
        name = self.state["container"]
        current = self.docker("inspect", name, check=False)
        if current.returncode == 0:
            candidate = json.loads(current.stdout)[0]
            if candidate["Id"] != self.state["old_id"]:
                require(candidate["Image"] == self.state.get("candidate_image"), "unknown replacement container")
                require(candidate["Id"] == self.state.get("candidate_id", candidate["Id"]), "candidate ID drift")
                self.docker("stop", "--time", "20", candidate["Id"], timeout=45)
                self.docker("rename", candidate["Id"], name + "-failed-" + self.state["session_id"])
        if old["State"]["Running"] and self.state.get("replacement_attempted"):
            self.docker("stop", "--time", "20", self.state["old_id"], timeout=45)
        if self.state.get("replacement_attempted"):
            self.verify_backup()
            self.assert_stopped()
            data = Path(self.state["data_bind"])
            quarantine = data.with_name(data.name + ".failed-" + self.state["session_id"])
            if "restore_target" not in self.state:
                require(not quarantine.exists(), "unknown failed-state quarantine already exists")
                restored = Path(tempfile.mkdtemp(prefix=data.name + ".restore-", dir=data.parent))
                extract_verified(self.directory / "database.tar.gz", restored, self.state["backup"]["files"])
                self.state["restore_target"] = str(restored)
                self.save()  # Crash recovery knows both rename targets before changing data.
            restored = Path(self.state["restore_target"])
            require(restored.parent == data.parent and restored.name.startswith(data.name + ".restore-"),
                    "restore target drift")
            if not quarantine.exists():
                data.rename(quarantine)
            if not data.exists():
                require(inventory(restored) == self.state["backup"]["files"], "prepared restore drift")
                restored.rename(data)
            require(inventory(data) == self.state["backup"]["files"], "restored data checksum drift")
            self.state["preserved_failed_data"] = str(quarantine)
            self.state["replacement_attempted"] = False
            self.save()
        if old["Name"].lstrip("/") != name:
            self.docker("rename", self.state["old_id"], name)
        target = Path(self.state["old_native_target"])
        require(all(sha256(target / n) == h for n, h in self.state["old_native_hashes"].items()),
                "original native binaries changed; use the private old-native snapshot")
        if Path(self.state["current_link"]).resolve() != target:
            self.set_pointer(target)
        self.restore_configs()
        self.docker("start", self.state["old_id"])
        if "baseline" in self.state:
            self.wait_baseline()
        self.start_services()
        self.state["phase"] = "rolled_back"
        self.save()

    def deploy(self, image, native, receipt):
        require(self.state["phase"] == "backed_up", "deploy requires a verified cold backup")
        self.identity()
        self.assert_stopped()
        self.verify_backup()
        require(self.state["backup"].get("engine_restore_verified"), "real-engine backup rehearsal missing")
        require(re.fullmatch(r"sha256:[0-9a-f]{64}", image), "candidate must use immutable image ID")
        proof = json.loads(receipt.read_text())
        require(proof.get("passed") is True and proof.get("image_id") == image, "candidate acceptance receipt mismatch")
        native = native.resolve(strict=True)
        for name in ("helixir", "helixir-mcp", "libonnxruntime.1.23.2.dylib"):
            require(sha256(native / name) == proof["native_files"][name], "native candidate checksum mismatch")
        require(proof.get("evidence"), "acceptance receipt has no checksummed evidence")
        for evidence in proof["evidence"]:
            require(sha256(Path(evidence["path"])) == evidence["sha256"], "acceptance evidence drift")
        old = self.old()
        self.state.update(candidate_image=image, replacement_attempted=True, phase="replacing")
        self.save()
        try:
            self.docker("rename", self.state["old_id"], self.state["container"] + "-rollback-" + self.state["session_id"])
            args = clone_args(old, image, self.state["container"])
            identity = self.docker(*args).stdout.strip()
            self.state["candidate_id"] = identity
            self.save()
            self.docker("start", identity)
            self.set_pointer(native)
            self.wait_baseline()
            self.state["phase"] = "candidate_running"
            self.save()
        except BaseException:
            self.recover()
            raise

    def finish(self):
        require(self.state["phase"] == "candidate_running", "finish requires candidate_running")
        row = self.inspect(self.state["candidate_id"])
        require(row["State"]["Running"] and not row["State"]["OOMKilled"], "candidate is unhealthy")
        # Manual approved smoke writes may increase census; immutable evidence
        # and the initial exact baseline have already been checked by deploy.
        self.start_services()
        policy = self.old()["HostConfig"]["RestartPolicy"]
        self.docker("update", "--restart", policy["Name"] or "no", self.state["candidate_id"])
        self.state["phase"] = "completed"
        self.save()


def prepare(args):
    require(sys.platform == "darwin", "service lifecycle currently supports macOS launchd only")
    require(not args.directory.exists(), "session directory already exists")
    data = safe_data_path(args.data_bind)
    require(not args.directory.resolve().is_relative_to(data), "session must be outside the database bind")
    require(args.current_link.is_symlink(), "current-link must be a symlink")
    require(re.fullmatch(r"http://(?:127\.0\.0\.1|localhost):[0-9]+", args.base_url), "base URL must be explicit loopback HTTP")
    context = run(["docker", "context", "show"]).stdout.strip()
    old = json.loads(run(["docker", "--context", context, "inspect", args.container]).stdout)[0]
    require(old["State"]["Running"] and not old["State"]["OOMKilled"], "current production is not healthy/running")
    clone_args(old, old["Image"], args.container)  # Reject unsupported clone shapes before outage.
    require(old["Mounts"][0]["Source"] == str(data), "data bind does not match exact container")
    args.directory.mkdir(parents=True, mode=0o700)
    target = args.current_link.resolve(strict=True)
    shutil.copytree(target, args.directory / "old-native", symlinks=True)
    services = []
    for path in args.service_plist:
        require(not path.is_symlink(), "service plist symlink refused")
        record = plistlib.loads(path.read_bytes())
        require(record["Label"].startswith("com.helixir."), "non-Helixir service refused")
        shutil.copy2(path, args.directory / path.name)
        services.append({"label": record["Label"], "path": str(path), "sha256": sha256(path), "loaded": False})
    services.sort(key=lambda row: (row["label"] == "com.helixir.gateway", row["label"] != "com.helixir.watchdog"))
    require(len({row["label"] for row in services}) == len(services), "duplicate service definition")
    configurations = []
    for index, path in enumerate(args.config_file):
        require(path.is_absolute() and path.is_file() and not path.is_symlink(), "invalid configuration file")
        name = f"old-config-{index}"
        shutil.copy2(path, args.directory / name)
        (args.directory / name).chmod(0o600)
        configurations.append({"path": str(path), "backup": name, "sha256": sha256(path)})
    state = {"format_version": 1, "phase": "preparing", "session_id": args.directory.name,
             "container": args.container, "old_id": old["Id"], "old_image": old["Image"],
             "context": context, "daemon_id": run(["docker", "--context", context, "info", "--format", "{{.ID}}"]).stdout.strip(),
             "data_bind": str(data), "current_link": str(args.current_link), "old_native_target": str(target),
             "old_native_hashes": {name: sha256(target / name) for name in ("helixir", "helixir-mcp")},
             "base_url": args.base_url, "services": services, "config_files": configurations}
    atomic_json(args.directory / "old-container.json", old)
    atomic_json(args.directory / "state.json", state)
    session = Session(args.directory)
    for service in session.state["services"]:
        service["loaded"] = session.service_loaded(service)
    session.save()
    session.docker("image", "save", "-o", str(args.directory / "old-image.tar"), old["Image"], timeout=180)
    session.state["old_image_export_sha256"] = sha256(args.directory / "old-image.tar")
    session.state["phase"] = "prepared"
    session.save()
    return session


@contextmanager
def locked(directory):
    with (directory / "session.lock").open("a") as lock:
        os.chmod(directory / "session.lock", 0o600)
        fcntl.flock(lock, fcntl.LOCK_EX | fcntl.LOCK_NB)
        yield


def main():
    os.umask(0o077)
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("command", choices=["prepare", "status", "quiesce", "backup", "rehearse", "deploy", "finish", "rollback"])
    parser.add_argument("--directory", required=True, type=Path)
    parser.add_argument("--confirm", help="Required for mutations: exact session directory name")
    parser.add_argument("--container")
    parser.add_argument("--data-bind", type=Path)
    parser.add_argument("--current-link", type=Path)
    parser.add_argument("--base-url")
    parser.add_argument("--service-plist", type=Path, action="append", default=[])
    parser.add_argument("--config-file", type=Path, action="append", default=[])
    parser.add_argument("--image")
    parser.add_argument("--native-dir", type=Path)
    parser.add_argument("--receipt", type=Path)
    args = parser.parse_args()
    require(args.directory.is_absolute(), "session directory must be absolute")
    if args.command == "prepare":
        require(all((args.container, args.data_bind, args.current_link, args.base_url)), "prepare arguments incomplete")
        session = prepare(args)
    else:
        session = Session(args.directory)
        with locked(session.directory):
            if args.command != "status":
                require(args.confirm == session.state["session_id"], "exact session confirmation required")
            if args.command == "deploy":
                require(all((args.image, args.native_dir, args.receipt)), "deploy arguments incomplete")
                session.deploy(args.image, args.native_dir, args.receipt)
            elif args.command == "rollback":
                session.recover()
            elif args.command != "status":
                getattr(session, args.command)()
    print(json.dumps({"phase": session.state["phase"], "session": str(session.directory)}))


if __name__ == "__main__":
    try:
        main()
    except Exception as error:
        print(f"maintenance stopped: {type(error).__name__}: {error}", file=sys.stderr)
        raise SystemExit(1)
