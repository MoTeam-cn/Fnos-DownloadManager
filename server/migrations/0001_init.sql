-- MoDL baseline schema: admin auth, sessions, refresh tokens and settings.
-- Matches docs/design-v0.3.md section 7.5 (v1 database skeleton).

CREATE TABLE IF NOT EXISTS settings (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS admins (
    id INTEGER PRIMARY KEY,
    password_hash TEXT NOT NULL,
    auth_version INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS auth_sessions (
    sid TEXT PRIMARY KEY,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT,
    last_used_at TEXT,
    ip TEXT
);

CREATE INDEX IF NOT EXISTS idx_auth_sessions_expires_at ON auth_sessions (expires_at);

CREATE TABLE IF NOT EXISTS refresh_tokens (
    id TEXT PRIMARY KEY,
    sid TEXT NOT NULL REFERENCES auth_sessions (sid) ON DELETE CASCADE,
    token_hash BLOB NOT NULL UNIQUE,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    replaced_by TEXT
);

CREATE INDEX IF NOT EXISTS idx_refresh_tokens_sid ON refresh_tokens (sid);

-- Minimal settings seed. Feature settings (directories, concurrency, ...) arrive with S1.
INSERT OR IGNORE INTO settings (key, value) VALUES ('schema', '{"version":1}');
