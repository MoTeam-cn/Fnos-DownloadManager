# MoDL

MoDL（Mo Downloader）是面向飞牛 fnOS 的独立下载管理器：Vue 3 + Vuetify 3 前端、Rust/Axum 后端、Aria2 Next sidecar。对外只有一个端口（默认 16800）。

**当前状态：S1 后端（Aria2 sidecar、任务 API、SSE、设置、RPC token/JSON-RPC 网关）、单端口静态 SPA 托管、GORM AutoMigrate 风格的声明式数据库自动迁移、S3c 双架构 FPK（x86_64 + aarch64，各含对应 Linux `modl-server`、Aria2 Next 与 `LICENSE`/`COPYING`）已落地；生产前端构建默认走真实同源 API。尚未在 fnOS 真机安装验证。下一步：真机安装/授权目录验证、前端浏览器级联调、CI 发布。** 设计以 [docs/design-v0.3.md](docs/design-v0.3.md) 为准（数据库迁移已按用户 2026-12-30 新要求改为 [docs/auto-migration.md](docs/auto-migration.md)）。

## 关键边界

- **零 Cookie**：管理端登录用 15 分钟 HS256 access JWT（`Authorization: Bearer`），加 30 天单次轮换 refresh token（随机串，库存哈希，重放即撤销）。不设 `Set-Cookie`、不读 Cookie。
- **没有未鉴权探活接口**：`/api/system` 需管理端登录；FPK 生命周期用 `cmd/main status` + PID / 端口判断。
- **下载目录只认 fnOS 授权目录**：设置页可用「从飞牛选择目录」调用 fnOS 原生弹窗（`@trimjs/web-app` 的 `pickSharedFile`）授权，随后 `POST /api/settings/refresh-authorized-dirs` 经 fnOS 本地网关实时刷新白名单；也保留 fnOS「应用设置 → 可访问文件」入口。应用自己的设置里不接受任意路径。
- **一个 SPA 两个入口**：直接开 `http://<NAS>:16800/`，或在 fnOS Web 面板点 MoDL 图标（`app/ui/config` 的 `type: iframe`）在 fnOS 窗口里加载同一个页面。
- **RPC 权限与网页登录是两套令牌**：`/jsonrpc` 用 `mdl_` 前缀的 RPC token（scope + 目录白名单）；`/api/*` 只认管理员 access JWT。
- **检查更新**：关于页通过 GitHub Releases API（`/releases/latest`）检查最新版本；只提示并链接到 Release，不自动下载或安装。GitHub API 由浏览器直连，CSP `connect-src` 仅额外放行 `https://api.github.com`。
- **忘记管理员密码**：先停止 MoDL，通过 NAS SSH 以应用运行用户执行 `/var/apps/modl/cmd/reset-web-auth`（实际安装路径以 fnOS 为准；若 `/var/apps/modl` 不存在，请在应用中心查看安装位置）。命令只在交互终端运行、隐藏输入并二次确认；只重置 Web 管理密码并使旧登录会话失效，下载任务、设置、RPC Token 与下载文件均保留。成功后重新启动应用。
- **诊断与日志**：管理端提供调试日志与脱敏诊断包下载（不含 JWT、密码、刷新令牌等凭据）。诊断包只用于排障，请勿公开上传。
- **磁链确认**：磁链解析出文件列表后先暂停等待确认，默认全选；确认后才开始写入授权目录。可在任务列表/详情中确认或取消。
- **中英文与移动端**：界面可切换中文/English；窄屏（<= 767px）使用专用单列任务卡片与底部导航，不显示桌面表格。
- **完成文件检查**：已完成任务会核对文件是否仍存在；在飞牛宿主内可从任务详情/菜单在文件管理器打开目录或文件（直接浏览器访问时不可用）。

## 目录

| 路径 | 内容 |
| --- | --- |
| `docs/design-v0.3.md` | 已确认的设计：架构、JWT、RPC scope、授权目录、前端交互、FPK、验收 |
| `docs/auto-migration.md` | 声明式数据库自动迁移：`#[derive(Model)]` 模型即 schema，GORM AutoMigrate 风格（参考 GORM 源码设计） |
| `web/` | Vue 3 + TypeScript + Vuetify 3 + webpack 5 + Pinia 前端；dev 默认 mock，生产构建默认同源真实 API |
| `server/` | Rust + Axum + SQLite：JWT、Aria2 sidecar、任务/SSE、设置、RPC token/JSON-RPC；数据库 schema 由 `src/models.rs` 声明、启动自动迁移 |
| `packaging/` | S3c 双架构 FPK 源目录：`fnos/`（x86_64）与 `fnos-arm/`（aarch64），各含未签名 `modl.fpk`；总览见 [packaging/README.md](packaging/README.md)（未真机验证） |

