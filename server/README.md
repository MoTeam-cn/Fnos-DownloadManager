# MoDL server — admin auth foundation (S0/S1)

Rust backend for **MoDL**, the fnOS download manager. This slice implements the single-port
management authentication foundation from `docs/design-v0.3.md` §5.7, §7.1 and §7.5:

- first-run setup, admin login, access JWT + rotating refresh token, logout / logout-all, password change, me, system info;
- zero cookies: `Authorization: Bearer` access JWT only, opaque refresh token returned in JSON;
- Argon2id admin password, HS256 access JWT (15 min), 32-byte CSPRNG refresh token (30 days, hashed, single-use rotation, replay revokes the session);
- `auth_version` invalidation, SQLite storage (SQLx migrations), login-failure backoff, Origin guard on writes;
- **no `/healthz` or any unauthenticated liveness endpoint**; no CORS headers; no `Set-Cookie` ever.

Not in this slice: aria2, tasks, settings, RPC tokens, SSE, SPA static files. See "Gaps / next slices" at the end.

Toolchain used: **rustc 1.94.1 / cargo 1.94.1**, Axum 0.8, Tokio 1, SQLx 0.8 (SQLite), jsonwebtoken 9.3,
argon2 0.5, rand 0.8, sha2 0.10, time 0.3. `Cargo.lock` is committed.

## Run

```bash
cd server
cargo run --release
# -> listening on 0.0.0.0:16800, data in ./data
```

For a local-only listener: `MODL_LISTEN=127.0.0.1:16800 cargo run --release`.
The default listen address is `0.0.0.0:16800` per design §5.5 (LAN deployment; no TLS is built in — put a TLS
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
| `MODL_LISTEN` | `0.0.0.0:16800` | `host:port` to bind |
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
  "build": { "profile": "debug", "os": "windows", "arch": "x86_64" },
  "engine": { "name": "aria2", "version": null, "available": false, "status": "not_configured" },
  "started_at": "2026-12-30T09:44:36Z",
  "uptime_seconds": 42
}
```

`engine` is a placeholder until S1 wires aria2 (`version` null, `available` false, `status` "not_configured");
`name`/`version`/`available` stay stable, later slices may add fields (`restart_count`, `status` values).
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
- The scheme is not compared for a matching host:port because the external scheme is unknown behind a
  TLS-terminating reverse proxy; host:port is the cross-origin boundary in practice here.
- `GET` requests are not Origin-gated (a cross-origin browser still cannot send `Authorization` without CORS).
- **No CORS**: no `Access-Control-*` headers are ever sent; `OPTIONS` preflights get 405. The SPA is served
  from the same origin; during development use the webpack dev-server proxy (or add the dev origin to
  `MODL_ALLOWED_ORIGINS`). Behind a reverse proxy either preserve the public `Host` header or list the
  public origin in `MODL_ALLOWED_ORIGINS`.

### Zero cookies

No `Cookie` header is read anywhere and no `Set-Cookie` header is ever produced (tests assert this on
every auth response). Access JWT is sent only as `Authorization: Bearer`; the refresh token is only sent
in the `POST /api/auth/refresh` JSON body. `/api/*` does not set CORS headers. No CSRF token is needed.

## Database

Embedded SQLx migration: `migrations/0001_init.sql` (design §7.5 baseline subset). SQLite pragmas:
WAL, `synchronous=NORMAL`, `foreign_keys=ON`, `busy_timeout=5s`; pool of 8 connections.

| Table | Columns |
| --- | --- |
| `settings` | `key TEXT PRIMARY KEY, value TEXT NOT NULL` (seeded `schema -> {"version":1}`; feature settings arrive with S1) |
| `admins` | `id INTEGER PRIMARY KEY, password_hash TEXT NOT NULL, auth_version INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL` (single row `id=1`) |
| `auth_sessions` | `sid TEXT PRIMARY KEY, created_at, expires_at, revoked_at, last_used_at, ip` |
| `refresh_tokens` | `id TEXT PRIMARY KEY, sid TEXT NOT NULL REFERENCES auth_sessions(sid) ON DELETE CASCADE, token_hash BLOB NOT NULL UNIQUE, created_at, expires_at, used_at, replaced_by` |

`api_tokens`, `audit_log` and `task_meta` from the §7.5 skeleton are intentionally not created yet (S1+).
Migrations run automatically at startup (idempotent; verified by restarting on the same DB).
There is no automatic DB backup before migration yet.

## Source layout

```text
server/
  Cargo.toml / Cargo.lock
  README.md
  migrations/0001_init.sql
  src/
    main.rs                 binary: env config, tracing, bind, graceful shutdown
    lib.rs                  library exports for tests
    config.rs               AppConfig::from_env / for_tests
    clock.rs                Clock trait, SystemClock, ManualClock, RFC 3339 helpers
    error.rs                StartupError + unified AppError -> JSON envelope
    extract.rs              ApiJson (unified rejections, 64 KiB cap), ClientIp (ConnectInfo)
    db.rs                   SQLite pool + sqlx::migrate!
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
```

## Tests

```bash
cd server
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test
```

Last run (2026-12-30, Windows, rustc 1.94.1): **22 unit tests + 19 integration tests, all passed, 0 failed**
(`cargo test`: lib 22 passed; `tests/auth_flow.rs` 19 passed; doc-tests 0). Tests never sleep: a
`ManualClock` is injected so expiry boundaries are exact; Argon2 uses fast test-only parameters.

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

## Gaps / next slices

- **No aria2 integration yet**: `GET /api/system` returns the placeholder engine block; task/snapshot/settings/
  token/SSE endpoints do not exist yet (S1+). `/api/snapshot`, `/api/settings`, `/api/tokens*`, `/api/events`,
  `/jsonrpc` all currently 404.
- No SPA static serving (single-port UI hosting) in this slice; no TLS; no CORS (by design).
- Single admin only (`id=1`, `username "admin"`); no username/e-mail/multi-user; `allUsers=false` per design.
- No password reset API; host-side reset only. No "invalidate all sessions" button beyond `logout-all`.
- `auth_sessions`/`refresh_tokens` are not pruned; expired rows remain (harmless). `logout-all` counts them if
  not yet revoked. No background cleanup job yet.
- Rate limiting is in-memory, per-process, TCP-peer-IP keyed; not shared across instances, reset on restart;
  no trusted-proxy handling (`X-Forwarded-For` ignored). Failed `current_password` attempts on
  `/api/auth/password` are not rate-limited (they require a valid 15-min access token and pay Argon2 cost).
- Session lifetime is sliding (30 days since last rotation), no absolute maximum. Reuse detection is
  per-session (not a global token-family history).
- No auth-check cache (one SQLite join read per protected request); no pre-migration automatic DB backup;
  no `api_tokens`/`audit_log`/`task_meta` tables yet; `settings` has only the `schema` seed row.
- No `/api/auth/refresh` rate limit; no account lockout beyond the per-IP backoff.

Design references: `docs/design-v0.3.md` §5.7 (management JWT), §7.1 (auth & entry), §7.5 (DB skeleton).
