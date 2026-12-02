//! Read-only watchdog ownership projection for managed and detached processes.

use super::*;

#[derive(Debug, PartialEq, Eq)]
enum ServiceState {
    #[cfg(any(target_os = "macos", target_os = "linux", test))]
    Running(u32),
    #[cfg(any(target_os = "macos", target_os = "linux", test))]
    Stopped(String),
    NotInstalled,
}

#[cfg(any(target_os = "macos", test))]
fn parse_launchd_status(
    success: bool,
    stdout: &str,
    stderr: &str,
    installed: bool,
) -> Result<ServiceState> {
    if !success {
        if stderr.contains("Could not find service")
            || stderr.contains("Could not find specified service")
        {
            return Ok(if installed {
                ServiceState::Stopped("not loaded".into())
            } else {
                ServiceState::NotInstalled
            });
        }
        anyhow::bail!("launchd status unavailable: {}", stderr.trim());
    }
    // launchctl may include nested resource counters containing `state`/`pid`.
    // Only inspect the direct properties of this exact service label.
    let mut depth = 0_i32;
    let mut state = None;
    let mut pid = None;
    for line in stdout.lines() {
        let line = line.trim();
        if depth == 1 {
            if let Some(value) = line.strip_prefix("state = ") {
                state = Some(value);
            }
            if let Some(value) = line.strip_prefix("pid = ") {
                pid = value.parse::<u32>().ok().filter(|pid| *pid > 0);
            }
        }
        depth += i32::from(line.ends_with('{')) - i32::from(line == "}");
    }
    match (state, pid) {
        (Some("running"), Some(pid)) => Ok(ServiceState::Running(pid)),
        (Some("running"), None) | (None, _) => {
            anyhow::bail!("launchd returned incomplete watchdog state")
        }
        (Some(state), _) => Ok(ServiceState::Stopped(state.into())),
    }
}

#[cfg(any(target_os = "linux", test))]
fn parse_systemd_status(success: bool, stdout: &str, stderr: &str) -> Result<ServiceState> {
    let property = |name: &str| stdout.lines().find_map(|line| line.strip_prefix(name));
    // Unit state is authoritative even when systemctl reports "no such unit"
    // with a nonzero exit code. A bus/permission failure has no LoadState.
    if property("LoadState=") == Some("not-found") {
        return Ok(ServiceState::NotInstalled);
    }
    if !success {
        anyhow::bail!("systemd status unavailable: {}", stderr.trim());
    }
    match property("LoadState=") {
        Some("not-found") => Ok(ServiceState::NotInstalled),
        Some("loaded") => {
            let active = property("ActiveState=").context("systemd omitted ActiveState")?;
            let sub = property("SubState=").context("systemd omitted SubState")?;
            if active == "active" && sub == "running" {
                let pid = property("MainPID=")
                    .and_then(|value| value.parse::<u32>().ok())
                    .filter(|pid| *pid > 0)
                    .context("systemd omitted a valid watchdog MainPID")?;
                Ok(ServiceState::Running(pid))
            } else {
                Ok(ServiceState::Stopped(format!("{active}/{sub}")))
            }
        }
        Some(other) => anyhow::bail!("systemd watchdog load state: {other}"),
        None => anyhow::bail!("systemd omitted watchdog LoadState"),
    }
}

#[cfg(target_os = "macos")]
fn managed_watchdog_status() -> Result<(&'static str, ServiceState)> {
    let home = std::env::var("HOME").context("HOME not set")?;
    let installed = Path::new(&home)
        .join("Library/LaunchAgents/com.helixir.watchdog.plist")
        .exists();
    // SAFETY: getuid has no preconditions and selects our own GUI domain.
    let uid = unsafe { libc::getuid() };
    let output = Command::new("launchctl")
        .args(["print", &format!("gui/{uid}/com.helixir.watchdog")])
        .output()
        .context("query launchd watchdog status")?;
    Ok((
        "launchd",
        parse_launchd_status(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
            installed,
        )?,
    ))
}

