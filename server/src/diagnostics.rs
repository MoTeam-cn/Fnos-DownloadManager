//! Diagnostics support: redaction, log-file discovery/tailing and the redacted support bundle.
//!
//! The bundle is a plain ZIP (stored/deflated entries, no encryption) with a single root folder
//! 'modl-diagnostics-<UTC stamp>/'. It contains a summary, redacted settings, the in-memory debug
//! log ring, and tail slices of the server/app log files that are available in the data directory.
//! Total size is capped at 8 MiB (MAX_BUNDLE_BYTES) and each log file contributes at most the
//! last 512 KiB; the byte budget is enforced while the archive is assembled.
//!
//! Redaction runs on every dynamic text before it enters the ring or the bundle. Secrets are
//! never read from the database or key files in the first place: the bundle only contains an
//! allow-listed settings projection, ring entries and text log tails.

use std::fs::{self, File};
use std::io::{Cursor, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::UNIX_EPOCH;

use regex_lite::{Captures, Regex};
use serde::{Deserialize, Serialize};
use serde_json::json;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

use crate::clock::format_rfc3339;
use crate::debug_logs::{DebugLogEntry, DebugLogStats};
use crate::handlers::system::SystemInfo;
use crate::settings::AppSettings;

/// Hard upper bound for a diagnostic bundle download.
pub const MAX_BUNDLE_BYTES: usize = 8 * 1024 * 1024;
/// Longest tail kept from a single server/app log file.
pub const MAX_LOG_TAIL_BYTES: usize = 512 * 1024;
/// At most this many log files are tailed into one bundle (newest / most relevant first).
pub const MAX_LOG_FILES: usize = 6;
/// Cap for the exported in-memory debug log text.
pub const MAX_RING_EXPORT_BYTES: usize = 2_500_000;
const MAX_DISCOVERED_LOG_FILES: usize = 32;
const MIN_LOG_TAIL_BYTES: usize = 4 * 1024;
const META_RESERVE: usize = 64 * 1024;
const MIN_BUNDLE_BUDGET: usize = 256 * 1024;

// -- Redaction ----------------------------------------------------------------

static AUTH_HEADER_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b(authorization|proxy-authorization|cookie|set-cookie|x-api-key|x-auth-token)\s*:\s*[^\r\n]+"##)
        .expect("valid auth header redaction regex")
});
static BEARER_RE: LazyLock<Regex> = LazyLock::new(|| {
    // A bearer token is either long (>= 20 chars) or short-ish but contains a digit; this keeps
    // ordinary prose such as "Bearer access JWT" readable while still catching real tokens.
    Regex::new(r##"(?i)\b(bearer)\s+([A-Za-z0-9._~+/=-]{20,}|[0-9A-Za-z._~+/=-]*[0-9][0-9A-Za-z._~+/=-]{5,})"##)
        .expect("valid bearer regex")
});
static JWT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"\beyJ[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}\.[A-Za-z0-9_-]{4,}"##)
        .expect("valid jwt regex")
});
static MDL_TOKEN_RE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r##"\bmdl_[A-Za-z0-9_-]{12,}"##).expect("valid token regex"));
static PRIVATE_KEY_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r##"-----BEGIN [A-Z0-9 ]*PRIVATE KEY-----[\s\S]*?-----END [A-Z0-9 ]*PRIVATE KEY-----"##,
    )
    .expect("valid private key regex")
});
static QUOTED_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)("?(?:access_token|refresh_token|id_token|client_secret|api_key|api-key|apikey|x-api-key|private_key|signing_key|rpc[-_]secret|rpcsecret|set-cookie|authorization|password|passwd|pwd|secret|token|cookie|session_id|sessionid|jwt)"?\s*[:=]\s*)("[^"]*"|'[^']*')"##)
        .expect("valid quoted key/value regex")
});
static UNQUOTED_KV_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b(password|passwd|pwd|secret|token|access_token|refresh_token|id_token|api_key|api-key|apikey|private_key|client_secret|authorization|cookie|set-cookie|rpc[-_]secret|rpcsecret|signing_key|session_id|sessionid|jwt)\s*([:=])(\s*)([^\s,;&"']+)"##)
        .expect("valid unquoted key/value regex")
});
static URL_USERINFO_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)\b([a-z][a-z0-9+.-]*://)[^/\s@'"<>]+@"##).expect("valid url userinfo regex")
});
static URL_QUERY_SECRET_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r##"(?i)([?&#](?:access_token|refresh_token|id_token|token|secret|password|passwd|pwd|api_key|apikey|api-key|key|auth|authorization|sign|signature|sig|code|session|sessionid|ticket|credential|rpc_secret|rpc-secret)=)[^&#\s"'<>]+"##)
        .expect("valid url query regex")
});

