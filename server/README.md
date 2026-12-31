# MoDL server — admin auth + S1 aria2 gateway, tasks, SSE, settings, RPC tokens

Rust backend for **MoDL**, the fnOS download manager. The full S1 HTTP surface from
`docs/design-v0.3.md` is implemented on one port:

- **Admin auth**: first-run setup, login/refresh/logout/logout-all, password change, me/system;
  zero cookies (Bearer access JWT + rotating opaque refresh token in JSON), Argon2id, HS256,
  `auth_version` invalidation, login backoff, Origin guard on `/api` writes; **no `/healthz`**.
- **aria2 sidecar**: `MODL_ARIA2_BIN` → private 0600 runtime conf + random loopback port/secret,
  ready probe, crash detection with exponential-backoff restart, live `EngineInfo`.
- **Tasks REST + SSE**: `/api/snapshot`, `/api/tasks/*`, multipart torrent upload, per-item add
  outcomes, bulk actions, safe `deleteFiles`, `/api/events` snapshot/delta/heartbeat stream.
- **Settings**: persisted `/api/settings` + live effective values from aria2 `getGlobalOption`
  (listen_port changes only raise `restart_required`; no hot rebind).
- **RPC tokens**: create (secret shown once, SHA-256 stored), rotate, disable/enable, delete;
  audit log; scopes `read`/`add`/`control`/`manage`; allowed dirs ⊆ fnOS authorized dirs.
- **`/jsonrpc`**: aria2-compatible gateway, token via `params[0]="token:…"` or Bearer, anonymous
  only `aria2.getVersion`; per-subcall `system.multicall` auth; option scrubbing; hidden
  shutdown/rpc-* methods; CORS only here (origins from `settings.allowed_origins`).
- **Authorized dirs** come only from `TRIM_DATA_ACCESSIBLE_PATHS`; every add/change dir and every
  `deleteFiles` target is checked lexically and after symlink resolution.
- **Static SPA** (`MODL_WEB_DIR`): single-port hosting of the built `web/dist` on non-API GET/HEAD paths
  (history fallback to `index.html`); missing extension assets 404; `/api*` and `/jsonrpc*` are never
  hijacked; CSP includes `frame-ancestors` for `'self'` plus the same Host on any port (fnOS iframe,
  no X-Frame-Options DENY); index is no-store, hashed assets are immutable.

Database schema is declared as models and reconciled at startup by the GORM AutoMigrate-style engine
(see `docs/auto-migration.md`).

Toolchain: **rustc 1.94.1 / cargo 1.94.1**, Axum 0.8 (+multipart), Tokio 1, SQLx 0.8 (SQLite),
jsonwebtoken 9.3, argon2 0.5, rand 0.8, sha2 0.10, base64 0.22, reqwest 0.12 (json, no TLS),
time 0.3, tokio-stream 0.1. `Cargo.lock` is committed.

## Run

```bash
cd server
cargo run --release
# -> listening on 0.0.0.0:16800, data in ./data
```

For a local-only listener: `MODL_LISTEN=127.0.0.1:16800 cargo run --release`.
`MODL_LISTEN` only seeds the initial default when no settings row exists yet. Once a settings row exists,
its saved `listen_port` is always adopted at startup — even if `MODL_LISTEN` is set (the FPK cmd/main sets
it). `PATCH /api/settings` only raises `restart_required`; the saved port takes effect on the next start.
After a successful bind the server writes the actual bound port to `<data_dir>/listen_port` (`PORT\n`)
for the cmd/main readiness probe; it is an output marker, not a configuration source, and a write failure
only warns. The default listen address is `0.0.0.0:16800` per design §5.5 (LAN deployment; no TLS is built in — put a TLS
reverse proxy in front for public access). The server logs the bound address and DB path, never secrets.

### First-run walkthrough (bash / curl)

```bash
curl -s http://127.0.0.1:16800/api/setup
# {"needsSetup":true}

curl -s -X POST http://127.0.0.1:16800/api/setup \
  -H 'Content-Type: application/json' \
  -d '{"password":"correct horse battery staple"}'
# {"ok":true}

LOGIN=$(curl -s -X POST http://127.0.0.1:16800/api/auth/login \
  -H 'Content-Type: application/json' \
  -d '{"password":"correct horse battery staple"}')
echo "$LOGIN"
# {"access_token":"eyJ...","access_expires_at":"2026-12-30T10:01:13Z","refresh_token":"...","refresh_expires_at":"2027-01-29T09:46:13Z"}

ACCESS=$(printf '%s' "$LOGIN" | sed -E 's/.*"access_token":"([^"]+)".*/\1/')
curl -s http://127.0.0.1:16800/api/auth/me -H "Authorization: Bearer $ACCESS"
# {"id":1,"username":"admin","role":"admin","auth_version":1,"session_id":"...","session_expires_at":"...","created_at":"..."}
```

`jq -r .access_token` can replace the `sed` line if installed. In PowerShell:

```powershell
$login = Invoke-RestMethod -Method Post -Uri http://127.0.0.1:16800/api/auth/login `
  -ContentType 'application/json' -Body '{"password":"correct horse battery staple"}'
Invoke-RestMethod http://127.0.0.1:16800/api/auth/me `
  -Headers @{ Authorization = "Bearer $($login.access_token)" }
```

## Configuration (environment variables)

No `.env` file is loaded; the packaging layer (or the shell) supplies environment variables. Invalid values abort startup.

| Variable | Default | Meaning |
| --- | --- | --- |
| `MODL_LISTEN` | `0.0.0.0:16800` | initial/default `host:port` (seed for first run only). Once a settings row exists, the saved `settings.listen_port` wins at startup even when this is set; see <data_dir>/listen_port for the actual bound port. |
| `MODL_DATA_DIR` | `./data` (relative to the process cwd) | app-private data directory (created on demand) |
| `MODL_DB_PATH` | `<data_dir>/modl.db` | SQLite database file |
| `MODL_JWT_KEY_PATH` | `<data_dir>/jwt-signing.key` | 32 raw CSPRNG bytes (HS256 key); created on first start with mode 0600 on Unix |
| `MODL_ACCESS_TTL_SECONDS` | `900` (15 min) | access JWT lifetime, 1..86400 |
| `MODL_REFRESH_TTL_SECONDS` | `2592000` (30 days) | refresh token / session lifetime, 1..31622400 (366 days) |
| `MODL_ALLOWED_ORIGINS` | empty | comma-separated extra exact origins allowed on writes (dev proxy / reverse proxy), e.g. `http://localhost:5173`; entries must be `http(s)://host[:port]` with no path |
| `RUST_LOG` | `modl_server=info,warn` | tracing filter |

Data directory after first start: `modl.db`, `modl.db-wal`, `modl.db-shm`, `jwt-signing.key`.
The server's `server/.gitignore` excludes `data/` and `target/`; the repo root `.gitignore` also ignores `*.db`.

## HTTP API

Base: same origin, port 16800 (default). Request/response bodies are JSON (`Content-Type: application/json`
is required for endpoints that take a body; a `; charset=...` suffix is accepted). All timestamps are
RFC 3339 UTC strings. Success statuses: setup 201, everything else 200.

