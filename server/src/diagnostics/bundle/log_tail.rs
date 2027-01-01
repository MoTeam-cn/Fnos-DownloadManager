//! Bounded collection of log-file tail sections for the diagnostics bundle.

use super::super::limits::{MAX_LOG_FILES, MAX_LOG_TAIL_BYTES, MIN_LOG_TAIL_BYTES};
use super::super::log_files::{discover_log_candidates, read_tail, safe_log_entry_name};
use super::super::redaction::redact_text;
use super::types::BundleInput;

/// One log tail ready to become an archive entry and a `BundleFile` description.
pub(super) struct LogSection {
    pub(super) entry: String,
    pub(super) data: Vec<u8>,
    pub(super) truncated: bool,
    pub(super) note: String,
}

/// Tail the newest / most relevant log files while the remaining byte budget allows.
pub(super) fn collect_log_sections(
    input: &BundleInput<'_>,
    mut remaining: usize,
    warnings: &mut Vec<String>,
) -> Vec<LogSection> {
    let candidates = discover_log_candidates(input.data_dir);
    let total_candidates = candidates.len();
    let mut log_sections: Vec<LogSection> = Vec::new();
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
                log_sections.push(LogSection {
                    entry,
                    data: section.into_bytes(),
                    truncated: tail.truncated,
                    note,
                });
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
    log_sections
}
