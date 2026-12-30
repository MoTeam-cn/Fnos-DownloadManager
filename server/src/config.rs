//! Environment-driven configuration (no .env loading; the packaging layer supplies env vars).

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use crate::auth::limiter::LoginLimitConfig;
use crate::auth::password::Argon2Config;
use crate::error::StartupError;
use crate::paths;

pub const DEFAULT_LISTEN: &str = "0.0.0.0:16800";
pub const DEFAULT_ACCESS_TTL_SECONDS: i64 = 15 * 60;
pub const DEFAULT_REFRESH_TTL_SECONDS: i64 = 30 * 24 * 60 * 60;

/// Marker filename under `MODL_DATA_DIR` with the actual bound port (one line, e.g. "16800\n").
/// Written after a successful bind for the cmd/main readiness probe; it is NOT a config source.
pub const LISTEN_PORT_MARKER_FILE: &str = "listen_port";

/// Absolute path of the `<data_dir>/listen_port` readiness marker.
pub fn listen_port_marker_path(data_dir: &Path) -> PathBuf {
    data_dir.join(LISTEN_PORT_MARKER_FILE)
}

/// Write the actual bound port to `<data_dir>/listen_port` as `"PORT\n"`. A missing data dir is a
/// normal `io::Error`; main treats any failure as non-fatal (warn only).
pub fn write_listen_port_marker(data_dir: &Path, port: u16) -> std::io::Result<PathBuf> {
    let path = listen_port_marker_path(data_dir);
    std::fs::write(&path, format!("{port}\n"))?;
    Ok(path)
}

#[derive(Debug, Clone)]
pub struct AppConfig {
    /// `MODL_LISTEN` — initial/default bind address (default `0.0.0.0:16800`, fnOS LAN deployment
    /// per design §5.5). It only seeds the first-run default; once a settings row exists, the saved
    /// `settings.listen_port` wins on startup.
    pub listen: SocketAddr,
    /// `MODL_DATA_DIR` — defaults to `./data` (relative to the process working directory).
    pub data_dir: PathBuf,
    /// `MODL_DB_PATH` — defaults to `<data_dir>/modl.db`.
    pub db_path: PathBuf,
    /// `MODL_JWT_KEY_PATH` — defaults to `<data_dir>/jwt-signing.key` (32 raw CSPRNG bytes).
    pub jwt_key_path: PathBuf,
    /// `MODL_ACCESS_TTL_SECONDS` — defaults to 900 (15 minutes).
    pub access_ttl_seconds: i64,
    /// `MODL_REFRESH_TTL_SECONDS` — defaults to 2_592_000 (30 days).
    pub refresh_ttl_seconds: i64,
    /// `MODL_ALLOWED_ORIGINS` — extra exact origins allowed on admin API writes
    /// (for a dev proxy / reverse proxy). `/jsonrpc` CORS uses `settings.allowed_origins` instead.
    pub allowed_origins: Vec<String>,
    /// `TRIM_DATA_ACCESSIBLE_PATHS` — fnOS authorized roots (the ONLY writable download dirs).
    pub authorized_dirs: Vec<PathBuf>,
    /// `MODL_ARIA2_BIN` — aria2c binary. `None` / missing file => engine status `not_configured`.
    pub aria2_bin: Option<PathBuf>,
    /// `MODL_WEB_DIR` — optional static SPA build directory (`index.html` + assets).
    pub web_dir: Option<PathBuf>,
    /// `MODL_FRAME_ANCESTORS` — optional CSP `frame-ancestors` source list for static responses.
    /// When unset, static responses allow `'self'` plus the request Host on any port (fnOS iframe).
    pub frame_ancestors: Option<String>,
    /// Argon2id parameters (production defaults: 19 MiB, 2 iterations, 1 lane).
    pub argon2: Argon2Config,
    /// Failed-login backoff parameters.
    pub login_limit: LoginLimitConfig,
}