| Method & path | Auth | Request body | Success response |
| --- | --- | --- | --- |
| `GET /api/setup` | public | — | `{"needsSetup":true}` |
| `POST /api/setup` | public (only before setup) | `{"password":"..."}` | `201 {"ok":true}` |
| `POST /api/auth/login` | public | `{"password":"..."}` | token pair (below) |
| `POST /api/auth/refresh` | public (refresh token is the credential) | `{"refresh_token":"..."}` | token pair (below), rotated |
| `POST /api/auth/logout` | Bearer access | — | `{"ok":true}` |
| `POST /api/auth/logout-all` | Bearer access | — | `{"ok":true,"revoked_sessions":N}` |
| `POST /api/auth/password` | Bearer access | `{"current_password":"...","new_password":"..."}` | `{"ok":true}` |
| `GET /api/auth/me` | Bearer access | — | admin + session identity |
| `GET /api/system` | Bearer access | — | version / build / engine placeholder / uptime |

These are the **only** routes. Everything else (including `/healthz`, `/api/healthz`, `/api/health`,
`/api/ping`) returns 404 `not_found`. There is no unauthenticated liveness endpoint; use TCP port / PID /
process state for fnOS service checks (design §3.1 / §11).

### Token responses (login and refresh)

```json
{
  "access_token": "eyJhbGciOiJIUzI1NiIsInR5cCI6IkpXVCJ9....",
  "access_expires_at": "2026-12-30T10:01:13Z",
  "refresh_token": "43-char-base64url-no-padding",
  "refresh_expires_at": "2027-01-29T09:46:13Z"
}
```

Exactly four snake_case fields (design §5.7). **No `Set-Cookie` is ever sent**; there is no cookie auth.

### POST /api/setup

- Body: `{"password": string}`. Policy: **8–256 characters**, not all whitespace.
- `201 {"ok":true}` on the first successful call. The admin row (`admins.id = 1`) is inserted atomically;
  concurrent setup attempts produce exactly one 201 and the rest 409.
- Errors: `409 setup_already_completed` (after the first setup), `422 validation_error` with
  `error.fields.password`, `415 unsupported_media_type`.
- Can only be set once over HTTP. **No reset API by design** ("本机重置"): stop the server and remove the
  admin row / data directory on the host (removing the data dir also rotates the JWT key and clears sessions).
- After setup the client must call `POST /api/auth/login` (setup does not return tokens).

### POST /api/auth/login

- Body: `{"password": string}`. Returns the token pair above.
- Errors: `401 invalid_credentials` (wrong password; neutral message, no detail), `409 setup_required`
  (no admin configured), `422 validation_error` (missing/empty password), `429 rate_limited`
  (see Rate limiting; carries `Retry-After`).
- Every successful login creates a new `auth_sessions` row (`sid`) and its first refresh token.

### POST /api/auth/refresh

- Body: `{"refresh_token": string}`. Returns a fresh token pair: new access JWT (new `jti`) **and a new
  refresh token**; the submitted refresh token is marked used (`used_at`, `replaced_by`) and is dead.
- The new refresh token keeps the same `sid`. Session and refresh expiry slide to `now + 30 days` on each
  successful rotation (there is no absolute session cap).
- Replaying an already-used refresh token — or losing a race between two concurrent refreshes of the same
  token — **revokes the whole auth session**: every refresh token and every access token bound to that
  `sid` is rejected from then on. `401 invalid_token`, message "Refresh token reuse detected; the auth
  session has been revoked". The client must log in again. (Front-end should single-flight refresh across
  tabs, e.g. `BroadcastChannel("modl.auth")` per design §5.7.)
- Unknown, revoked-session, or already-used tokens → `401 invalid_token`. Expired refresh token / session
  → `401 token_expired`. Missing token → `422 validation_error`.
- Old access tokens remain valid until their own 15-minute expiry (unless the session is revoked by reuse,
  logout, logout-all or password change).

### POST /api/auth/logout  ·  POST /api/auth/logout-all

Both require `Authorization: Bearer <access>` and take **no body**.

- `logout`: revokes the current `auth_sessions.sid` (covers all refresh tokens of that session, and access
  tokens for that sid). Returns `200 {"ok":true}`. Calling it again with the now-revoked token returns
  `401 invalid_token` (the token is no longer valid). If the access token has expired, refresh first.
- `logout-all`: sets `revoked_at` on every non-revoked session, increments `admins.auth_version`, returns
  `200 {"ok":true,"revoked_sessions":N}`. Every existing access and refresh token is invalid immediately.
  `N` counts sessions marked revoked (including any already-expired but non-revoked rows).

### POST /api/auth/password

- Body: `{"current_password": string, "new_password": string}`. `new_password` follows the 8–256 /
  not-all-whitespace policy.
- Success `200 {"ok":true}`: stores a new Argon2id hash, increments `auth_version`, revokes **all**
  sessions in the same transaction. The caller's access token, all other access tokens, all refresh tokens
  and the old password stop working immediately; re-login with the new password.
- Wrong current password → `403 invalid_current_password` (the existing access token stays valid).
  Validation problems → `422 validation_error` with `error.fields.{current_password,new_password}`.

### GET /api/auth/me

```json
{
  "id": 1,
  "username": "admin",
  "role": "admin",
  "auth_version": 1,
  "session_id": "22-char-base64url-sid",
  "session_expires_at": "2027-01-29T09:46:13Z",
  "created_at": "2026-12-30T09:46:13Z"
}
```

### GET /api/system

```json
{
  "name": "modl",
  "version": "0.1.0",
  "build": {
    "sha": "cb7dae985480",
    "date": "2026-12-30T20:54:37+08:00",
    "target": "x86_64-pc-windows-msvc",
    "profile": "debug",
    "os": "windows",
    "arch": "x86_64"
  },
  "engine": { "name": "aria2", "version": "1.37.0", "available": true, "status": "running", "restarting": false, "restartCount": 0, "lastError": null },
  "started_at": "2026-12-30T09:44:36Z",
  "uptime_seconds": 42
}
```

`build.sha` is the short git SHA (`git rev-parse --short=12 HEAD`), `build.date` is the commit time
(`git log -1 --format=%cI`, RFC3339, parseable by JS `Date`), and `build.target` is the Cargo target
triple. `server/build.rs` captures these at compile time: `MODL_BUILD_SHA` / `MODL_BUILD_DATE` override
the git values; without git, sha falls back to `"unknown"` and date to the UTC build time. `.git/HEAD`,
the current branch ref and `packed-refs` are watched so a new commit refreshes the metadata. The About
page shows `sha.slice(0, 12)` and the formatted `date`. `profile`/`os`/`arch` are kept for compatibility.
`engine` is the live `EngineInfo` from the aria2 sidecar (`not_configured` when `MODL_ARIA2_BIN` is unset).
Only reachable with a valid Bearer token.

## Errors

Every error uses one envelope (design §7.2):

```json
{ "error": { "code": "invalid_token", "message": "The access token is missing or invalid", "fields": { "password": "..." } } }
```

`fields` is present only for validation errors.

