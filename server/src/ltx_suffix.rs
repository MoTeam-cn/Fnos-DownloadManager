//! Trailing LTX noise stripping shared by the task_meta recheck.
//!
//! Some cloud filenames carry a trailing `LTX` annotation (e.g. `a.mp4 LTX`, `a.mp4.ltx`,
//! `a.mp4LTX`). PikPakWeb strips it before sending and when matching, so a historical task
//! recorded with `out = "a.mp4 LTX"` may exist on disk as `a.mp4` (and vice versa in listings).

fn is_sep(ch: char) -> bool {
    ch.is_whitespace() || matches!(ch, '.' | '_' | '-')
}

/// Strip one or more trailing LTX noise suffixes (case-insensitive, separated by whitespace or
/// `.` / `_` / `-`). `LTX` inside the base name is untouched. Returns `None` when nothing was
/// stripped or the result would be empty.
pub fn strip_ltx_suffix(name: &str) -> Option<String> {
    let mut end = name.trim_end().len();
    let mut removed = false;
    loop {
        let mut probe = end;
        while let Some(ch) = name[..probe].chars().next_back() {
            if is_sep(ch) {
                probe -= ch.len_utf8();
            } else {
                break;
            }
        }
        if probe < 3 || !name.as_bytes()[probe - 3..probe].eq_ignore_ascii_case(b"ltx") {
            break;
        }
        let mut next = probe - 3;
        while let Some(ch) = name[..next].chars().next_back() {
            if is_sep(ch) {
                next -= ch.len_utf8();
            } else {
                break;
            }
        }
        end = next;
        removed = true;
    }
    if !removed || end == 0 {
        return None;
    }
    Some(name[..end].to_string())
}

#[cfg(test)]
mod tests;
