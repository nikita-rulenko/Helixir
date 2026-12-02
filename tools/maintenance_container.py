"""Lossless cloning of the supported local-bind maintenance container shape."""


def require(condition, message):
    if not condition:
        raise ValueError(message)


def clone_args(old, image, name):
    """Clone only the supported local-bind shape, preserving runtime limits."""
    host, config = old["HostConfig"], old["Config"]
    require(not host.get("Privileged") and host["NetworkMode"] == "bridge", "unsupported container privilege/network")
    require(len(old["Mounts"]) == 1 and old["Mounts"][0]["Type"] == "bind"
            and old["Mounts"][0]["Destination"] == "/data", "only one local /data bind is supported")
    require(len(config.get("Entrypoint") or []) <= 1, "multi-argument entrypoint is unsupported")
    unsupported = ("CapAdd", "CapDrop", "SecurityOpt", "Devices", "DeviceRequests", "Ulimits",
                   "CpuQuota", "CpuPeriod", "CpusetCpus", "MemoryReservation", "MemorySwappiness",
                   "PidsLimit", "ReadonlyRootfs", "Tmpfs", "ExtraHosts", "Dns", "Init", "UsernsMode", "AutoRemove")
    require(not any(host.get(key) for key in unsupported), "unsupported host options; refusing a lossy clone")
    require(not config.get("Healthcheck"), "custom healthcheck requires explicit clone support")
    args = ["create", "--name", name, "--restart", "no", "--memory", str(host["Memory"]),
            "--memory-swap", str(host["MemorySwap"])]
    for bind in host["Binds"]:
        args += ["--volume", bind]
    for port, bindings in (host.get("PortBindings") or {}).items():
        for binding in bindings:
            prefix = (binding["HostIp"] + ":") if binding["HostIp"] else ""
            args += ["--publish", prefix + binding["HostPort"] + ":" + port]
    for value in config.get("Env") or []:
        args += ["--env", value]
    log = host.get("LogConfig") or {}
    if log.get("Type"):
        args += ["--log-driver", log["Type"]]
    for key, value in log.get("Config", {}).items():
        args += ["--log-opt", key + "=" + value]
    for key, value in (config.get("Labels") or {}).items():
        if key.startswith("com.docker.compose."):
            args += ["--label", key + "=" + value]
    for key, option in (("User", "--user"), ("WorkingDir", "--workdir")):
        if config.get(key):
            args += [option, config[key]]
    if host.get("NanoCpus"):
        args += ["--cpus", str(host["NanoCpus"] / 1_000_000_000)]
    if config.get("Entrypoint"):
        args += ["--entrypoint", config["Entrypoint"][0]]
    return args + [image] + (config.get("Cmd") or [])
