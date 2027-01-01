//! Text rendering for the in-memory debug log ring exported into the bundle.

use crate::debug_logs::{DebugLogEntry, DebugLogStats};

/// Format the in-memory ring as text. 'entries' is newest-first; output is chronological.
/// Returns (text, truncated, line_count).
pub(super) fn render_ring_log(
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
