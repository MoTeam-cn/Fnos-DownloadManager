//! Assembles the redacted diagnostics ZIP bundle within the configured byte budget.

use super::super::limits::{MAX_RING_EXPORT_BYTES, META_RESERVE, MIN_BUNDLE_BUDGET};
use super::super::log_files::discover_log_files;
use super::archive::write_archive;
use super::log_tail::collect_log_sections;
use super::render::render_ring_log;
use super::summary::{build_readme, build_settings_text, build_summary_text};
use super::types::{Bundle, BundleFile, BundleInput};

/// Assemble the redacted ZIP diagnostics bundle, enforcing the total size budget.
pub fn build_bundle(input: &BundleInput<'_>) -> Result<Bundle, String> {
    let max_bytes = input.max_bytes.max(MIN_BUNDLE_BUDGET);
    // Reserve room for ZIP headers / worst-case deflate overhead before selecting content.
    let zip_reserve = (max_bytes / 64).clamp(16 * 1024, 256 * 1024);
    let content_budget = max_bytes.saturating_sub(zip_reserve);
    let meta_reserve = META_RESERVE.min(content_budget / 2);
    let generated_at = crate::clock::format_rfc3339(input.now_unix);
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
    let settings_text = build_settings_text(input, &generated_at)?;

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
    let remaining = content_budget
        .saturating_sub(meta_reserve)
        .saturating_sub(settings_text.len())
        .saturating_sub(ring_text.len());
    let log_sections = collect_log_sections(input, remaining, &mut warnings);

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

    for section in log_sections {
        let size = section.data.len();
        entries.push((section.entry.clone(), section.data));
        files.push(BundleFile {
            name: section.entry,
            size_bytes: size,
            truncated: section.truncated,
            note: section.note,
        });
    }

    let log_infos = discover_log_files(input.data_dir);
    let summary_text = build_summary_text(
        input,
        &generated_at,
        max_bytes,
        content_budget,
        &files,
        &warnings,
        &log_infos,
    )?;

    let readme = build_readme(input, &generated_at, max_bytes, &files, &warnings);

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

    let bytes = write_archive(&root, &ordered)?;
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