| HTTP | `error.code` | When |
| --- | --- | --- |
| 400 | `bad_request` | malformed JSON body |
| 401 | `invalid_token` | missing/malformed/wrong-scheme Authorization, bad signature, wrong `iss`/`aud`/`alg`, revoked session, `auth_version` mismatch, reuse-revoked session, unknown refresh token |
| 401 | `token_expired` | correctly signed access JWT whose `exp` has passed; expired refresh token / session |
| 401 | `invalid_credentials` | wrong password at login |
| 403 | `forbidden_origin` | cross-origin state-changing request (Origin present and not same-origin / allow-listed) |
| 403 | `invalid_current_password` | wrong `current_password` at password change |
| 404 | `not_found` | unknown route (including any `/healthz`-like path) |
| 405 | `method_not_allowed` | known path, wrong method (also OPTIONS preflight) |
| 409 | `setup_required` | login before `POST /api/setup` |
| 409 | `setup_already_completed` | second `POST /api/setup` |
| 413 | `payload_too_large` | request body over 64 KiB |
| 415 | `unsupported_media_type` | body endpoint without `Content-Type: application/json` |
| 422 | `validation_error` | field validation failed; see `error.fields` |
| 429 | `rate_limited` | login backoff window active; see `Retry-After` (seconds) |
| 500 | `internal_error` | unexpected failure; details are logged, never returned |

401 responses for protected routes carry `WWW-Authenticate: Bearer realm="modl", error="invalid_token", ...`
(RFC 6750; expired access tokens also use `error="invalid_token"` while the JSON code is `token_expired`).
API responses also carry `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`,
`Referrer-Policy: no-referrer`. There are no `Access-Control-*` headers and no `Set-Cookie`.

## Token, session and secret model

### Access JWT (HS256, 15 minutes)

Header: `{"alg":"HS256","typ":"JWT"}`. Payload is **exactly** these ten claims (no username, e-mail,
password or secret): 

| Claim | Value |
| --- | --- |
| `iss` | `"modl"` |
| `aud` | `"modl-api"` |
| `sub` | `"admin"` |
| `role` | `"admin"` |
| `sid` | `auth_sessions.sid` of the login session |
| `av` | `admins.auth_version` at issue time |
| `iat`, `nbf` | issue time (unix seconds, equal) |
| `exp` | `iat + 900` by default |
| `jti` | CSPRNG token id (16 random bytes, base64url) |

Verification on every protected request: HS256 only (`none` and other algorithms rejected), signature,
`iss`, `aud`, required claims and claim types, `exp` / `nbf` against the application clock
(`exp <= now` → `token_expired`; `now < nbf` → `invalid_token`), `sub="admin"`, `role="admin"`, `av >= 1`,
non-empty `sid` / `jti`. Then **one SQLite lookup** joins `admins` and `auth_sessions`:
admin must exist, `admins.auth_version == av`, the session must exist, `revoked_at IS NULL` and not be
expired; otherwise `401 invalid_token`. `auth_version` bumps (logout-all, password change) therefore
invalidate all old access tokens on their next request. There is no in-memory auth cache (every request
does the SQLite read; design permits a 1 s cache later).

### Refresh token (opaque, 30 days, rotating)

- 32 bytes from the OS CSPRNG (`rand::rngs::OsRng`), base64url without padding → 43 characters. Not a JWT.
- Only `SHA-256(token)` is stored: `refresh_tokens.token_hash BLOB UNIQUE` (32 bytes). Plaintext is never
  written to the DB or logs; tests scan the DB and WAL bytes for the plaintext token, password and key.
- One refresh token per login plus one per successful rotation. `refresh_tokens`: `id`, `sid`, `token_hash`,
  `created_at`, `expires_at`, `used_at`, `replaced_by`.
- Single use: rotation sets the old row's `used_at` and `replaced_by`, inserts a new row (same `sid`), and
  issues a new access JWT. A conditional `UPDATE ... WHERE used_at IS NULL` guarantees one winner.
- Reuse (or a lost concurrent race) revokes `auth_sessions.revoked_at` for that `sid` → all tokens of the
  session die. Different sessions are independent.
- Session TTL is sliding: each rotation sets session/refresh `expires_at = now + MODL_REFRESH_TTL_SECONDS`.
  The 30-day lifetime counts from the last rotation, not from login.

### Revocation summary

| Event | Effect |
| --- | --- |
| `logout` | current `sid` revoked → its refresh tokens + access tokens rejected (`invalid_token`) |
| `logout-all` | all sessions revoked + `auth_version += 1` → every access + refresh rejected |
| `password` | password re-hashed + `auth_version += 1` + all sessions revoked |
| refresh reuse / concurrent refresh race | whole `sid` revoked |
| access `exp` passed | `token_expired` (session still usable via refresh until its expiry) |
| refresh / session `exp` passed | `token_expired`; re-login required |

### Secrets at rest

- Admin password: **Argon2id** (19 MiB memory, 2 iterations, 1 lane, 16-byte random salt, 32-byte output,
  PHC string `$argon2id$...`) in `admins.password_hash`. Tests use cheaper params (4 MiB, 1 iteration) only.
  Hashing/verification runs on `spawn_blocking`.
- Refresh tokens: SHA-256 only (high-entropy random strings; design §7.5).
- JWT signing key: 32 CSPRNG bytes created on first start at `MODL_JWT_KEY_PATH` (raw file, never in the DB
  or logs). A corrupt/wrong-length key file aborts startup instead of silently rotating. Deleting the key
  file invalidates existing tokens (new key on next start); logins keep working.
- No passwords, tokens, signing keys or request bodies are logged. A reuse detection logs only the `sid`.

## Rate limiting, Origin guard, zero-cookie details

### Failed-login backoff (per IP)

- Key: the TCP peer IP from `ConnectInfo<SocketAddr>` (the real socket peer). `X-Forwarded-For` is **not**
  trusted. Behind a local reverse proxy all clients appear as the proxy IP.
- Default: the first **5** failed password checks are free. Every further failure sets
  `next_allowed_at = now + min(1s * 2^(failures-5), 300s)` (i.e. 1s, 2s, 4s … capped at 300s).
- While a backoff window is active the login endpoint returns `429 rate_limited` with `Retry-After`
  (seconds) **before** verifying the password — even a correct password is refused until the window ends.
- A successful login clears the IP's entry. Validation errors (missing password) do not count as failures.
- State is in-memory, process-local and resets on restart. Only `POST /api/auth/login` is rate-limited.
- Configured in code (`LoginLimitConfig`); test-suite overrides free attempts / delays.

### Origin check on state-changing requests

Design §5.7/§7.1: "写请求仍校验 Origin 作纵深防御". Applied to `POST/PUT/PATCH/DELETE` (all current writes are POST):

- No `Origin` header (curl, server-to-server, same-origin non-browser): allowed.
- `Origin` present: allowed only if its host+port equals the `Host` header's host+port (default ports
  normalized: http 80 / https 443; host compared case-insensitively), or the exact origin is listed in
  `MODL_ALLOWED_ORIGINS`. `Origin: null` is always rejected. Otherwise `403 forbidden_origin`.
