//! /api/diagnostics: JWT protection, the in-memory debug log ring, clearing, redaction and the
//! redacted ZIP bundle's structure / size budget.

mod common;

use std::io::Read;

use axum::http::{header, StatusCode};
use common::TestApp;
use modl_server::debug_logs;
use modl_server::diagnostics::{self, Bundle, BundleInput};
use serde_json::Value;

const JWT: &str =
    "eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiJhZG1pbiJ9.SflKxwRJSMeKKF2QT4fwpMeJf36POk6yJV_adQssw5c";
const ROOT: &str = "modl-diagnostics-";

fn zip_entries(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("valid zip archive");
    let mut out = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("zip entry");
        if file.is_dir() {
            continue;
        }
        let name = file.name().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).expect("read zip entry");
        out.push((name, data));
    }
    out
}

fn file_bytes<'a>(entries: &'a [(String, Vec<u8>)], suffix: &str) -> &'a [u8] {
    entries
        .iter()
        .find(|(name, _)| name.ends_with(suffix))
        .map(|(_, data)| data.as_slice())
        .unwrap_or_else(|| {
            panic!(
                "missing zip entry ending with {suffix}; got {:?}",
                entries.iter().map(|(n, _)| n).collect::<Vec<_>>()
            )
        })
}

async fn build_direct(app: &TestApp, now_unix: i64, max_bytes: usize) -> Bundle {
    let authorized = app.state.authorized_dirs();
    let dirs = modl_server::paths::display_list(&authorized);
    let saved = modl_server::settings::load_settings(
        &app.state.db,
        &authorized,
        app.state.config.listen.port(),
    )
    .await;
    let system = modl_server::handlers::system::collect_system_info(&app.state);
    let ring_entries = debug_logs::snapshot_all();
    let ring_stats = debug_logs::stats();
    let input = BundleInput {
        now_unix,
        system: &system,
        listen_port: app.state.listen_port(),
        pid: 4321,
        data_dir: &app.state.config.data_dir,
        db_size_bytes: 0,
        task_meta_count: 0,
        settings: &saved,
        authorized_dirs: &dirs,
        ring_entries: &ring_entries,
        ring_stats: &ring_stats,
        max_bytes,
    };
    diagnostics::build_bundle(&input).expect("bundle builds")
}

#[path = "diagnostics/diagnostics_api.rs"]
mod diagnostics_api;
#[path = "diagnostics/diagnostics_budget.rs"]
mod diagnostics_budget;
#[path = "diagnostics/diagnostics_bundle.rs"]
mod diagnostics_bundle;