/// Redact credentials, tokens and sensitive URL parts from free-form text.
///
/// The function is suitable for repeated use (text is redacted before entering the ring and
/// again right before export). Ordinary diagnostics content such as file paths, versions and
/// non-sensitive URL query parameters is preserved.
pub fn redact_text(input: &str) -> String {
    if input.is_empty() {
        return String::new();
    }
    let mut text = input.to_string();
    text = AUTH_HEADER_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}: [REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = BEARER_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{} [REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = JWT_RE.replace_all(&text, "[REDACTED_JWT]").into_owned();
    text = MDL_TOKEN_RE
        .replace_all(&text, "[REDACTED_TOKEN]")
        .into_owned();
    text = PRIVATE_KEY_RE
        .replace_all(&text, "[REDACTED_PRIVATE_KEY]")
        .into_owned();
    text = QUOTED_KV_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let value = caps.get(2).map(|m| m.as_str()).unwrap_or("\"\"");
            let quote = if value.starts_with('\'') { "'" } else { "\"" };
            format!("{key}{quote}[REDACTED]{quote}")
        })
        .into_owned();
    text = UNQUOTED_KV_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            let key = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let sep = caps.get(2).map(|m| m.as_str()).unwrap_or("=");
            let spaces = caps.get(3).map(|m| m.as_str()).unwrap_or("");
            format!("{key}{sep}{spaces}[REDACTED]")
        })
        .into_owned();
    text = URL_USERINFO_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}[REDACTED]@",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text = URL_QUERY_SECRET_RE
        .replace_all(&text, |caps: &Captures<'_>| {
            format!(
                "{}[REDACTED]",
                caps.get(1).map(|m| m.as_str()).unwrap_or("")
            )
        })
        .into_owned();
    text
}

// -- Log file discovery / tailing ---------------------------------------------

/// A log file currently present in the data directory, as shown by GET /api/diagnostics/info.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct LogFileInfo {
    /// Relative name, e.g. 'modl.log' or 'logs/aria2.log'.
    pub name: String,
    pub size_bytes: u64,
    pub modified_at: Option<String>,
    /// Bytes the bundle keeps from the end of this file (0 when it is not included).
    pub tail_bytes: u64,
    /// True when this file would be tailed into the next bundle.
    pub included: bool,
}

#[derive(Debug, Clone)]
struct LogCandidate {
    name: String,
    path: PathBuf,
    size_bytes: u64,
    modified_unix: Option<i64>,
}

/// Top-level *.log / rotated *.log.* files plus logs/*.log under the data directory.
fn discover_log_candidates(data_dir: &Path) -> Vec<LogCandidate> {
    let mut found: Vec<LogCandidate> = Vec::new();
    collect_log_dir(data_dir, "", &mut found);
    let nested = data_dir.join("logs");
    let nested_is_dir = fs::symlink_metadata(&nested)
        .map(|meta| meta.file_type().is_dir())
        .unwrap_or(false);
    if nested_is_dir {
        collect_log_dir(&nested, "logs/", &mut found);
    }
    found.sort_by(|a, b| {
        let rank = |name: &str| -> u8 {
            if name == "modl.log" {
                0
            } else if name.starts_with("logs/") {
                2
            } else {
                1
            }
        };
        rank(&a.name)
            .cmp(&rank(&b.name))
            .then_with(|| b.modified_unix.cmp(&a.modified_unix))
            .then_with(|| a.name.cmp(&b.name))
    });
    found.truncate(MAX_DISCOVERED_LOG_FILES);
    found
}

fn collect_log_dir(dir: &Path, prefix: &str, out: &mut Vec<LogCandidate>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name().to_string_lossy().into_owned();
        if !is_log_file_name(&file_name) {
            continue;
        }
        let path = entry.path();
        // Never follow symlinks out of the data directory.
        let Ok(meta) = fs::symlink_metadata(&path) else {
            continue;
        };
        if !meta.file_type().is_file() {
            continue;
        }
        let modified_unix = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_secs() as i64);
        out.push(LogCandidate {
            name: format!("{prefix}{file_name}"),
            path,
            size_bytes: meta.len(),
            modified_unix,
        });
    }
}