- **fnOS 手机 App / 网关 / FN Connect 中继** 会把 `Host` 改写成 `localhost` 或局域网 IP，而浏览器
  `Origin` 仍是外网入口域名。此时只要带有网关同源证明也放行：`Sec-Fetch-Site: same-origin`
  （浏览器自设，JS 改不了）、非空 `X-Trim-Userid`（飞牛网关注入），或 `X-Forwarded-Host` 的任一项
  与 `Origin` 的 host:port 一致。`Origin: null`、`Sec-Fetch-Site: cross-site`、无任何证明的请求仍 403。
- The scheme is not compared for a matching host:port because the external scheme is unknown behind a
  TLS-terminating reverse proxy; host:port is the cross-origin boundary in practice here.
- `GET` requests are not Origin-gated (a cross-origin browser still cannot send `Authorization` without CORS).
- **No CORS**: no `Access-Control-*` headers are ever sent; `OPTIONS` preflights get 405. The SPA is served
  from the same origin; during development use the webpack dev-server proxy (or add the dev origin to
  `MODL_ALLOWED_ORIGINS`). Behind a reverse proxy either preserve the public `Host` header or list the
  public origin in `MODL_ALLOWED_ORIGINS`; fnOS 的 FN Connect 中继可依赖上面的网关同源证明。

### Zero cookies

No `Cookie` header is read anywhere and no `Set-Cookie` header is ever produced (tests assert this on
every auth response). Access JWT is sent only as `Authorization: Bearer`; the refresh token is only sent
in the `POST /api/auth/refresh` JSON body. `/api/*` does not set CORS headers. No CSRF token is needed.

## Database

Schema is declared by the Rust models in `src/models.rs` (`#[derive(Model)]`, engine in `src/schema/`):
there are no SQL migration files and no `sqlx::migrate!`. At startup `auto_migrate(&pool, models::all())`
creates missing tables, adds missing columns/indexes and rebuilds a table when a declared column drifts
(type/nullability/default/UNIQUE/PK/FK) — GORM `AutoMigrate` style. Unknown tables/columns are kept; a
second run is a no-op. Design + GORM references: `docs/auto-migration.md`. SQLite pragmas: WAL,
`synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5s`; pool of 8 connections.

| Table | Columns |
| --- | --- |
| `settings` | `key TEXT PRIMARY KEY, value TEXT NOT NULL` (`app_settings` JSON etc.) |
| `admins` | `id INTEGER PRIMARY KEY, password_hash TEXT NOT NULL, auth_version INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL` (single row `id=1`) |
| `auth_sessions` | `sid TEXT PRIMARY KEY, created_at, expires_at, revoked_at, last_used_at, ip` |
| `refresh_tokens` | `id TEXT PRIMARY KEY, sid TEXT NOT NULL REFERENCES auth_sessions(sid) ON DELETE CASCADE, token_hash BLOB NOT NULL UNIQUE, created_at, expires_at, used_at, replaced_by` |

S1 adds `api_tokens` (token_hash BLOB UNIQUE, scopes, allowed_dirs, expires_at, last_used_at, last_used_ip, created_at, revoked_at), `audit_log` (id AUTOINCREMENT, at, kind, token_id, token_name, ip, method, outcome, note) and `task_meta` (gid, added_at, source, options_json); all seven tables are declared as models in `src/models.rs`. Schema reconciliation runs automatically at startup. **Before an existing database is migrated, `db::connect_and_migrate` takes a consistent `VACUUM INTO` snapshot next to it (`<db-file>.bak-<unix-ms>`, WAL content included), keeps the latest 5 and prunes older ones after a successful migration; a failed backup aborts startup before any schema change.** New databases get no backup on first start. See `docs/auto-migration.md` §9.

## Source layout

```text
server/
  Cargo.toml / Cargo.lock
  README.md
  modl-macro/               #[derive(Model)] proc-macro: struct fields -> ModelDef
  src/
    main.rs                 binary: env config, tracing, bind, graceful shutdown
    lib.rs                  library exports for tests
    config.rs               AppConfig::from_env / for_tests
    clock.rs                Clock trait, SystemClock, ManualClock, RFC 3339 helpers
    error.rs                StartupError + unified AppError -> JSON envelope
    extract.rs              ApiJson (unified rejections, 64 KiB cap), ClientIp (ConnectInfo)
    db.rs                   SQLite pool + VACUUM INTO pre-migration backup + declarative auto_migrate
    models.rs               declarative table models (single source of truth for the schema)
    schema/
      mod.rs                ModelDef/ColumnDef/IndexDef, MigrationReport, SchemaError
      engine.rs             auto_migrate: PRAGMA diff, ADD COLUMN, index create, SQLite rebuild
    state.rs                AppState + load/create 32-byte HS256 key
    router.rs               route table, Origin guard, security headers, 404/405
    auth/
      mod.rs                login / refresh / logout / logout-all / password / me
      jwt.rs                AccessClaims, issue/verify, CSPRNG tokens, SHA-256
      password.rs           Argon2id PasswordService + password policy
      limiter.rs            per-IP exponential login backoff
      middleware.rs         Bearer extraction + require_auth (JWT + av + session)
    handlers/
      setup.rs              GET/POST /api/setup
      system.rs             GET /api/system
  tests/
    common/mod.rs           isolated TestApp (temp DB, manual clock, oneshot requests)
    auth_flow.rs            19 end-to-end API tests
    auto_migrate.rs         10 declarative schema auto-migration tests
    db_backup.rs            3 pre-migration VACUUM INTO backup tests (snapshot, WAL, retention 5)
    task_scale.rs           1 fake-aria2 600-task snapshot/SSE first-frame scale test
    rpc_settings_persist.rs 2 RPC changeGlobalOption persistence tests (readback, reload, scope denial)
    listen_port.rs          1 real-subprocess test: saved listen_port wins over MODL_LISTEN + marker file
    max_concurrent.rs       1 max_concurrent default 2 / range 1–5 / legacy >5 clamp test
```

## Tests

