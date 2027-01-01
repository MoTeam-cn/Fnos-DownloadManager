//! ZIP writing for the diagnostics bundle.

use std::io::{Cursor, Write};

use zip::write::FileOptions;
use zip::{CompressionMethod, ZipWriter};

/// Write the ordered archive entries under `root/` and return the finished ZIP bytes.
pub(super) fn write_archive(root: &str, ordered: &[(String, Vec<u8>)]) -> Result<Vec<u8>, String> {
    let options = FileOptions::default()
        .compression_method(CompressionMethod::Deflated)
        .unix_permissions(0o644);
    let mut writer = ZipWriter::new(Cursor::new(Vec::new()));
    writer
        .add_directory(format!("{root}/"), options)
        .map_err(|e| format!("zip add_directory: {e}"))?;
    for (name, data) in ordered {
        writer
            .start_file(format!("{root}/{name}"), options)
            .map_err(|e| format!("zip start_file {name}: {e}"))?;
        writer
            .write_all(data)
            .map_err(|e| format!("zip write {name}: {e}"))?;
    }
    let cursor = writer.finish().map_err(|e| format!("zip finish: {e}"))?;
    Ok(cursor.into_inner())
}