fn is_log_file_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".log") || lower.contains(".log.")
}

/// Discover server/app log files and describe how they would be included in a bundle.
pub fn discover_log_files(data_dir: &Path) -> Vec<LogFileInfo> {
    discover_log_candidates(data_dir)
        .into_iter()
        .enumerate()
        .map(|(index, candidate)| {
            let included = index < MAX_LOG_FILES;
            LogFileInfo {
                tail_bytes: if included {
                    candidate.size_bytes.min(MAX_LOG_TAIL_BYTES as u64)
                } else {
                    0
                },
                included,
                name: candidate.name,
                size_bytes: candidate.size_bytes,
                modified_at: candidate.modified_unix.map(format_rfc3339),
            }
        })
        .collect()
}

struct TailRead {
    text: String,
    truncated: bool,
    bytes: usize,
}

/// Read at most max_bytes from the end of path; when truncated, drop the partial first line.
fn read_tail(path: &Path, max_bytes: usize) -> std::io::Result<TailRead> {
    let limit = max_bytes.max(1) as u64;
    let len = fs::symlink_metadata(path)?.len();
    let start = len.saturating_sub(limit);
    let mut file = File::open(path)?;
    if start > 0 {
        file.seek(SeekFrom::Start(start))?;
    }
    let mut buf = Vec::with_capacity(limit.min(len) as usize);
    file.take(limit).read_to_end(&mut buf)?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    let truncated = start > 0;
    if truncated {
        if let Some(pos) = text.find('\n') {
            text = text[pos + 1..].to_string();
        }
    }
    Ok(TailRead {
        bytes: buf.len(),
        text,
        truncated,
    })
}

// -- Bundle assembly -----------------------------------------------------------

/// Limits / format description exposed by GET /api/diagnostics/info.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BundleLimits {
    pub format: String,
    pub max_bytes: u64,
    pub per_file_tail_bytes: u64,
    pub max_log_files: usize,
    pub max_ring_entries: usize,
}

pub fn bundle_limits() -> BundleLimits {
    BundleLimits {
        format: "zip".to_string(),
        max_bytes: MAX_BUNDLE_BYTES as u64,
        per_file_tail_bytes: MAX_LOG_TAIL_BYTES as u64,
        max_log_files: MAX_LOG_FILES,
        max_ring_entries: crate::debug_logs::RING_CAPACITY,
    }
}

/// Everything the bundle builder needs; assembled by the handler (or a test).
pub struct BundleInput<'a> {
    pub now_unix: i64,
    pub system: &'a SystemInfo,
    pub listen_port: u16,
    pub pid: u32,
    pub data_dir: &'a Path,
    pub db_size_bytes: u64,
    pub task_meta_count: i64,
    pub settings: &'a AppSettings,
    pub authorized_dirs: &'a [String],
    /// Newest first, as returned by debug_logs::snapshot_all().
    pub ring_entries: &'a [DebugLogEntry],
    pub ring_stats: &'a DebugLogStats,
    pub max_bytes: usize,
}

/// One entry written into the archive (also used to describe the archive to the user).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct BundleFile {
    /// Path relative to the archive root folder.
    pub name: String,
    pub size_bytes: usize,
    pub truncated: bool,
    pub note: String,
}

#[derive(Debug, Clone)]
pub struct Bundle {
    pub filename: String,
    pub bytes: Vec<u8>,
    pub files: Vec<BundleFile>,
    pub warnings: Vec<String>,
}