```bash
cd server
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Final Round-14 run after the file_allocation settings addition (lead, 2026-12-31): **55 unit**
(incl. 5 SPA unit tests, 2 backup unit tests, 1 RPC-settings mapping unit test, 1 listen_port marker unit
test, 1 max_concurrent default/range/clamp unit test and 1 file_allocation settings unit test) + **19 auth_flow** + **10 auto_migrate** +
**3 db_backup** + **1 listen_port** + **1 max_concurrent** + **2 rpc_settings_persist** + **7 s1_flow** +
**6 static_spa** + **1 task_scale** = **105 passed, 0 failed**;
`cargo fmt --all -- --check` and `cargo clippy --all-targets -- -D warnings` are clean. A **65-check real-aria2 e2e**
(the original 64 checks plus file_allocation default and hot-switch assertions; including 12 single-port SPA checks) passes against **aria2-next 3.1.5**; the original 64-check set also passed with aria2 1.37; see the final section below for details.
Tests use an injected `ManualClock` (expiry boundaries are exact; fake aria2 serves S1 integration tests
without real subprocesses).

Coverage highlights:

- setup: `needsSetup` before/after, one-time setup, weak password 422 + `fields`, second setup 409, concurrent
  setup → exactly one admin; no `/healthz` / `/health` / `/api/healthz` / `/api/livez` … (all 404);
  wrong method 405 JSON; unknown route 404 JSON; protected endpoints without Bearer → 401 `invalid_token`.
- login / me / system: response shape and four snake_case fields, 15-min/30-day timestamps, wrong password
  `invalid_credentials`, missing password 422, no `Set-Cookie`, no CORS headers, uptime ticks with the clock.
- JWT: exact header (`HS256`, `JWT`) and **exactly the ten claims**; tampered payload, wrong key, wrong
  `iss`/`aud`/`role`/`sub`, missing claims, `alg=none`, garbage headers → `invalid_token`; correctly signed
  expired token → `token_expired`.
- refresh: rotation returns new tokens; old access still valid; replay of an old refresh token revokes the
  whole session (both access tokens and the rotated refresh token die); three-step chain + replaying the
  middle token; concurrent refresh → exactly one 200 and one 401, session revoked; fresh login unaffected.
- logout / logout-all: current session only vs all sessions + `auth_version` bump (new JWT has `av=2`).
- password change: wrong current 403, policy 422, success invalidates old access + refresh, old password
  fails, new password logs in with `av=2`, all old sessions revoked.
- expiry: at `exp-1` access works, at `exp` → `token_expired` (WWW-Authenticate, no-store), refresh still
  works; refresh at `ttl-1` slides forward, at expiry → `token_expired`.
- `auth_version` bump alone (session not revoked) → access rejected with `invalid_token`.
- storage: `$argon2id$` hash only; refresh token hash = SHA-256, BLOB length 32; old row `used_at` /
  `replaced_by`; plaintext token / password / signing key / access JWT absent from DB+WAL bytes.
- login backoff: 3 free (test config), 4th → 429 `Retry-After: 1`, other IP unaffected, next failure doubles
  to 2 s, success resets.
- Origin guard: cross-origin setup/login/logout 403 `forbidden_origin` (and side effects do not happen),
  same-origin allowed, `null` origin rejected, `MODL_ALLOWED_ORIGINS` honoured, OPTIONS → 405 with no CORS
  headers.

Also smoke-tested the compiled binary (`target/debug/modl-server.exe`) on `127.0.0.1:16809` with a temp data
dir: setup → login → me → system → refresh → replay revoke → password change → restart on the same data dir
(access token and refresh token still valid, `needsSetup` false) → logout, plus `/healthz` → 404 and no
`Set-Cookie` on any auth response.

## S1 reference (aria2 / tasks / SSE / settings / RPC tokens)

### Environment additions

| Variable | Meaning |
| --- | --- |
| `MODL_ARIA2_BIN` | aria2c executable. Unset or missing → engine `not_configured` (no crash, no spawn). |
| `TRIM_DATA_ACCESSIBLE_PATHS` | fnOS authorized roots. Colon-separated; Windows drive colons are preserved; `;` is accepted on Windows. Only these roots may be written. |
| `MODL_WEB_DIR` | Static SPA build dir (`index.html` + assets). Defaults to `../web/dist` or `web/dist` when present. Unset or no `index.html` → API-only behaviour. |
| `MODL_FRAME_ANCESTORS` | Optional override for the CSP `frame-ancestors` source list on static responses (default: `'self'` + `http(s)://<request Host hostname>:*`, any port, for fnOS iframe embedding). |
| `MODL_DATA_DIR` | Also holds `aria2.conf` (runtime, 0600 on Unix), `aria2.session`, and `aria2-state/` (0700; aria2-next 3.x resume/stream-recovery state). |

### Engine sidecar (`src/engine/`)

- Supervisor writes `MODL_DATA_DIR/aria2.conf` with `enable-rpc=true`, `rpc-listen-all=false`, a random
  loopback `rpc-listen-port`, a random `rpc-secret`, `save-session`/`input-file` = `aria2.session`,
  `continue=true`, `save-session-interval=30`, `state-dir=MODL_DATA_DIR/aria2-state` (created 0700
  before spawn), settings-derived `max-concurrent-downloads` (from `settings.max_concurrent`: default 2,
  allowed range 1–5; legacy stored values >5 clamp to 5 on load), `max-overall-download-limit`,
  `split`, `max-connection-per-server`, `dir`, plus `max-download-result=1000`,
  `auto-file-renaming=false`, `file-allocation=<settings.file_allocation>`, `max-tries=0`, `retry-wait=10`, `max-file-not-found=10`.
  `file-allocation` comes from the persistent `settings.file_allocation` (default `falloc`; allowed `falloc`/`none`; not hard-coded).
  Aria2 Next 3.x keeps resume and stream-recovery state under `state-dir`, not `.aria2` files
  next to the payload; without it the default falls under `$HOME` (often unset/read-only for the
  fnOS app user), causing file I/O error 17 `Unable to remove stream recovery state`. Keeping
  `aria2-state/` inside `MODL_DATA_DIR` makes it app-user owned and persistent across restarts.
