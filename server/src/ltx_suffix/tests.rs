use super::*;

#[test]
fn strips_trailing_ltx_noise_case_insensitively() {
    assert_eq!(
        strip_ltx_suffix("影片.mp4 LTX").as_deref(),
        Some("影片.mp4")
    );
    assert_eq!(
        strip_ltx_suffix("影片.MP4.ltx").as_deref(),
        Some("影片.MP4")
    );
    assert_eq!(strip_ltx_suffix("影片.mp4LTX").as_deref(), Some("影片.mp4"));
    assert_eq!(
        strip_ltx_suffix("影片.mp4_LTX ltx").as_deref(),
        Some("影片.mp4")
    );
    assert_eq!(
        strip_ltx_suffix("影片.mp4　ltx").as_deref(),
        Some("影片.mp4")
    );
    assert_eq!(
        strip_ltx_suffix("影片.mp4-Ltx  ").as_deref(),
        Some("影片.mp4")
    );
    assert_eq!(strip_ltx_suffix("影片.ltx").as_deref(), Some("影片"));
}

#[test]
fn leaves_base_names_alone() {
    assert_eq!(strip_ltx_suffix("影片.ltx.mp4"), None);
    assert_eq!(strip_ltx_suffix("影片 ltx 预告.mp4"), None);
    assert_eq!(strip_ltx_suffix("LTX 系列.mp4"), None);
    assert_eq!(strip_ltx_suffix("影片.mp4"), None);
    assert_eq!(strip_ltx_suffix("影片.mp4 ltx 1080p"), None);
    assert_eq!(strip_ltx_suffix("ltx"), None);
    assert_eq!(strip_ltx_suffix("  "), None);
}