/// Assemble the redacted ZIP diagnostics bundle, enforcing the total size budget.
pub fn build_bundle(input: &BundleInput<'_>) -> Result<Bundle, String> {
    let max_bytes = input.max_bytes.max(MIN_BUNDLE_BUDGET);
    // Reserve room for ZIP headers / worst-case deflate overhead before selecting content.
    let zip_reserve = (max_bytes / 64).clamp(16 * 1024, 256 * 1024);
    let content_budget = max_bytes.saturating_sub(zip_reserve);
    let meta_reserve = META_RESERVE.min(content_budget / 2);
    let generated_at = format_rfc3339(input.now_unix);
    let stamp: String = generated_at
        .chars()
        .filter(|c| c.is_ascii_digit())
        .take(14)
        .collect();
    let (date_part, time_part) = stamp.split_at(stamp.len().min(8));
    let root = format!("modl-diagnostics-{date_part}-{time_part}");
    let filename = format!("{root}.zip");
    let mut warnings: Vec<String> = Vec::new();

    // 1. Safe, allow-listed settings projection (no key files, no DB rows, no token secrets).
    let settings_json = json!({
        "generated_at": generated_at,
        "note": "Allow-listed settings projection. Passwords, signing keys, JWT/refresh tokens, RPC credentials and cookies are never included.",
        "settings": {
            "default_dir": input.settings.default_dir,
            "max_concurrent": input.settings.max_concurrent,
            "global_download_limit": input.settings.global_download_limit,
            "split": input.settings.split,
            "max_connection_per_server": input.settings.max_connection_per_server,
            "file_allocation": input.settings.file_allocation,
            "listen_port": input.settings.listen_port,
            "allowed_origins": input.settings.allowed_origins,
        },
        "authorized_dirs": input.authorized_dirs,
        "redaction": {
            "applied": true,
            "covers": ["authorization headers", "cookies", "bearer tokens", "JWTs", "RPC tokens", "password/secret/token fields", "URL userinfo and sensitive query parameters"],
        },
    });
    let settings_text = redact_text(
        &serde_json::to_string_pretty(&settings_json)
            .map_err(|e| format!("serialize settings: {e}"))?,
    );

    // 2. In-memory debug log ring, chronological, newest entries preferred when the cap bites.
    let ring_budget = MAX_RING_EXPORT_BYTES.min(
        content_budget
            .saturating_sub(meta_reserve)
            .saturating_sub(64 * 1024),
    );
    let (ring_text, ring_truncated, ring_lines) = render_ring_log(
        input.ring_entries,
        &generated_at,
        input.ring_stats,
        ring_budget,
    );
    if ring_truncated {
        warnings.push("内存调试日志超过导出上限，只保留了最近的部分条目".to_string());
    }

    // 3. Tails of the server/app log files that are actually available.
    let candidates = discover_log_candidates(input.data_dir);
    let total_candidates = candidates.len();
    // (archive entry name, content bytes, truncated, note)
    let mut log_sections: Vec<(String, Vec<u8>, bool, String)> = Vec::new();
    let mut remaining = content_budget
        .saturating_sub(meta_reserve)
        .saturating_sub(settings_text.len())
        .saturating_sub(ring_text.len());
    for candidate in candidates.iter().take(MAX_LOG_FILES) {
        let allowance = MAX_LOG_TAIL_BYTES.min(remaining);
        if allowance < MIN_LOG_TAIL_BYTES {
            warnings.push(format!(
                "日志文件 {} 因诊断包体积预算不足未包含",
                candidate.name
            ));
            continue;
        }
        match read_tail(&candidate.path, allowance) {
            Ok(tail) => {
                if tail.text.is_empty() {
                    continue;
                }
                let redacted = redact_text(&tail.text);
                let mut section = format!(
                    "--- tail of {} ({}) ---\n",
                    candidate.name,
                    if tail.truncated {
                        format!("last {} bytes, earlier content omitted", tail.bytes)
                    } else {
                        "complete file".to_string()
                    },
                );
                section.push_str(&redacted);
                if !section.ends_with('\n') {
                    section.push('\n');
                }
                if section.len() > remaining {
                    warnings.push(format!(
                        "日志文件 {} 超出剩余体积预算未包含",
                        candidate.name
                    ));
                    continue;
                }
                remaining = remaining.saturating_sub(section.len());
                let entry = format!("logs/{}.tail", safe_log_entry_name(&candidate.name));
                let note = format!("{} 的末尾片段", candidate.name);
                log_sections.push((entry, section.into_bytes(), tail.truncated, note));
            }
            Err(error) => {
                warnings.push(format!("读取日志文件 {} 失败：{error}", candidate.name));
            }
        }
    }
    if total_candidates > MAX_LOG_FILES {
        warnings.push(format!(
            "数据目录中共发现 {total_candidates} 个日志文件，仅包含最近 / 最相关的 {MAX_LOG_FILES} 个"
        ));
    }

    // 4. Assemble the archive entries (plain data first, metadata afterwards so the lists are final).
    let mut entries: Vec<(String, Vec<u8>)> = Vec::new();
    let mut files: Vec<BundleFile> = Vec::new();

    entries.push((
        "settings.redacted.json".to_string(),
        settings_text.into_bytes(),
    ));
    files.push(BundleFile {
        name: "settings.redacted.json".to_string(),
        size_bytes: entries[0].1.len(),
        truncated: false,
        note: "已脱敏的设置与授权目录列表".to_string(),
    });

    entries.push((
        "logs/in-memory-debug.log".to_string(),
        ring_text.into_bytes(),
    ));
    files.push(BundleFile {
        name: "logs/in-memory-debug.log".to_string(),
        size_bytes: entries.last().map(|(_, data)| data.len()).unwrap_or(0),
        truncated: ring_truncated,
        note: format!(
            "最近 {} 条内存调试日志（已合并重复项，共 {} 行）",
            input.ring_stats.count, ring_lines
        ),
    });

    for (entry_name, data, truncated, note) in log_sections {
        let size = data.len();
        entries.push((entry_name.clone(), data));
        files.push(BundleFile {
            name: entry_name,
            size_bytes: size,
            truncated,
            note,
        });
    }

    let log_infos = discover_log_files(input.data_dir);
    let summary = json!({
        "generated_at": generated_at,
        "app": "MoDL",
        "version": input.system.version,
        "build": input.system.build,
        "engine": input.system.engine,
        "runtime": {
            "started_at": input.system.started_at,
            "uptime_seconds": input.system.uptime_seconds,
            "pid": input.pid,
            "listen_port": input.listen_port,
            "data_dir": input.data_dir.display().to_string(),
            "db_size_bytes": input.db_size_bytes,
            "task_meta_count": input.task_meta_count,
            "authorized_dirs_count": input.authorized_dirs.len(),
        },
        "state": {
            "log_ring": input.ring_stats,
            "log_files": log_infos,
        },
        "bundle": {
            "format": "zip",
            "max_bytes": max_bytes,
            "content_budget_bytes": content_budget,
            "files": files,
            "warnings": warnings,
        },
    });
    let summary_text = redact_text(
        &serde_json::to_string_pretty(&summary).map_err(|e| format!("serialize summary: {e}"))?,
    );

    let mut readme = String::new();
    readme.push_str("MoDL 诊断包\n===========\n\n");
    readme.push_str(&format!("生成时间（UTC）：{generated_at}\n"));
    readme.push_str(&format!(
        "应用版本：{}（构建 {}，{}）\n",
        input.system.version, input.system.build.sha, input.system.build.date
    ));
    readme.push_str(&format!(
        "运行平台：{} / {}（{}）\n",
        input.system.build.os, input.system.build.arch, input.system.build.target
    ));
    readme.push_str(&format!(
        "下载引擎：{} {}（状态：{}）\n",
        input.system.engine.name,
        input.system.engine.version.as_deref().unwrap_or("-"),
        input.system.engine.status
    ));
    readme.push_str(&format!(
        "运行时长：{} 秒；监听端口：{}；进程 PID：{}\n",
        input.system.uptime_seconds, input.listen_port, input.pid
    ));
    readme.push_str(&format!(
        "压缩包硬上限：{} 字节；单个日志文件最多保留末尾 {} 字节，最多 {} 个日志文件。\n\n",
        max_bytes, MAX_LOG_TAIL_BYTES, MAX_LOG_FILES
    ));
    readme.push_str("包含内容\n--------\n");
    readme.push_str("- README.txt               本说明\n");
    readme.push_str("- summary.json             版本、构建、引擎、运行状态、内存日志统计、日志文件清单与文件清单\n");
    readme.push_str("- settings.redacted.json   已脱敏的设置与授权目录（allow-list 投影）\n");
    readme.push_str("- logs/in-memory-debug.log 最近的内存调试日志（时间正序；连续重复项合并，标注次数与首次时间）\n");
    readme.push_str("- logs/*.tail              可用的服务端 / 应用日志末尾片段（数据目录下的 *.log、*.log.* 与 logs/*.log）\n\n");
    readme.push_str("脱敏说明\n--------\n");
    readme.push_str("所有动态文本在进入内存日志和写入诊断包之前都会脱敏，包括：\n");
    readme.push_str(
        "- Authorization / Proxy-Authorization / Cookie / Set-Cookie / X-API-Key 等请求头的值；\n",
    );
    readme.push_str("- Bearer 凭据、JWT（eyJ...）、MoDL RPC 令牌（mdl_...）与 PEM 私钥块；\n");
    readme.push_str("- password / passwd / secret / token / access_token / refresh_token / api_key / client_secret / rpc-secret / signing_key 等键值；\n");
    readme.push_str(
        "- URL 中的 userinfo（user:pass@）以及 token、password、key、sign、code 等敏感查询参数。\n",
    );
    readme.push_str("JWT 签名密钥、数据库内容、管理员密码哈希与 RPC 凭据表不会进入诊断包。\n\n");
    readme.push_str("文件清单（未压缩大小）\n----------------------\n");
    readme.push_str("- README.txt               本说明\n");
    readme.push_str("- summary.json             版本 / 构建 / 引擎 / 运行状态 / 文件清单\n");
    for file in &files {
        readme.push_str(&format!(
            "- {:<36} {:>9} 字节{}\n",
            file.name,
            file.size_bytes,
            if file.truncated {
                "（已截断）"
            } else {
                ""
            }
        ));
    }
    if !warnings.is_empty() {
        readme.push_str("\n警告\n----\n");
        for warning in &warnings {
            readme.push_str(&format!("- {warning}\n"));
        }
    }

    let meta_total = readme.len() + summary_text.len();
    let content_total = entries.iter().map(|(_, data)| data.len()).sum::<usize>() + meta_total;
    if content_total > content_budget {
        return Err(format!(
            "diagnostic bundle content ({content_total} bytes) exceeds the reserved budget ({content_budget} bytes)"
        ));
    }

    // 5. Write the final archive. README + summary first for humans opening the zip.
    let mut ordered: Vec<(String, Vec<u8>)> = Vec::with_capacity(entries.len() + 2);
    ordered.push(("README.txt".to_string(), readme.into_bytes()));
    ordered.push(("summary.json".to_string(), summary_text.into_bytes()));
    ordered.extend(entries);

    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_directory(format!("{root}/"), options)
        .map_err(|e| format!("zip add_directory: {e}"))?;
    for (name, data) in &ordered {
        writer
            .start_file(format!("{root}/{name}"), options)
            .map_err(|e| format!("zip start_file {name}: {e}"))?;
        writer
            .write_all(data)
            .map_err(|e| format!("zip write {name}: {e}"))?;
    }
    let cursor = writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    let bytes = cursor.into_inner();
    if bytes.len() > max_bytes {
        return Err(format!(
            "diagnostic bundle is {} bytes, over the {max_bytes} byte limit",
            bytes.len()
        ));
    }

    let mut files_out: Vec<BundleFile> = Vec::new();
    files_out.push(BundleFile {
        name: "README.txt".to_string(),
        size_bytes: ordered[0].1.len(),
        truncated: false,
        note: "诊断包说明、脱敏规则与文件清单".to_string(),
    });
    files_out.push(BundleFile {
        name: "summary.json".to_string(),
        size_bytes: ordered[1].1.len(),
        truncated: false,
        note: "版本 / 构建 / 引擎 / 运行状态 / 文件清单".to_string(),
    });
    files_out.extend(files);

    Ok(Bundle {
        filename,
        bytes,
        files: files_out,
        warnings,
    })
}