- **Round 12（commit 536ac5b）**：内置 aria2-next 升级到 **3.1.5**（x86_64 19,248,656 B sha
  `628dc97a…64f119`；aarch64 18,295,512 B sha `726910b2…779416`，均与上游 checksum 对应行一致；
  GLIBC 符号最高 2.35，静态检查）。3.x 对 HTTP 429/503 自动降速/退避；Round-11 的 503 重试配置
  （`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）保留，`state-dir` 仍固定在 `MODL_DATA_DIR/aria2-state`。
- **Round 13（commit 3f250ef）→ Round 14 纠偏**：`file-allocation=falloc` 成为默认。Round 13 曾按「aria2-next 3.1.5 默认 `file-allocation=none` → 64 连接在 HDD 上乱序分配 → 预览卡顿」的假设写入 `falloc`；后续对照确认卡顿来自资源本身（本地播放自动补帧掩盖、手动上传/换资源仍有卡顿），不是 aria2 写盘问题。`falloc` 仍保留为默认。
- **Round 14（commit d24b524）**：`file_allocation` 设置化（默认 `falloc`，可选 `none`）：`PATCH /api/settings` 校验后经 `aria2.changeGlobalOption` 热生效并持久化，RPC `changeGlobalOption` 的 `file-allocation` 也映射回设置；旧设置缺字段/非法值回退 `falloc`；`build_conf` 不再硬编码。设置页新增「文件空间分配」，并把「分片数」更名「单任务连接数（split）」。`cargo test` 105 项（55 unit）；真实 Windows aria2-next 3.1.5 e2e 65/65（原 64 项 + `file_allocation` 默认与 none→falloc 热切换断言）通过。
- 503 retry profile (Round-11 root-cause fix for `HTTP 503` / aria2 error 29): `max-tries=0` removes
  aria2-next's default 5-attempt cap, `retry-wait=10` retries every 10s, and `max-file-not-found=10`
  keeps missing-file (404) retries bounded — matching Motrix's `aria2.conf`. `connect-timeout`/`timeout`
  are intentionally left at aria2 defaults (60s) rather than 10s so slow direct links are not cut off.
  If a task still ends in error 29, check the User-Agent, expired PikPak links, or remote rate limits.
- It spawns `aria2c --conf-path <file>` only (secret/port never in argv or logs), probes
  `aria2.getVersion` for up to 20s, and then supervises the child.
- Crash → `status: restarting`, `available: false`, `restarting: true`, `restartCount++`,
  `lastError`; backoff 0.5s → 1s → … → 30s, reset after a healthy start. Graceful shutdown calls
  `aria2.saveSession` + `aria2.shutdown` then waits/kills.
- `GET /api/system` and every `Snapshot`/SSE delta carry live `EngineInfo`:
  `{name, version, available, status, restarting, restartCount, lastError}`.

### REST endpoints (all under protected `/api`, Bearer JWT, no CORS)

| Method & path | Result |
| --- | --- |
| `GET /api/settings` | `{settings, effective, authorized_dirs, restart_required}` |
| `PATCH /api/settings` | persists, calls `aria2.changeGlobalOption` when aria2-related fields change; `listen_port` only flips `restart_required`; 422 `validation_error` with `fields` |
| `GET /api/snapshot` | `{tasks, engine, serverTime}`; when the engine is not ready returns 200 with `tasks: []` + live engine status |
| `GET /api/tasks/{gid}` | normalized `Task`; 404 `task_not_found` |
| `POST /api/tasks/uri` | `{urls, dir?, options?}` → `AddUriOutcome[]`; per-URL failure never rolls back others |
| `POST /api/tasks/torrent` | multipart `file`, `dir`, `options` (JSON string) → `AddTorrentOutcome`; `.torrent` only, ≤2 MB; invalid files are 200 `{ok:false,error}` |
| `POST /api/tasks/{gid}/pause` / `unpause` | `{ok:true}`; wrong state → 409 `task_state_conflict` |
| `POST /api/tasks/{gid}/retry` | only `error` tasks; re-adds original URIs (new GID), drops old result → `{ok:true,gid}` |
| `DELETE /api/tasks/{gid}?deleteFiles=false` | remove task (keep files by default) |
| `POST /api/tasks/bulk` | `{action: pause|unpause|retry|remove|delete, gids, deleteFiles?}` → `BulkOutcome[]`; action `delete` always deletes task files, `remove` always keeps them |
| `POST /api/tasks/pause-all` / `unpause-all` | `{ok:true}` |
| `GET /api/events` | SSE: first `event: snapshot` then `event: delta {upsert, remove, engine, stats}` at ≤1s (only while subscribers exist); 15s heartbeat; auth via Bearer only |

Settings limit: `max_concurrent` (simultaneous downloads) defaults to **2** and accepts **1–5**. `PATCH /api/settings` validates the range (`6` → 422 `validation_error` on field `max_concurrent`, message mentions 1–5); the value is written to the engine conf as `max-concurrent-downloads` and pushed live through `aria2.changeGlobalOption`. Legacy `app_settings` rows with a stored value above 5 are clamped to 5 by `load_settings` so an old value cannot bypass the new cap; in-range stored values are kept. (Round-11 audit fix: PikPak direct links can answer HTTP 503 / aria2 error 29 under too much parallelism, so default 5→2 and cap 20→5.)

File allocation: `file_allocation` accepts `falloc` (preallocate the whole file; default) or `none` (allocate as data arrives). `PATCH /api/settings` validates `falloc|none` (invalid → 422 `validation_error` on field `file_allocation`), persists `settings.file_allocation`, and pushes `file-allocation` live via `aria2.changeGlobalOption`; `GET /api/settings` exposes saved `settings.file_allocation` plus the live `effective.file_allocation` read back from aria2 `getGlobalOption` (an invalid engine value falls back to `falloc`). Legacy `app_settings` rows missing the field or containing an invalid value are sanitized to `falloc` on load (`sanitize_file_allocation`). `build_conf` writes `file-allocation=<settings.file_allocation>` (no longer hard-coded). The Settings page presents this as 文件空间分配: 预占空间（falloc）/ 边下边占（none）.

Task JSON strictly follows `web/src/types/api.ts` (`camelCase`): `gid,name,kind,status,totalBytes,
completedBytes,downloadSpeed,uploadSpeed,etaSeconds,connections,dir,errorCode,error,filesCount,files,
queuePosition,addedAt,completedAt,uris,metaPending?`. `removed` tasks are omitted. A magnet with no
metadata yet is `{kind: "magnet", metaPending: true, name: "", totalBytes: 0, filesCount: 0}`.
`addedAt` comes from `task_meta`. Files count is `files.length` (0 for pending metadata).

Directory rules: only roots from `TRIM_DATA_ACCESSIBLE_PATHS`; token dirs must be inside them; add/change
dirs must be inside token allowed dirs; `..`, relative paths, prefix siblings (e.g. `Downloads-evil`),
symlinks escaping the root are rejected (`dir_not_allowed` / `invalid_dir` / `dir_unavailable`, HTTP 422).
Missing authorized subdirs are created by the server and re-verified canonical; `addUri` without `dir`
uses `settings.default_dir`; RPC `addUri` without `dir` uses the token's first allowed dir.

`deleteFiles=true` (and bulk `delete`): file paths are validated before anything is removed — must be
inside the task dir and authorized root after canonicalization, must not be symlinks or escape; otherwise
409 `delete_files_unsafe`/`delete_files_failed` and nothing is deleted. Files are removed only after the
aria2 task is removed. `retry` has no native aria2 equivalent, so it re-adds the URIs with the recorded
options and gives a new GID (the old result is purged); torrent/magnet tasks with no URIs → 409.

### RPC tokens (`/api/tokens`, Bearer-protected)

- `GET /api/tokens` → `{tokens, activity}` (newest 100 audit entries; `id` is `aud_<rowid>`).
- `POST /api/tokens` `{name, scopes, allowed_dirs, expires_at}` → `{token, secret}`; secret format
  `mdl_` + 32 CSPRNG bytes base64url (47 chars), prefix = first 8 chars, only SHA-256 stored; shown once.
- `POST /api/tokens/{id}/rotate` → `{token, secret}` (new secret; disabled token → 409 `token_disabled`;
  expired token gets a fresh 30-day window).
- `PATCH /api/tokens/{id}` supports `{disabled, name?, scopes?, allowed_dirs?, expires_at?}` (null clears).
- `DELETE /api/tokens/{id}` → 204. Unknown id → 404 `token_not_found`.
- Validation: name trim 1–40 chars, non-empty subset of `read/add/control/manage`, allowed_dirs non-empty
  subset of authorized dirs, `expires_at` must be in the future. All token operations are audited
  (`kind: token`, methods `token.create/rotate/update/disable/enable/delete`, Chinese note, IP).
- `last_used_at`/`last_used_ip` updated at most once per 30s; disabled/expired/revoked tokens fail.

### `/jsonrpc` gateway (aria2-compatible)

- Accepts `POST` with `Content-Type: text/plain` (PikPakWeb simple request) or `application/json`.
- Token: `params[0] = "token:<mdl_...>"` (stripped before forwarding) **or** `Authorization: Bearer <mdl_...>`.
  Anonymous callers may only call `aria2.getVersion`.
- Scope map:
  - `read`: `tellActive/tellWaiting/tellStopped/tellStatus/getGlobalStat/getFiles/getUris/getOption/getGlobalOption/getPeers/getServers/getSessionInfo`
  - `add`: `addUri/addTorrent/addMetalink`
  - `control`: `pause/unpause/forcePause/pauseAll/unpauseAll/forcePauseAll/remove/forceRemove/removeDownloadResult/changePosition/changeUri`
  - `manage`: `changeOption/changeGlobalOption/saveSession/purgeDownloadResult`
  - `aria2.getVersion` requires no scope; `system.multicall` authorizes each subcall separately.
  - Hidden/unknown methods (e.g. `shutdown`, `forceShutdown`, `rpc-*`) → `-32601 Method not found`.
- Error codes (JSON-RPC body, HTTP 200; `error.data.requiredScope` for -32003): `-32001` Unauthorized,
  `-32002` Token expired or disabled, `-32003` Forbidden requires scope, `-32004` Directory not allowed,
  `-32601` Unknown method, `-32602` invalid params/forbidden option, `-32700` parse error, `-32600` invalid request.
- Option scrubbing: `getOption`/`getGlobalOption` return a positive allow-list only (`dir`, `out`,
  `max-concurrent-downloads`, `max-connection-per-server`, `split`, `min-split-size`, `user-agent`,
  limits, `continue`, retry/timeout, bt/seed basics, …); `rpc-secret`, `rpc-listen-port`, `save-session`,
  `input-file`, proxy options, `dht-file-path`, `log` are never returned.
- `changeGlobalOption`/`changeOption` reject `rpc-*`, secrets, proxies, session/input-file/log/cert/DHT
  paths etc. with `-32602`; `dir` is validated inside token allowed dirs (`-32004`). `changeGlobalOption`
  `dir` creates a missing authorized subdir after validation.
- **`changeGlobalOption` persistence (manage scope)**: after aria2 accepts the call, the settings-mappable
  subset is saved to the `app_settings` row so a restart and `GET /api/settings` agree with the RPC change:
  `max-concurrent-downloads` → `max_concurrent`, `max-overall-download-limit` (bytes/s) →
  `global_download_limit` (KiB/s, floor; 0 stays 0), `split` → `split`, `max-connection-per-server` →
  `max_connection_per_server`, `file-allocation` → `file_allocation` (only `falloc`/`none`; anything else →
  `-32602`), `dir` (already resolved inside token allowed dirs ⊆ authorized dirs) → `default_dir`. Values are
  validated against the settings ranges before the engine is called: malformed or
  out-of-range mapped values return `-32602` and a bad dir `-32004`, both without calling aria2 or writing
  the DB. Unmapped safe options (e.g. `max-overall-upload-limit`, `user-agent`) are forwarded without
  touching `app_settings`; `listen_port`/`allowed_origins` are never changed through RPC. Nothing is written
  until the engine call succeeds. If the DB save still fails after aria2 accepted the change, the RPC
  returns JSON-RPC `-32603` (audit note `settings persist failed`) — the engine may already hold the new
  value until the next successful settings write/restart.
- `addUri`: `options.dir` validated (default = token's first allowed dir); `out` must be a single file name
  (no `/`, `\`, `..`) → `-32602`. `addTorrent`/`addMetalink` likewise validate `dir`. `add*` success
  records `task_meta` (addedAt/source/options). Unknown/out-of-dir dirs → `-32004` before aria2 is called.
- `system.multicall`: `params = [[{methodName, params}, …]]`; each subcall may carry its own token in its
  params or inherit the outer Authorization token; success slot = `[result]`, error slot = `{error}`.
- CORS: only `/jsonrpc`. `OPTIONS` → 204 with `Access-Control-Allow-Origin` for origins in
  `settings.allowed_origins` (default `https://pikpak-web-8dq.pages.dev`), `Allow-Methods: POST, OPTIONS`,
  `Allow-Headers: Authorization, Content-Type`, `Max-Age: 600`, `Vary: Origin`. Actual POSTs from allowed
  origins also get ACAO; disallowed origins → 403 without CORS headers. `/api/*` never emits CORS.