#[cfg(target_os = "linux")]
fn managed_watchdog_status() -> Result<(&'static str, ServiceState)> {
    let output = Command::new("systemctl")
        .args([
            "--user",
            "show",
            "helixir-watchdog.service",
            "--property=LoadState,ActiveState,SubState,MainPID",
        ])
        .output()
        .context("query systemd watchdog status")?;
    Ok((
        "systemd user",
        parse_systemd_status(
            output.status.success(),
            &String::from_utf8_lossy(&output.stdout),
            &String::from_utf8_lossy(&output.stderr),
        )?,
    ))
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
fn managed_watchdog_status() -> Result<(&'static str, ServiceState)> {
    Ok(("unsupported platform", ServiceState::NotInstalled))
}

fn service_summary(manager: &str, state: &ServiceState) -> String {
    match state {
        #[cfg(any(target_os = "macos", target_os = "linux", test))]
        ServiceState::Running(pid) => format!("running ({manager}, pid={pid})"),
        #[cfg(any(target_os = "macos", target_os = "linux", test))]
        ServiceState::Stopped(reason) => format!("installed, stopped ({manager}: {reason})"),
        ServiceState::NotInstalled => format!("not installed ({manager})"),
    }
}

fn detached_summary(state: Option<&serde_json::Value>, alive: impl Fn(i32) -> bool) -> String {
    let Some(state) = state else {
        return "absent (no pid file)".into();
    };
    let pid = state
        .get("pid")
        .and_then(serde_json::Value::as_i64)
        .and_then(|pid| i32::try_from(pid).ok())
        .filter(|pid| *pid > 0)
        .unwrap_or(0);
    let status = if pid > 0 && alive(pid) {
        "running"
    } else {
        "STALE (process gone)"
    };
    format!("{status} (pid={pid})")
}

/// Inspect both service-manager and legacy detached ownership without DB access.
pub(crate) fn watch_status() -> Result<()> {
    let managed = managed_watchdog_status();
    match &managed {
        Ok((manager, state)) => println!("watch service: {}", service_summary(manager, state)),
        Err(error) => println!("watch service: UNKNOWN ({error})"),
    }
    println!(
        "watch detached: {}",
        detached_summary(read_pid_state("watch").as_ref(), is_alive)
    );
    println!(
        "  journal: {}",
        helixir::agents::hygieia::journal_path().display()
    );
    managed.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchd_running_without_detached_pid_file() {
        let output = "gui/501/com.helixir.watchdog = {\n state = running\n pid = 42\n}";
        let state = parse_launchd_status(true, output, "", true).unwrap();
        assert_eq!(state, ServiceState::Running(42));
        assert!(service_summary("launchd", &state).contains("running (launchd, pid=42)"));
    }

    #[test]
    fn launchd_absent_and_installed_stopped_are_distinct() {
        for (installed, expected) in [
            (false, ServiceState::NotInstalled),
            (true, ServiceState::Stopped("not loaded".into())),
        ] {
            assert_eq!(
                parse_launchd_status(false, "", "Could not find service", installed).unwrap(),
                expected
            );
        }
        assert_eq!(
            parse_launchd_status(true, "service = {\nstate = waiting\n}", "", true).unwrap(),
            ServiceState::Stopped("waiting".into())
        );
    }

    #[test]
    fn launchd_errors_or_nested_pid_cannot_look_running() {
        assert!(parse_launchd_status(false, "", "Permission denied", true).is_err());
        for output in [
            "",
            "service = {\nstate = running\npid = 0\n}",
            "service = {\nresources = {\nstate = running\npid = 42\n}\n}",
        ] {
            assert!(parse_launchd_status(true, output, "", true).is_err());
        }
    }

    #[test]
    fn systemd_running_without_detached_pid_file() {
        let output = "MainPID=73\nLoadState=loaded\nSubState=running\nActiveState=active\n";
        assert_eq!(
            parse_systemd_status(true, output, "").unwrap(),
            ServiceState::Running(73)
        );
    }

    #[test]
    fn systemd_absent_stopped_and_failed_are_distinct() {
        assert_eq!(
            parse_systemd_status(true, "LoadState=not-found", "").unwrap(),
            ServiceState::NotInstalled
        );
        assert_eq!(
            parse_systemd_status(false, "LoadState=not-found", "Unit not found").unwrap(),
            ServiceState::NotInstalled
        );
        for (active, sub) in [
            ("inactive", "dead"),
            ("failed", "failed"),
            ("active", "exited"),
        ] {
            let output =
                format!("LoadState=loaded\nActiveState={active}\nSubState={sub}\nMainPID=0");
            assert_eq!(
                parse_systemd_status(true, &output, "").unwrap(),
                ServiceState::Stopped(format!("{active}/{sub}"))
            );
        }
    }

    #[test]
    fn systemd_manager_failure_or_incomplete_output_is_unknown() {
        assert!(parse_systemd_status(false, "", "Failed to connect to bus").is_err());
        for output in [
            "",
            "LoadState=error",
            "LoadState=loaded\nActiveState=active\nSubState=running\nMainPID=0",
            "LoadState=loaded\nActiveState=active",
        ] {
            assert!(parse_systemd_status(true, output, "").is_err());
        }
    }

    #[test]
    fn detached_running_stale_missing_and_invalid_pid_are_distinct() {
        use serde_json::json;
        assert_eq!(detached_summary(None, |_| true), "absent (no pid file)");
        assert_eq!(
            detached_summary(Some(&json!({"pid":42})), |_| true),
            "running (pid=42)"
        );
        assert_eq!(
            detached_summary(Some(&json!({"pid":42})), |_| false),
            "STALE (process gone) (pid=42)"
        );
        for state in [
            json!({}),
            json!({"pid":-1}),
            json!({"pid": i64::MAX}),
            json!({"pid":"42"}),
        ] {
            assert_eq!(
                detached_summary(Some(&state), |_| panic!("invalid PID must never be probed")),
                "STALE (process gone) (pid=0)"
            );
        }
    }
}
