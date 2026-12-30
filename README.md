# MoDL

MoDL（Mo Downloader）是面向飞牛 fnOS 的独立下载管理器：Vue 3 + Vuetify 3 前端、Rust/Axum 后端、Aria2 Next sidecar。对外只有一个端口（默认 16800）。

**当前状态：S0/S0.5 前端 mock 原型、JWT 鉴权基础、S1 后端（Aria2 sidecar、任务 API、SSE、设置、RPC token/JSON-RPC 网关）与 GORM AutoMigrate 风格的声明式数据库自动迁移已落地；S3a FPK 骨架已能构建（缺 Linux server 二进制/真机验证）。下一步：静态 SPA 服务、前端 `http` 模式联调、Linux 构建与真机。** 设计以 [docs/design-v0.3.md](docs/design-v0.3.md) 为准（数据库迁移已按用户 2026-12-30 新要求改为 [docs/auto-migration.md](docs/auto-migration.md)）。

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
| `docs/auto-migration.md` | 声明式数据库自动迁移：`#[derive(Model)]` 模型即 schema，GORM AutoMigrate 风格（参考 GORM 源码设计） |
| `web/` | Vue 3 + TypeScript + Vuetify 3 + webpack 5 + Pinia 前端；当前为 mock 数据原型 |
| `server/` | Rust + Axum + SQLite：JWT、Aria2 sidecar、任务/SSE、设置、RPC token/JSON-RPC；数据库 schema 由 `src/models.rs` 声明、启动自动迁移 |
| `packaging/fnos/` | fnOS FPK 源目录 + `fnpack build --nosign` 产物（S3a；需补 Linux `modl-server` 与真机验证） |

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

> 前端默认仍是 mock；`?api=http` 会走真实 `/api`、`/jsonrpc`（S1 已实现并通过 HTTP e2e，静态 SPA 由 Rust 服务托管尚未做）。

## 已验证（2026-12-30）

- `web`: `npm run typecheck` 通过，`npm run build` 通过（仅 1 条 CSS order warning）；dev server `/downloads` 可访问。
- `server`: `cargo fmt --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 通过（43 unit + 19 auth_flow + 10 auto_migrate + 7 s1_flow = **79**）；真实 Windows aria2 1.37 的 49 项 e2e 全过（setup/login、engine、settings→getGlobalOption、token 生命周期、RPC scope/dir 越权、addUri、pause/unpause/remove、snapshot、SSE、CORS）。
- 自动迁移：10 项测试覆盖空库建表/幂等、旧 0001+0002 schema 零变更接管、缺列/索引、NOT NULL 回填、可空/类型/FK 变化 rebuild 保数据；旧 DB 用真实 server 启动复验（0 changes，登录/设置/token 仍在）。`server/migrations/*.sql` 与 `sqlx::migrate!` 已删除。
- FPK：`fnpack 1.3.4 build --nosign` 成功，但 `app/server/modl-server` 仍是占位（Windows 上无 Linux 二进制），未在 fnOS 真机安装。
- 没有 `/healthz` 等未鉴权探活路由；响应无 `Set-Cookie`；`/api/*` 只认 Bearer JWT。

## 安全

JWT 签名密钥、管理员密码哈希、refresh token 哈希只存在应用私有数据中。详细威胁与取舍见设计 §5.7 / §10。
