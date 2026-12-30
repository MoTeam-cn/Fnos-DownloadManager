//! Compile-time build metadata for GET /api/system (About page).
//!
//! Emits MODL_BUILD_SHA, MODL_BUILD_DATE and MODL_BUILD_TARGET via cargo:rustc-env:
//! - SHA: git rev-parse --short=12 HEAD, overridable with MODL_BUILD_SHA; "unknown" without git.
//! - date: git log -1 --format=%cI (RFC3339), overridable with MODL_BUILD_DATE; falls back to
//!   the UTC time of this build when git history is unavailable.
//! - target: Cargo TARGET triple (build.rs runs on the host even for cross-compiles).
//!
//! Rebuilds are triggered by .git/HEAD, the current branch ref and packed-refs, so a new commit
//! changes the embedded SHA/date without touching any source file.

use std::env;
use std::path::PathBuf;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=MODL_BUILD_SHA");
    println!("cargo:rerun-if-env-changed=MODL_BUILD_DATE");
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");

    watch_git_metadata();

    let sha = env_override("MODL_BUILD_SHA")
        .or_else(|| git_output(&["rev-parse", "--short=12", "HEAD"]))
        .or_else(|| {
            env_override("SOURCE_DATE_EPOCH").map(|epoch| format!("source-date-{}", epoch.trim()))
        })
        .map(|value| sanitize(&value))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    let date = env_override("MODL_BUILD_DATE")
        .or_else(|| git_output(&["log", "-1", "--format=%cI"]))
        .or_else(|| env_override("SOURCE_DATE_EPOCH").and_then(|epoch| rfc3339_from_unix(&epoch)))
        .map(|value| sanitize(&value))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(now_utc_rfc3339);
    let target = env::var("TARGET")
        .ok()
        .map(|value| sanitize(&value))
        .filter(|value| !value.is_empty())
        .unwrap_or_else(|| "unknown".to_string());

    println!("cargo:rustc-env=MODL_BUILD_SHA={sha}");
    println!("cargo:rustc-env=MODL_BUILD_DATE={date}");
    println!("cargo:rustc-env=MODL_BUILD_TARGET={target}");
}

fn env_override(name: &str) -> Option<String> {
    env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn sanitize(value: &str) -> String {
    value
        .chars()
        .filter(|ch| !ch.is_control())
        .take(200)
        .collect::<String>()
        .trim()
        .to_string()
}

fn git_output(args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .args(args)
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if text.is_empty() {
        None
    } else {
        Some(text)
    }
}

/// Watch the files that change when HEAD moves: .git/HEAD, the current branch ref and packed-refs.
fn watch_git_metadata() {
    let Ok(output) = Command::new("git")
        .args(["rev-parse", "--absolute-git-dir"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
    else {
        return;
    };
    if !output.status.success() {
        return;
    }
    let git_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
    let mut files = vec![git_dir.join("HEAD"), git_dir.join("packed-refs")];
    if let Ok(head) = std::fs::read_to_string(git_dir.join("HEAD")) {
        if let Some(reference) = head.trim().strip_prefix("ref: ") {
            files.push(git_dir.join(reference));
        }
    }
    for path in files {
        if path.is_file() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
}

fn now_utc_rfc3339() -> String {
    let seconds = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0);
    rfc3339_from_unix(&seconds.to_string()).unwrap_or_else(|| "1970-01-01T00:00:00Z".to_string())
}

fn rfc3339_from_unix(raw: &str) -> Option<String> {
    let seconds: i64 = raw.trim().parse().ok()?;
    let days = seconds.div_euclid(86_400);
    let secs_of_day = seconds.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;
    Some(format!(
        "{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z"
    ))
}

/// Howard Hinnant's civil_from_days: days since 1970-01-01 -> (year, month, day).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}