## 开发

前端见 [web/README.md](web/README.md)，后端见 [server/README.md](server/README.md)。

- 前端 dev server：`http://localhost:5188`（默认 mock；`?api=http` 或 `localStorage.modl.apiMode="http"` 切真实 `/api`，dev 代理到 16800）。生产构建由 `MODL_WEB_DIR` 托管时默认走同源真实 API，可用 `?api=mock` 强制演示。
- 后端默认监听 `0.0.0.0:16800`，数据目录 `server/data`。

```bash
# web
cd web && npm install && npm run dev
npm run build && npm run typecheck

# server
cd server && cargo run
cargo test
```

> 单端口真实模式：`cd web && npm run build`，再 `cd server && set MODL_WEB_DIR=../web/dist && cargo run`（或直接使用 FPK），打开 `http://localhost:16800/` 即可首次 setup / 登录。`/api`、`/jsonrpc` 与 SPA 共用 16800。

## 已验证（2026-12-31 · 本轮）

- 后端：`cargo fmt --all -- --check` 通过；`cargo test` **161 passed / 0 failed**（lib 90、auth_flow 20、authorized_dirs_p0 6、auto_migrate 10、db_backup 3、diagnostics 5、file_context 4、listen_port 1、magnet_confirm 5、max_concurrent 1、rpc_settings_persist 2、s1_flow 7、static_spa 6、task_scale 1）。
- 前端：`npm --prefix web run typecheck`、`npm --prefix web run build` 通过（仅既有 Vuetify CSS order warning）；英文词典覆盖全部 573 个静态 `tr()`/`$t()` key（另含动态/片段条目共 1052 条）。`git diff --check` 通过。
- 未做：fnOS 真机安装/浏览、真实 aria2-next 的磁链确认 e2e 与文件管理器/文件详情宿主调用（本机无 fnOS/真机；这些只经单元/集成测试与类型/构建验证）。v0.6.0 已发布（main c2bfe34，tag v0.6.0）。

## 已验证（2026-12-31 · v0.7.0）

- 后端：`cargo fmt --all -- --check` 通过；`cargo test --locked` **170 passed / 0 failed**（lib 96、auth_flow 20、authorized_dirs_p0 6、auto_migrate 10、db_backup 3、diagnostics 5、file_context 4、listen_port 1、magnet_confirm 5、max_concurrent 1、rpc_settings_persist 2、s1_flow 7、signing_envelope 3、static_spa 6、task_scale 1）。
- 自研 **MODL-ARK-256**（512-bit ARX sponge + 域分离 KDF/body digest/keyed MAC，签名链路不使用 SHA-256/HMAC）的 Rust 与浏览器 VM 对拍：body digest `26f34fb2…3794`、KDF `6c03025d…fd4b` 与签名 golden `4cce54f5…18a5` 一致；每启动生成新 `/preSign/[hash]/[time].js`，实测同机重启路径/脚本都变，旧路径 404。
- 新增签名/响应包契约：精确四字段成功包、错误包（`errno`=HTTP 状态、`data.error` 原错误）、公开接口不套包、缺签名、伪造签名、过期时间、改 path、nonce 重放；`/assets/pre.js` → 当前 `/preSign` 路径、伪造路径 404、旧 `/api/pre.js`/`/api/hash.js` 404。
- 前端：`npm --prefix web run typecheck`、`npm --prefix web run build` 通过（仅既有 Vuetify CSS order warning）。
- 真实 HTTP 模式（debug server + 构建后 web，临时 8841 端口）：Playwright 完成 setup → login → 观察 `/assets/pre.js` → `/preSign/be44774fca1b0610/1798727834.js` → `/api/auth/me`、`/api/snapshot`、`/api/settings`、`/api/tokens`、`/api/events` 均 200；SSE 连接成功并 15s 后 `/api/auth/me` 复查 200；登录前 `/api/auth/refresh` 的 401 探测属既有行为，登录后无其他 console error，Warnings 0；`window.__MODL_HASH__.sign` 为 function。公开 `/api/setup` 仍返回旧 `{ok:true}` 且无需签名。
- 未做：fnOS 真机安装后的端到端、TLS 部署验证、已有 v0.6.1 客户端与 v0.7.0 后端的兼容（本变更为接口破坏性更新，需前后端一起升级）。