- Audit: every RPC call logs `kind: rpc` with outcome `ok`/`denied`/`error`, method, token name/id, IP,
  and note (`requires scope control · -32003`, `directory not allowed · -32004`, `token disabled`,
  `unauthorized`, `method not found`, engine errors). Multicall logs each subcall.

### Static SPA hosting (`src/handlers/spa.rs`)

- Active only when `config.web_dir` (or default `../web/dist` / `web/dist`) contains `index.html`;
  otherwise the server is API-only exactly as before (non-API paths get the same JSON 404).
- Router fallback: `/api`, `/api/...`, `/jsonrpc`, `/jsonrpc/...` always go to the API 404/405 path
  (also after percent-decoding, so `/api%2fnope` is never the SPA). Everything else, for GET/HEAD only:
  an existing regular file is served; an extension-less path (`/`, `/downloads`, `/settings/xyz`)
  falls back to `index.html`; a missing path with an extension (`/js/missing.js`, `/favicon.ico`) is a
  JSON 404. Other methods on static paths return 405 JSON with `Allow: GET, HEAD`.
- Path safety: percent-decoded up to 4 rounds until stable; rejects `..`/`.` segments, NUL, backslashes,
  drive/ADS colons, absolute (`/%2f...`) and UNC paths. The file is canonicalized and must still be a
  regular file whose canonical path is inside the canonical web root; symlinks outside the root are
  rejected (symlinks inside are allowed).
- MIME by extension: html, js/mjs, css, json/map, svg, png/jpg/jpeg/gif/webp/avif, ico, woff2/woff/ttf/otf/eot,
  txt, xml, wasm, webmanifest, csv, pdf; fallback application/octet-stream. HEAD returns the same headers
  and Content-Length with an empty body.
- Cache: `index.html`/HTML → `no-cache, no-store, must-revalidate`; hashed asset names (Vite-style
  8+ alphanumeric token with a digit, e.g. `app.5973b82f.js`, `index-9f8e7d6c.js`) →
  `public, max-age=31536000, immutable`; other static files → `no-cache`. API responses remain
  `Cache-Control: no-store` (middleware only fills the header when the handler did not set one).
- Security headers on static responses (also static 404/405): CSP
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:;
  font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'self'; form-action 'self';
  frame-ancestors <sources>`, plus `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.
  **No `X-Frame-Options`** is ever set. `<sources>` = `'self' http://<hostname>:* https://<hostname>:*`
  derived from the request Host (port stripped; IPv6 bracketed; invalid Host → `'self'` only), so a fnOS
  panel page on the same host can embed the app from any port. `MODL_FRAME_ANCESTORS` overrides only the
  frame-ancestors source list. No cookies, no CORS headers on static responses.
- Static files are read into memory (web/dist bundles are small). No ETag/Last-Modified/Range support yet
  (cache busting relies on Vite content hashes).

### Database

The S1 tables (`api_tokens`, `audit_log`, `task_meta`, plus the pre-existing auth/settings tables) are
declared in `src/models.rs` and created/reconciled at startup by the GORM AutoMigrate-style engine in
`src/schema/` (see `docs/auto-migration.md`); the old `migrations/*.sql` files and `sqlx::migrate!` are
removed. Handlers use parameterized DML only, never DDL.

### Tests added for S1

- `tests/common/fake_aria2.rs`: in-process fake aria2 JSON-RPC server that requires the internal
  `rpc-secret` on every call, keeps a tiny task list, records calls and exposes fault injection.