impl AppConfig {
    /// Read configuration from the process environment. Invalid values fail startup.
    pub fn from_env() -> Result<Self, StartupError> {
        let data_dir =
            PathBuf::from(env_string("MODL_DATA_DIR").unwrap_or_else(|| "data".to_string()));
        let db_path = env_string("MODL_DB_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("modl.db"));
        let jwt_key_path = env_string("MODL_JWT_KEY_PATH")
            .map(PathBuf::from)
            .unwrap_or_else(|| data_dir.join("jwt-signing.key"));

        let listen_raw = env_string("MODL_LISTEN").unwrap_or_else(|| DEFAULT_LISTEN.to_string());
        let listen = listen_raw.parse::<SocketAddr>().map_err(|err| {
            StartupError::Config(format!(
                "MODL_LISTEN must be host:port, got {listen_raw:?}: {err}"
            ))
        })?;

        let access_ttl_seconds = env_seconds(
            "MODL_ACCESS_TTL_SECONDS",
            DEFAULT_ACCESS_TTL_SECONDS,
            1,
            24 * 60 * 60,
        )?;
        let refresh_ttl_seconds = env_seconds(
            "MODL_REFRESH_TTL_SECONDS",
            DEFAULT_REFRESH_TTL_SECONDS,
            1,
            366 * 24 * 60 * 60,
        )?;
        let allowed_origins = parse_allowed_origins(env_string("MODL_ALLOWED_ORIGINS"))?;
        let authorized_dirs = match std::env::var("TRIM_DATA_ACCESSIBLE_PATHS") {
            Ok(raw) => paths::parse_authorized_paths(&raw),
            Err(_) => Vec::new(),
        };
        let aria2_bin = env_string("MODL_ARIA2_BIN").map(PathBuf::from);
        let web_dir = env_string("MODL_WEB_DIR")
            .map(PathBuf::from)
            .or_else(default_web_dir);
        let frame_ancestors = env_string("MODL_FRAME_ANCESTORS");

        Ok(Self {
            listen,
            data_dir,
            db_path,
            jwt_key_path,
            access_ttl_seconds,
            refresh_ttl_seconds,
            allowed_origins,
            authorized_dirs,
            aria2_bin,
            web_dir,
            frame_ancestors,
            argon2: Argon2Config::default(),
            login_limit: LoginLimitConfig::default(),
        })
    }

    /// Fast, isolated configuration for tests (temp dir, cheap Argon2, empty allow-list).
    pub fn for_tests(data_dir: PathBuf) -> Self {
        let db_path = data_dir.join("modl.db");
        let jwt_key_path = data_dir.join("jwt-signing.key");
        Self {
            listen: "127.0.0.1:16800"
                .parse()
                .expect("valid test listen address"),
            data_dir,
            db_path,
            jwt_key_path,
            access_ttl_seconds: DEFAULT_ACCESS_TTL_SECONDS,
            refresh_ttl_seconds: DEFAULT_REFRESH_TTL_SECONDS,
            allowed_origins: Vec::new(),
            authorized_dirs: Vec::new(),
            aria2_bin: None,
            web_dir: None,
            frame_ancestors: None,
            argon2: Argon2Config::for_tests(),
            login_limit: LoginLimitConfig::default(),
        }
    }
}

/// Default SPA location when `MODL_WEB_DIR` is unset: prefer `../web/dist`, then `web/dist`.
/// Returns `None` when neither exists so no static handler is installed.
fn default_web_dir() -> Option<PathBuf> {
    for candidate in ["../web/dist", "web/dist"] {
        let path = PathBuf::from(candidate);
        if path.join("index.html").is_file() {
            return Some(path);
        }
    }
    None
}

fn env_string(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|value| value.trim().to_string())
        .filter(|value| !value.is_empty())
}

fn env_seconds(name: &str, default: i64, min: i64, max: i64) -> Result<i64, StartupError> {
    match env_string(name) {
        None => Ok(default),
        Some(raw) => {
            let value = raw.parse::<i64>().map_err(|_| {
                StartupError::Config(format!(
                    "{name} must be an integer number of seconds, got {raw:?}"
                ))
            })?;
            if value < min || value > max {
                return Err(StartupError::Config(format!(
                    "{name} must be between {min} and {max} seconds, got {value}"
                )));
            }
            Ok(value)
        }
    }
}

fn parse_allowed_origins(raw: Option<String>) -> Result<Vec<String>, StartupError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    let mut origins: Vec<String> = Vec::new();
    for item in raw.split(',') {
        // Scheme and host are case-insensitive; origins never carry a path here.
        let origin = item.trim().trim_end_matches('/').to_ascii_lowercase();
        if origin.is_empty() {
            continue;
        }
        validate_origin(&origin)?;
        if !origins
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&origin))
        {
            origins.push(origin.to_string());
        }
    }
    Ok(origins)
}

fn validate_origin(origin: &str) -> Result<(), StartupError> {
    let rest = origin
        .strip_prefix("https://")
        .or_else(|| origin.strip_prefix("http://"));
    let Some(rest) = rest else {
        return Err(StartupError::Config(format!(
            "MODL_ALLOWED_ORIGINS entries must start with http:// or https://, got {origin:?}"
        )));
    };
    if rest.is_empty()
        || rest
            .chars()
            .any(|c| c.is_whitespace() || c == '/' || c == '?' || c == '#')
    {
        return Err(StartupError::Config(format!(
            "MODL_ALLOWED_ORIGINS entries must be scheme://host[:port] with no path, got {origin:?}"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_origins_are_trimmed_deduplicated_and_validated() {
        let parsed = parse_allowed_origins(Some(
            " http://localhost:5173/ , https://example.com,HTTP://localhost:5173 ".to_string(),
        ))
        .unwrap();
        assert_eq!(parsed, vec!["http://localhost:5173", "https://example.com"]);
        assert!(parse_allowed_origins(Some("ftp://example.com".to_string())).is_err());
        assert!(parse_allowed_origins(Some("https://example.com/path".to_string())).is_err());
        assert!(parse_allowed_origins(Some("https://example.com?x=1".to_string())).is_err());
        assert!(parse_allowed_origins(Some("javascript:alert(1)".to_string())).is_err());
        assert!(parse_allowed_origins(None).unwrap().is_empty());
    }

    #[test]
    fn ttl_bounds_are_enforced() {
        assert_eq!(
            env_seconds("MODL_TEST_TTL_UNUSED", 900, 1, 1000).unwrap(),
            900
        );
    }

    #[test]
    fn listen_port_marker_is_single_line_and_requires_data_dir() {
        let dir = tempfile::tempdir().expect("temp data dir");
        let path = write_listen_port_marker(dir.path(), 18443).expect("write marker");
        assert_eq!(path, listen_port_marker_path(dir.path()));
        assert_eq!(
            path.file_name().and_then(|name| name.to_str()),
            Some(LISTEN_PORT_MARKER_FILE)
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "18443\n");

        // Overwriting replaces the previous port, still exactly one line.
        write_listen_port_marker(dir.path(), 19001).expect("overwrite marker");
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "19001\n");

        // A missing data directory is an error (main treats it as a non-fatal warn).
        let missing = dir.path().join("no-such-data-dir");
        let error = write_listen_port_marker(&missing, 16800).unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    }
}