/// Format the in-memory ring as text. 'entries' is newest-first; output is chronological.
/// Returns (text, truncated, line_count).
fn render_ring_log(
    entries: &[DebugLogEntry],
    generated_at: &str,
    stats: &DebugLogStats,
    cap_bytes: usize,
) -> (String, bool, usize) {
    let cap = cap_bytes.saturating_sub(1024);
    let mut rendered: Vec<String> = Vec::new();
    let mut used = 0usize;
    for entry in entries {
        let line = format_ring_entry(entry);
        if used + line.len() + 1 > cap {
            break;
        }
        used += line.len() + 1;
        rendered.push(line);
    }
    let omitted = rendered.len() < entries.len();
    let truncated = omitted || stats.dropped > 0;
    rendered.reverse();
    let mut out = String::new();
    out.push_str("# MoDL in-memory debug log\n");
    out.push_str(&format!("# generated_at: {generated_at}\n"));
    out.push_str(&format!(
        "# entries shown: {} of {}; capacity: {}; dropped: {}; total_pushed: {}\n",
        rendered.len(),
        stats.count,
        stats.capacity,
        stats.dropped,
        stats.total_pushed
    ));
    out.push_str("# format: <last seen RFC3339> <LEVEL> [<target>] <message> (x<repeat_count> since <first seen>)\n");
    for line in &rendered {
        out.push_str(line);
        out.push('\n');
    }
    let lines = rendered.len();
    (out, truncated, lines)
}