## 已验证（2026-12-31 · v0.6.1）

- 修复 iframe 等矮视口中的「删除任务和文件」确认弹窗：Playwright 724×724 与 724×500 下弹窗限高、正文内部滚动，底部确认按钮在视口内且可命中；展开全部 17 个任务后仍可点击。
- 电脑端任务列表：Playwright 1681×650 深色主题下页面宽 1200px、列表 1144px、任务列 410px；1200 / 1100 / 900 / 860 / 800 / 768px 断点表头均无溢出，1280×800 无横向滚动。
- Logo：新增 `BrandLogo.vue` 内联 SVG，浅色主题实际取色 tile=rgb(238,247,244) / glyph=rgb(46,139,122)，深色 tile=rgb(20,42,39) / glyph=rgb(99,194,176)；侧栏、移动端、关于、登录、首次安装共用，页面中不再有 `/favicon.svg` 的 `<img>`；favicon 同步按 `prefers-color-scheme` 切换。
- 前端 `npm --prefix web run typecheck`、`npm --prefix web run build` 通过；`git diff --check` 通过。

## 已验证（2026-12-30）

- `web`: `npm run typecheck` 通过，`npm run build` 通过（仅 1 条 CSS order warning）；dev server `/downloads` 可访问；production bundle 默认 `http`。
- `server`: `cargo fmt --all -- --check`、`cargo clippy --all-targets -- -D warnings`、`cargo test` 通过（55 unit + 19 auth_flow + 10 auto_migrate + 3 db_backup + 1 listen_port + 1 max_concurrent + 2 rpc_settings_persist + 7 s1_flow + 6 static_spa + 1 task_scale = **105**）；真实 Windows aria2-next 3.1.5 的 **65 项** e2e 全过（原 64 项 + file_allocation 默认/热切换断言；含 12 项单端口 SPA/CSP/Cache/fallback 检查；setup/login、engine、settings→getGlobalOption、token 生命周期、RPC scope/dir 越权、addUri、pause/unpause/remove、snapshot、SSE、CORS；aria2 1.37 的 64 项此前亦通过）。另有 600 任务 scale 测试（fake aria2 混合状态 300 active / 150 waiting / 100 paused / 30 complete / 20 error）：`GET /api/snapshot` 返回全部 600 条（JSON 387,305 B，本机两次实测 ~56–75 ms），SSE 首帧 snapshot 也含 600 条（~135–188 ms）。RPC manage token 的 `changeGlobalOption` 现已把 `max-concurrent-downloads` / `max-overall-download-limit` / `split` / `max-connection-per-server` / `file-allocation`（→ `file_allocation`） / `dir` 持久化到 `app_settings`（重启保留，`GET /api/settings` 同步）。启动时已保存的 `settings.listen_port` 始终优先于 `MODL_LISTEN`（后者仅作首次默认），绑定后把实际端口写入 `<data_dir>/listen_port` 供 FPK cmd/main 就绪探测。 aria2-next 3.x 的恢复/流恢复状态固定在 `<data_dir>/aria2-state`（0700，启动前创建），修掉因 HOME 不可写导致的 error 17「Unable to remove stream recovery state」。
- Round 11（commit 554d2d7）：HTTP 503 重试对齐 Motrix — aria2 配置新增 `max-tries=0`、`retry-wait=10`、`max-file-not-found=10`（503 每 10s 重试，404 最多 10 次；避免 aria2-next 默认 `max-tries=5` 让 PikPak 直链的 503 快速失败为 error 29）；`max_concurrent` 默认 2、范围 1–5（旧库存储值 >5 在加载时 clamp 到 5，设置/RPC 校验同步收紧）；任务列表改为 Motrix 风格 10 列密网格（选择、任务、大小、进度、状态、速度、剩余时间、连接数、添加/完成时间、操作；表头可排序、骨架对齐、响应式隐藏列，保留选择/详情抽屉/暂停恢复/菜单/重试）。新增 `tests/max_concurrent.rs`，`cargo test` 104 passed；真实 Windows aria2 e2e 64/64。
- Round 12（commit 536ac5b）：内置 Aria2 Next 从 2.8.x 升级到 **3.1.5** 官方预编译二进制（x86_64 / aarch64，sha256 对官方 checksums）；3.x 对 HTTP 429/503 会自动降速/退避而不是直接失败，MoDL 仍保留 Motrix 对齐的 503 重试配置（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）；About 页与 mock 同步显示 3.1.5。真实 Windows aria2-next 3.1.5 的 64 项 e2e 全过（同时 1.37 仍通过），`cargo test` 104 项不变；两个 server 内嵌 `build.sha=536ac5b`，两包重打并通过 `verify_fpk.py --build-sha 536ac5b`。
- Round 13（commit 3f250ef）：曾按「aria2-next 3.1.5 默认 `file-allocation=none` → 64 连接在 HDD 上乱序分配 → 预览卡顿」的假设，把 `--file-allocation=falloc` 写死。后续对照确认卡顿来自资源本身（本地播放自动补帧掩盖、手动上传/换资源仍有卡顿），不是 aria2 写盘问题；`falloc` 仍保留为默认。`cargo test` 104 项、aria2-next 3.1.5 e2e 64/64 仍通过；server 内嵌 `build.sha=3f250ef`，两包重打并通过 `verify_fpk.py --build-sha 3f250ef`。
- Round 14（commit d24b524）：设置页新增「文件空间分配」`file_allocation`，`falloc`（预占空间，默认）/ `none`（边下边占）可选；`PATCH /api/settings` 经 `aria2.changeGlobalOption` 热生效，RPC `changeGlobalOption` 同步持久化，旧设置缺字段或非法值回退 `falloc`；`build_conf` 不再硬编码。设置页与新建任务把「分片数」更名为「单任务连接数（split）」，说明与每服务器连接数取较小值而非相乘。真实 Windows aria2-next 3.1.5 e2e **65/65**（原 64 + `file_allocation` 默认 `falloc` 与 `none`→`falloc` 热切换）通过；`cargo test` **105** 项（55 unit）；server 内嵌 `build.sha=d24b524`，两包重打并通过 `verify_fpk.py --build-sha d24b524`。
- 自动迁移：10 项测试覆盖空库建表/幂等、旧 0001+0002 schema 零变更接管、缺列/索引、NOT NULL 回填、可空/类型/FK 变化 rebuild 保数据；旧 DB 用真实 server 启动复验（0 changes，登录/设置/token 仍在）。`server/migrations/*.sql` 与 `sqlx::migrate!` 已删除。
- 迁移前自动备份：已有库启动时先 `VACUUM INTO` 生成 WAL 一致快照（同目录 `modl.db.bak-<unix-ms>`，保留最新 5 份）；备份失败中止启动、不执行迁移。新增 5 项测试；**升级前不再裸迁移**。
- FPK S3c / Round 14（未签名，双架构，`fnpack 1.3.4 build --nosign`；server 内嵌 `build.sha=d24b524`）：
  - x86_64 [packaging/fnos/modl.fpk](packaging/fnos/modl.fpk)：12,636,598 B，SHA-256 `ef424d19…f8b8da`；内含 x86_64 `modl-server`（9,353,240 B，`ae2d840a…fe9309`）与 Aria2 Next 3.1.5（19,248,656 B，`628dc97a…64f119`）。
  - aarch64 [packaging/fnos-arm/modl.fpk](packaging/fnos-arm/modl.fpk)：12,692,202 B，SHA-256 `e32f634b…10db5d`；内含 aarch64 `modl-server`（8,639,912 B，`48b8a164…f69c04`）与 Aria2 Next 3.1.5（18,295,512 B，`726910b2…779416`）。
  - 两包均含 `app/LICENSE`、`app/aria2/COPYING` 与最终 web 构建（21 文件 / 954,206 B；`js/app.3b4b7dc0.js` 125,412 B sha `62b6963a…5b2bd1`；`index.html` sha `9b197350…67dd24`）；二进制经 ELF 头/sha/内嵌校验，`manifest.checksum == md5(app.tgz)`，`verify_fpk.py --build-sha d24b524` 双包 OK。**尚未在 Linux/fnOS 上实际运行或真机安装**；未签名。静态检查二进制 GLIBC 符号最高：server ≥2.30、Aria2 Next 3.1.5 ≥2.35（真机未验证）。
- 没有 `/healthz` 等未鉴权探活路由；响应无 `Set-Cookie`；`/api/*` 只认 Bearer JWT。

## 安全

JWT 签名密钥、管理员密码哈希、refresh token 哈希只存在应用私有数据中。详细威胁与取舍见设计 §5.7 / §10。

## 许可

- MoDL 自研代码：GNU GPL v2.0（SPDX `GPL-2.0-only`），条款见 [LICENSE](LICENSE)。
- 内置 Aria2 Next 3.1.5（x86_64 / aarch64）：GPL-2.0，发布包附 `app/aria2/COPYING`；源码与校验值见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。
