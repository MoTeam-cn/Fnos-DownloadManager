//! Static SPA hosting, CSP/iframe headers, cache policy and path-safety tests.

mod common;

use std::path::{Path, PathBuf};

use axum::http::{Method, StatusCode};
use common::TestApp;

const INDEX_HTML: &str = r#"<!doctype html><html><head><title>MoDL SPA</title></head><body><div id="app">SPA-INDEX</div><script type="module" src="/js/app.abc12345.js"></script></body></html>"#;

struct Site {
    parent: tempfile::TempDir,
    web: PathBuf,
}

fn write_site() -> Site {
    let parent = tempfile::tempdir().expect("site parent tempdir");
    let web = parent.path().join("dist");
    std::fs::create_dir_all(web.join("js")).unwrap();
    std::fs::create_dir_all(web.join("css")).unwrap();
    std::fs::create_dir_all(web.join("assets")).unwrap();
    std::fs::create_dir_all(web.join("fonts")).unwrap();
    std::fs::write(web.join("index.html"), INDEX_HTML).unwrap();
    std::fs::write(
        web.join("js/app.abc12345.js"),
        r#"console.log("hashed-app");"#,
    )
    .unwrap();
    std::fs::write(web.join("js/plain.js"), r#"console.log("plain");"#).unwrap();
    std::fs::write(web.join("js/index-9f8e7d6c.js"), "export default 1;").unwrap();
    std::fs::write(web.join("css/app.1234abcd.css"), "body{color:#000}").unwrap();
    std::fs::write(
        web.join("favicon.svg"),
        r#"<svg xmlns="http://www.w3.org/2000/svg"></svg>"#,
    )
    .unwrap();
    std::fs::write(web.join("robots.txt"), "User-agent: *\n").unwrap();
    std::fs::write(web.join("data.json"), r#"{"ok":true}"#).unwrap();
    std::fs::write(web.join("assets/logo.png"), [0x89u8, b'P', b'N', b'G']).unwrap();
    std::fs::write(web.join("fonts/inter.woff2"), [0u8; 8]).unwrap();
    std::fs::write(parent.path().join("secret.txt"), "TOP-SECRET-OUTSIDE").unwrap();
    Site { parent, web }
}

async fn app_with(web: &Path, frame_ancestors: Option<&str>) -> TestApp {
    let web = web.to_path_buf();
    let frame_ancestors = frame_ancestors.map(str::to_owned);
    TestApp::new_with(move |config| {
        config.web_dir = Some(web.clone());
        config.frame_ancestors = frame_ancestors.clone();
    })
    .await
}

fn header<'a>(response: &'a common::TestResponse, name: &str) -> &'a str {
    response
        .headers
        .get(name)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_else(|| panic!("missing header {name}; headers: {:?}", response.headers))
}

#[path = "static_spa/spa_assets.rs"]
mod spa_assets;
#[path = "static_spa/spa_fallback.rs"]
mod spa_fallback;
#[path = "static_spa/spa_pages.rs"]
mod spa_pages;