- `tests/common/s1.rs`: S1 harness (TestApp + authorized temp root + fake engine + admin login).
- `tests/s1_flow.rs` (7 tests): settings GET/PATCH/effective/restart_required + 422 fields; no-authorized-dir
  settings and 422; token lifecycle (create/rotate/disable/audit/delete, hash only, one-time secret);
  JSON-RPC CORS/OPTIONS/anonymous/parse errors; scopes, dir allow-list + traversal, option scrub, hidden
  methods, multicall per-subcall auth, audit; full task REST flow (mixed add outcomes, magnet metadata,
  options mapping, snapshot/detail, pause/unpause conflicts, pause-all/unpause-all, retry, multipart
  torrent, deleteFiles safety incl. escaping-file refusal, bulk remove/delete); SSE auth + snapshot +
  delta upsert/remove + subscriber cleanup.

- `tests/static_spa.rs` (6 tests): index + history fallback + CSP directives/frame-ancestors for
  host:port, IPv6, bare hostname, missing Host and MODL_FRAME_ANCESTORS override; no XFO/cookie/CORS;
  MIME + immutable/no-cache + HEAD semantics; missing-asset 404 vs API 404/405 non-hijack (incl. encoded
  `/api%2fnope`); traversal/double-encoding/backslash/NUL/symlink escape; API-only fallback when
  web_dir/index.html is absent; real `web/dist` smoke.

- `tests/listen_port.rs` (1 real-subprocess test): starts the compiled `modl-server` with a temp
  `MODL_DATA_DIR` and `MODL_LISTEN=127.0.0.1:0`; waits for `<data_dir>/listen_port` (one line, actual bound
  port), confirms `/api/setup` answers on it; saves a different `settings.listen_port` (the row the UI PATCH
  writes), restarts still with `MODL_LISTEN=127.0.0.1:0` and confirms the saved port wins (marker overwritten,
  HTTP answers on the new port, old ephemeral listener gone). `config::write_listen_port_marker` unit test:
  `PORT\n` content, overwrite, missing data dir -> NotFound.

- `tests/max_concurrent.rs` (1 test): default GET `/api/settings` reports `max_concurrent` 2 (saved and
  effective, fake aria2 seeded with 2); PATCH 5 is valid and the fake engine receives
  `max-concurrent-downloads=5`; PATCH 6 → 422 `validation_error` (`fields.max_concurrent` mentions 1–5) and
  stored/effective remain 5; PATCH 1 is valid; a legacy `app_settings` row with `max_concurrent=8` loads as
  5; an in-range stored value 4 is respected. The `settings` unit test also covers the serde default 2, the
  1..=5 boundary and `clamp_max_concurrent`.

- `tests/task_scale.rs` (1 test): 600 mixed-state tasks (300 active, 150 waiting, 100 paused, 30 complete,
  20 error) injected into the fake aria2; `GET /api/snapshot` returns all 600 twice (unique gids/names/sizes,
  required camelCase keys, status counts, error/complete consistency) under a loose 5 s bound, printing
  measured wall time and JSON bytes; SSE first `snapshot` frame also carries 600 tasks and subscriber
  count returns to 0 after disconnect. Measured 2026-12-30 (two runs, debug build, Windows): snapshot
  ~56–73 ms then ~59–75 ms, JSON 387,305 B (~646 B/task); SSE first frame ~135–188 ms.

- `tests/rpc_settings_persist.rs` (2 tests): a manage token calling `aria2.changeGlobalOption` with
  max-concurrent-downloads / max-overall-download-limit / split / max-connection-per-server / dir succeeds,
  the fake engine receives all options, `GET /api/settings` shows the new saved + effective values and the
  raw `app_settings` row stores KiB/s (204800 B/s → 200), a fresh SQLite connection + `load_settings`
  (restart readback) sees them, zero stays zero, and unmapped options leave settings alone; read/add/
  control/anonymous callers get -32003/-32001, out-of-range mapped values -32602, out-of-root dir -32004 —
  none reach the engine or change settings.

- `tests/db_backup.rs` (3 tests) + `src/db.rs` unit tests (2): new DB creates no backup; an existing DB
  gets one consistent `VACUUM INTO` snapshot incl. WAL-resident rows (`integrity_check=ok`); retention keeps
  the latest 5 (oldest pruned, newest present with the right data); a legacy DB's pre-migration snapshot
  still has the old schema/data after auto_migrate; a failed backup returns `StartupError::Backup` and
  aborts before any migration; same-ms backup names bump to the next free timestamp.

Final Round-14 run after the file_allocation settings addition (rustc 1.94.1, Windows): **55 unit tests**
(paths/settings/tokens/tasks/engine/config/auth/clock/router/state incl. 5 SPA unit tests, 2 backup unit tests,
1 RPC-settings mapping unit test, 1 listen_port marker unit test, 1 max_concurrent default/range/clamp unit test
and 1 file_allocation settings unit test), **19 auth_flow**, **10 auto_migrate**, **3 db_backup**, **1 listen_port**, **1 max_concurrent**,
**2 rpc_settings_persist**, **7 s1_flow**, **6 static_spa**, **1 task_scale** — **105 passed, 0 failed**.
`cargo fmt --all -- --check` clean; `cargo clippy --all-targets -- -D warnings` clean. The real-aria2 e2e
grew to **65 checks** (single-port SPA/CSP, setup/login, engine, settings, tokens, RPC scope/dir,
add/pause/unpause/remove, snapshot, SSE, CORS, plus `file_allocation` default/hot-switch):
**65/65 pass** with aria2-next 3.1.5 (Round 14); the earlier 64-check set also passed with aria2 1.37.0.

## Gaps / next slices

- Static SPA covers GET/HEAD with Vite-hashed assets; no ETag/Last-Modified/Range and no precompressed
  (br/gzip) negotiation. No TLS (terminate at a reverse proxy); `/api/*` CORS stays disabled by design.
- `retry` creates a new GID and cannot retry torrents/magnets without URIs; no persisted torrent payload.
- Torrent upload cap is 2 MB; larger torrents get an inline outcome error. No metalink upload REST route
  (metalink works only through `/jsonrpc`).
- No REST `purgeDownloadResult`/`changeGlobalOption` proxies; those are available via `/jsonrpc` manage tokens.
- No SSE `Last-Event-ID` replay; clients refetch `/api/snapshot` on reconnect. No background pruning of
  `audit_log` (only latest 100 are returned) or `task_meta` for tasks removed outside MoDL.
- Single admin only; no username/e-mail/multi-user; no password reset API; sliding 30-day sessions and
  in-memory per-IP login backoff (not shared across instances; `X-Forwarded-For` ignored).
- No auth-check cache (one SQLite read per protected request). Pre-migration SQLite backups are automatic (`VACUUM INTO`, latest 5 per DB in the same directory); they are local-only, uncompressed full snapshots (≈DB size) and are not uploaded anywhere.
- No `/api/auth/refresh` rate limit; no account lockout beyond per-IP backoff.

Design references: `docs/design-v0.3.md` §5.2–5.5, §6.9–6.10, §7.2–7.5; `docs/auto-migration.md`.