fn format_ring_entry(entry: &DebugLogEntry) -> String {
    let message = escape_log_text(&entry.message);
    let level = entry.level.to_ascii_uppercase();
    let mut line = format!("{} {level:<5} [{}] {message}", entry.at, entry.target);
    if entry.repeat_count > 1 {
        line.push_str(&format!(
            " (x{} since {})",
            entry.repeat_count, entry.first_at
        ));
    }
    line
}

fn escape_log_text(text: &str) -> String {
    text.replace('\r', "")
        .replace('\n', "\\n")
        .replace('\t', " ")
}

/// Make a log file name safe to use as a single archive path component.
fn safe_log_entry_name(name: &str) -> String {
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '.' || c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_tokens_passwords_cookies_and_jwt() {
        let jwt = "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1pbiJ9.c2lnbmF0dXJlLXNlY3JldA";
        let text = format!(
            "GET /api/x\nAuthorization: Bearer {jwt}\nCookie: session=abc123; HttpOnly\nset-cookie: sid=zzz999\npassword=hunter2 \"refresh_token\": \"rt-secret-1\" mdl_abcdefghijklmnopqrstuvwxyz0123"
        );
        let out = redact_text(&text);
        for secret in [
            jwt,
            "abc123",
            "zzz999",
            "hunter2",
            "rt-secret-1",
            "mdl_abcdefghijklmnopqrstuvwxyz0123",
        ] {
            assert!(!out.contains(secret), "secret leaked: {secret} in {out}");
        }
        assert!(out.contains("[REDACTED]"));
        assert!(out.contains("GET /api/x"));
    }

    #[test]
    fn redacts_url_userinfo_and_sensitive_query_params() {
        let out = redact_text(
            "fetch https://alice:s3cr3t@example.com/dl/file?token=tok123&name=ok&sign=sig999#access_token=abc",
        );
        for secret in ["alice", "s3cr3t", "tok123", "sig999", "=abc"] {
            assert!(!out.contains(secret), "secret leaked: {secret} in {out}");
        }
        assert!(out.contains("example.com/dl/file"), "{out}");
        assert!(out.contains("name=ok"), "{out}");
    }

    #[test]
    fn leaves_ordinary_diagnostics_text_untouched() {
        let text = "downloaded 12 files from https://example.com/releases/file.zip?page=2 (bytes=1024, retries=2)";
        assert_eq!(redact_text(text), text);
        // The startup banner says "Bearer access JWT" - prose, not a credential.
        let banner =
            "modl-server listening (no cookies; Bearer access JWT + rotating refresh token)";
        assert_eq!(redact_text(banner), banner);
    }

    #[test]
    fn redacts_bare_bearer_tokens_but_not_prose() {
        let out = redact_text("retry with Bearer tok123456 failed; Bearer access JWT mode");
        assert!(!out.contains("tok123456"), "{out}");
        assert!(out.contains("Bearer [REDACTED]"), "{out}");
        assert!(out.contains("Bearer access JWT"), "{out}");
    }

    #[test]
    fn redacts_json_style_and_rpc_secret_values_while_keeping_json_valid() {
        let text = r#"{"password": "hunter2", "token": "abc", "rpc-secret": "rpcsecret", "listen_port": 16800}"#;
        let out = redact_text(text);
        assert!(!out.contains("hunter2"));
        assert!(!out.contains("rpcsecret"));
        assert!(!out.contains("\"abc\""));
        assert!(out.contains("16800"));
        let parsed: serde_json::Value = serde_json::from_str(&out).expect("still valid json");
        assert_eq!(parsed["listen_port"].as_i64(), Some(16800));
    }
}
