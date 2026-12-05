//! Optional background update notifications.
//!
//! Veloce never runs a resident daemon. Instead, when the user picks a schedule in
//! Preferences, this module installs a small check script plus a `systemd --user`
//! service/timer pair; disabling the schedule stops and removes them again.

use crate::model::NotifyInterval;
use anyhow::{Context, Result, anyhow};
use std::path::{Path, PathBuf};
use std::process::Command;

const SCRIPT: &str = include_str!("../scripts/veloce-check-updates.sh");
const UNIT_NAME: &str = "veloce-update-check";

fn home_dir() -> Result<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .ok_or_else(|| anyhow!("HOME is not set"))
}

fn data_home() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .unwrap_or(home_dir()?.join(".local/share")))
}

fn config_home() -> Result<PathBuf> {
    Ok(std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .unwrap_or(home_dir()?.join(".config")))
}

fn script_path() -> Result<PathBuf> {
    Ok(data_home()?.join("veloce").join("veloce-check-updates.sh"))
}

fn unit_dir() -> Result<PathBuf> {
    Ok(config_home()?.join("systemd").join("user"))
}

/// systemd `OnCalendar=` expression for a schedule (`None` for `Off`).
pub fn calendar_expr(interval: NotifyInterval) -> Option<&'static str> {
    match interval {
        NotifyInterval::Off => None,
        NotifyInterval::Daily => Some("daily"),
        NotifyInterval::Weekly => Some("weekly"),
        NotifyInterval::Monthly => Some("monthly"),
    }
}

/// Quotes a path for a systemd `ExecStart=` line (double quotes, with `\`, `"` and `%` escaped).
fn quote_exec(path: &Path) -> String {
    let raw = path.to_string_lossy();
    let escaped = raw
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('%', "%%");
    format!("\"{escaped}\"")
}

pub fn render_service(script: &Path) -> String {
    format!(
        "[Unit]\n\
         Description=Check for available Fedora RPM updates (Veloce)\n\
         \n\
         [Service]\n\
         Type=oneshot\n\
         ExecStart=/usr/bin/env bash {}\n",
        quote_exec(script)
    )
}

pub fn render_timer(interval: NotifyInterval) -> Option<String> {
    let calendar = calendar_expr(interval)?;
    Some(format!(
        "[Unit]\n\
         Description=Check for Fedora RPM updates {} (Veloce)\n\
         \n\
         [Timer]\n\
         OnCalendar={calendar}\n\
         RandomizedDelaySec=1h\n\
         Persistent=true\n\
         \n\
         [Install]\n\
         WantedBy=timers.target\n",
        interval.label().to_lowercase()
    ))
}

fn systemctl(args: &[&str]) -> Result<()> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .context("failed to run systemctl (is systemd available?)")?;
    if output.status.success() {
        Ok(())
    } else {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(anyhow!(
            "systemctl --user {} failed: {}",
            args.join(" "),
            if stderr.is_empty() {
                output.status.to_string()
            } else {
                stderr
            }
        ))
    }
}

fn write_file(path: &Path, contents: &str, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    std::fs::write(path, contents).with_context(|| format!("failed to write {}", path.display()))?;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))?;
    Ok(())
}

/// Applies the schedule: installs/updates the units and enables the timer, or disables and
/// removes everything for `Off`. Blocking; call from a worker thread.
pub fn apply(interval: NotifyInterval) -> Result<String> {
    let units = unit_dir()?;
    let service_path = units.join(format!("{UNIT_NAME}.service"));
    let timer_path = units.join(format!("{UNIT_NAME}.timer"));
    let timer_unit = format!("{UNIT_NAME}.timer");

    let Some(timer) = render_timer(interval) else {
        // Best effort: the timer may never have been installed.
        let _ = systemctl(&["disable", "--now", &timer_unit]);
        let _ = std::fs::remove_file(&timer_path);
        let _ = std::fs::remove_file(&service_path);
        let _ = std::fs::remove_file(script_path()?);
        let _ = systemctl(&["daemon-reload"]);
        return Ok("Update notifications turned off".into());
    };

    let script = script_path()?;
    write_file(&script, SCRIPT, 0o755)?;
    write_file(&service_path, &render_service(&script), 0o644)?;
    write_file(&timer_path, &timer, 0o644)?;
    systemctl(&["daemon-reload"])?;
    // `enable --now` does not pick up a changed OnCalendar on an already-running timer.
    systemctl(&["enable", &timer_unit])?;
    systemctl(&["restart", &timer_unit])?;
    Ok(format!(
        "Update notifications set to {}",
        interval.label().to_lowercase()
    ))
}

/// Reads the schedule currently installed on disk (used to reflect reality in Preferences).
pub fn installed_interval() -> NotifyInterval {
    let Ok(dir) = unit_dir() else {
        return NotifyInterval::Off;
    };
    let Ok(text) = std::fs::read_to_string(dir.join(format!("{UNIT_NAME}.timer"))) else {
        return NotifyInterval::Off;
    };
    NotifyInterval::ALL
        .into_iter()
        .find(|i| {
            calendar_expr(*i).is_some_and(|c| text.lines().any(|l| l == format!("OnCalendar={c}")))
        })
        .unwrap_or(NotifyInterval::Off)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_intervals_to_calendar_expressions() {
        assert_eq!(calendar_expr(NotifyInterval::Off), None);
        assert_eq!(calendar_expr(NotifyInterval::Daily), Some("daily"));
        assert_eq!(calendar_expr(NotifyInterval::Weekly), Some("weekly"));
        assert_eq!(calendar_expr(NotifyInterval::Monthly), Some("monthly"));
    }

    #[test]
    fn renders_persistent_timer_only_when_enabled() {
        assert!(render_timer(NotifyInterval::Off).is_none());
        let timer = render_timer(NotifyInterval::Weekly).unwrap();
        assert!(timer.contains("OnCalendar=weekly\n"));
        assert!(timer.contains("Persistent=true"));
        assert!(timer.contains("WantedBy=timers.target"));
    }

    #[test]
    fn service_quotes_script_path_safely() {
        let svc = render_service(Path::new("/home/a b/50%/we\"ird/check.sh"));
        assert!(svc.contains("ExecStart=/usr/bin/env bash \"/home/a b/50%%/we\\\"ird/check.sh\"\n"));
        assert!(svc.contains("Type=oneshot"));
    }

    #[test]
    fn embedded_script_is_the_dnf5_checker() {
        assert!(SCRIPT.starts_with("#!/usr/bin/env bash"));
        assert!(SCRIPT.contains("dnf5 check-update"));
    }
}
