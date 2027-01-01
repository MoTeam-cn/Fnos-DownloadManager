//! Linux orphan guard for the aria2 sidecar.
//!
//! fnOS stops the app with SIGTERM and may SIGKILL it after a timeout. Without
//! PR_SET_PDEATHSIG a sidecar can survive as a PPID=1 orphan and keep overwriting the shared
//! `aria2.session` with stale in-memory state. This module arms the parent-death signal on
//! Linux and reaps any pre-existing orphan that still points at the same runtime config.

use std::path::Path;

#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::process::Command;

    const PR_SET_PDEATHSIG: i32 = 1;
    const SIGTERM: i32 = 15;
    const SIGKILL: i32 = 9;

    unsafe extern "C" {
        fn prctl(option: i32, ...) -> i32;
        fn getppid() -> i32;
        fn kill(pid: i32, sig: i32) -> i32;
    }

    /// Ask the kernel to send SIGTERM to the child if this process dies (including SIGKILL).
    pub(super) fn arm(command: &mut Command) {
        use std::os::unix::process::CommandExt;
        let parent = std::process::id() as i32;
        // SAFETY: pre_exec runs in the forked child before exec. It only calls
        // async-signal-safe syscalls and captures plain integers.
        unsafe {
            command.pre_exec(move || {
                if prctl(PR_SET_PDEATHSIG, SIGTERM) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                // The parent may have died between fork and prctl; never linger as an orphan.
                if getppid() != parent {
                    return Err(std::io::Error::from_raw_os_error(1));
                }
                Ok(())
            });
        }
    }

    /// Parse `ppid` from `/proc/<pid>/stat`; `comm` may contain spaces and parentheses.
    fn stat_ppid(stat: &str) -> Option<i32> {
        let (_, tail) = stat.rsplit_once(')')?;
        let mut fields = tail.split_whitespace();
        fields.next()?; // state
        fields.next()?.parse().ok()
    }

    /// Whether argv is `aria2-next --conf-path <conf>` (raw or canonicalized path).
    fn uses_conf(argv: &[String], raw: &str, canonical: &str) -> bool {
        argv.windows(2).any(|pair| {
            pair[0] == "--conf-path"
                && (pair[1] == raw
                    || pair[1] == canonical
                    || std::fs::canonicalize(&pair[1])
                        .map(|path| path.to_string_lossy() == canonical)
                        .unwrap_or(false))
        })
    }

    fn read_cmdline(pid: i32) -> Option<Vec<String>> {
        let raw = std::fs::read(format!("/proc/{pid}/cmdline")).ok()?;
        let args = raw
            .split(|byte| *byte == 0)
            .filter(|part| !part.is_empty())
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect::<Vec<_>>();
        if args.is_empty() {
            None
        } else {
            Some(args)
        }
    }

    /// Terminate PPID=1 aria2 processes that still use this app's runtime conf. Live sidecars
    /// have a real parent and are left alone.
    pub(super) fn reap(conf_path: &Path) {
        let raw = conf_path.to_string_lossy().into_owned();
        let canonical = std::fs::canonicalize(conf_path)
            .map(|path| path.to_string_lossy().into_owned())
            .unwrap_or_else(|_| raw.clone());
        let mut orphans = Vec::new();
        let Ok(entries) = std::fs::read_dir("/proc") else {
            return;
        };
        for entry in entries.flatten() {
            let Some(pid) = entry.file_name().to_string_lossy().parse::<i32>().ok() else {
                continue;
            };
            if pid == std::process::id() as i32 {
                continue;
            }
            let Ok(stat) = std::fs::read_to_string(format!("/proc/{pid}/stat")) else {
                continue;
            };
            if stat_ppid(&stat) != Some(1) {
                continue;
            }
            let Some(argv) = read_cmdline(pid) else {
                continue;
            };
            if uses_conf(&argv, &raw, &canonical) {
                orphans.push(pid);
            }
        }
        if orphans.is_empty() {
            return;
        }
        tracing::warn!(
            ?orphans,
            "reaping orphan aria2 processes sharing the runtime config"
        );
        for &pid in &orphans {
            // SAFETY: plain syscall; best-effort signal to a verified orphan.
            unsafe {
                kill(pid, SIGTERM);
            }
        }
        for _ in 0..20 {
            if orphans
                .iter()
                .all(|pid| !Path::new(&format!("/proc/{pid}")).exists())
            {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        for &pid in &orphans {
            if Path::new(&format!("/proc/{pid}")).exists() {
                tracing::warn!(pid, "orphan aria2 ignored SIGTERM; sending SIGKILL");
                // SAFETY: same verified orphan; last-resort kill.
                unsafe {
                    kill(pid, SIGKILL);
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) mod tests {
        use super::*;

        #[test]
        fn stat_ppid_handles_spaces_and_parens_in_comm() {
            let stat = "123 (aria2 (next)) S 1 2 3 4 5";
            assert_eq!(stat_ppid(stat), Some(1));
            let stat = "123 (aria2) R 456 789";
            assert_eq!(stat_ppid(stat), Some(456));
            assert_eq!(stat_ppid("garbage"), None);
        }

        #[test]
        fn uses_conf_matches_pair_not_prefix() {
            let argv = |args: &[&str]| args.iter().map(|s| s.to_string()).collect::<Vec<_>>();
            assert!(uses_conf(
                &argv(&["aria2-next", "--conf-path", "/data/aria2.conf"]),
                "/data/aria2.conf",
                "/data/aria2.conf"
            ));
            assert!(!uses_conf(
                &argv(&["aria2-next", "--conf-path", "/other/aria2.conf"]),
                "/data/aria2.conf",
                "/data/aria2.conf"
            ));
            assert!(!uses_conf(
                &argv(&["aria2-next", "--conf-path"]),
                "/data/aria2.conf",
                "/data/aria2.conf"
            ));
        }
    }
}

/// Arm PR_SET_PDEATHSIG on Linux; no-op elsewhere (the sidecar has kill_on_drop on Windows).
pub(super) fn arm_parent_death_signal(command: &mut tokio::process::Command) {
    #[cfg(target_os = "linux")]
    linux::arm(command.as_std_mut());
    #[cfg(not(target_os = "linux"))]
    let _ = command;
}

/// Reap PPID=1 aria2 processes sharing our runtime conf (Linux only).
pub(super) fn reap_orphan_aria2(conf_path: &Path) {
    #[cfg(target_os = "linux")]
    linux::reap(conf_path);
    #[cfg(not(target_os = "linux"))]
    let _ = conf_path;
}
