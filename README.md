# MoDL

MoDL（Mo Downloader）是面向飞牛 fnOS 的独立下载管理器：Vue 3 + Vuetify 3 前端、Rust/Axum 后端、Aria2 Next sidecar。对外只有一个端口（默认 16800）。

**当前状态：S0 脚手架、S0.5 前端 mock 原型、Rust JWT 管理端鉴权基础已落地。下一步是 S1：接 Aria2 sidecar、任务 API、SSE 与 RPC 权限。** 设计以 [docs/design-v0.3.md](docs/design-v0.3.md) 为准。

## 关键边界

- **零 Cookie**：管理端登录用 15 分钟 HS256 access JWT（`Authorization: Bearer`），加 30 天单次轮换 refresh token（随机串，库存哈希，重放即撤销）。不设 `Set-Cookie`、不读 Cookie。
- **没有未鉴权探活接口**：`/api/system` 需管理端登录；FPK 生命周期用 `cmd/main status` + PID / 端口判断。
- **下载目录只认 fnOS 授权目录**：用户在 fnOS 应用设置里添加，进程读 `TRIM_DATA_ACCESSIBLE_PATHS`。应用自己的设置里不接受任意路径。
- **一个 SPA 两个入口**：直接开 `http://<NAS>:16800/`，或在 fnOS Web 面板点 MoDL 图标（`app/ui/config` 的 `type: iframe`）在 fnOS 窗口里加载同一个页面。
- **RPC 权限与网页登录是两套令牌**：`/jsonrpc` 用 `mdl_` 前缀的 RPC token（scope + 目录白名单）；`/api/*` 只认管理员 access JWT。

## 目录

| 路径 | 内容 |
| --- | --- |
| `docs/design-v0.3.md` | 已确认的设计：架构、JWT、RPC scope、授权目录、前端交互、FPK、验收 |
| `web/` | Vue 3 + TypeScript + Vuetify 3 + webpack 5 + Pinia 前端；当前为 mock 数据原型 |
| `server/` | Rust + Axum + SQLite 后端：JWT 登录/刷新、`/api/system` 基础 |
| `packaging/` | fnOS FPK（S3） |

## 开发

前端见 [web/README.md](web/README.md)，后端见 [server/README.md](server/README.md)。

- 前端 dev server：`http://localhost:5188`（默认 mock 数据；地址加 `?api=http` 或 `localStorage.modl.apiMode="http"` 切真实 `/api`，dev 代理到 16800）。
- 后端默认监听 `0.0.0.0:16800`，数据目录 `server/data`。

```bash
# web
cd web && npm install && npm run dev
npm run build && npm run typecheck

# server
cd server && cargo run
cargo test
```

> 当前前端是 S0.5 的 mock 数据原型，默认不会请求后端；接入真实任务 API 是下一步。

## 已验证（2026-12-30）

- `web`: `npm run typecheck` 通过，`npm run build` 通过（仅 1 条 CSS order warning）；dev server `/downloads` 可访问。
- `server`: `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 通过（22 unit + 19 integration）；实测 setup → login → me → refresh rotation → reuse revoke → logout/password 变更。
- 没有 `/healthz` 等未鉴权探活路由；响应无 `Set-Cookie`；`/api/*` 只认 Bearer JWT。

## 安全

JWT 签名密钥、管理员密码哈希、refresh token 哈希只存在应用私有数据中。详细威胁与取舍见设计 §5.7 / §10。
