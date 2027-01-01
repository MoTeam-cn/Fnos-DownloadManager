//! Serialized settings projection, summary.json and README.txt for the diagnostics bundle.

use serde_json::json;

use super::super::limits::{MAX_LOG_FILES, MAX_LOG_TAIL_BYTES};
use super::super::log_files::LogFileInfo;
use super::super::redaction::redact_text;
use super::types::{BundleFile, BundleInput};

/// Safe, allow-listed settings projection (no key files, no DB rows, no token secrets).
pub(super) fn build_settings_text(
    input: &BundleInput<'_>,
    generated_at: &str,
) -> Result<String, String> {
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
    let text = serde_json::to_string_pretty(&settings_json)
        .map_err(|e| format!("serialize settings: {e}"))?;
    Ok(redact_text(&text))
}

/// Build the redacted summary.json text describing runtime state and archive contents.
pub(super) fn build_summary_text(
    input: &BundleInput<'_>,
    generated_at: &str,
    max_bytes: usize,
    content_budget: usize,
    files: &[BundleFile],
    warnings: &[String],
    log_infos: &[LogFileInfo],
) -> Result<String, String> {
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
    let text =
        serde_json::to_string_pretty(&summary).map_err(|e| format!("serialize summary: {e}"))?;
    Ok(redact_text(&text))
}

/// Build the human-readable README.txt (format, redaction rules and file manifest).
pub(super) fn build_readme(
    input: &BundleInput<'_>,
    generated_at: &str,
    max_bytes: usize,
    files: &[BundleFile],
    warnings: &[String],
) -> String {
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
    for file in files {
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
        for warning in warnings {
            readme.push_str(&format!("- {warning}\n"));
        }
    }
    readme
}
