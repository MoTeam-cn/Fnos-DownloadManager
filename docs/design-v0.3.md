# MoDL —— 独立 fnOS 下载器设计文档（v0.3）

- 状态：**草案 · 待你确认后开工**
- 日期：2026-12-30
- 工作名：**MoDL**（Mo Downloader，名字可改）
- 参考：Motrix FNOS（RockerHX/motrix-fnos @ 2e45e83，v2.0.8）。只读参考；该仓库**没有 LICENSE**，不复制它的代码、文案和界面。
- 引擎：Aria2 Next 3.1.5（GPL-2.0）
- 前端：Vue 3 + TypeScript + Vuetify 3 + webpack 5
- 后端：Rust（Axum + Tokio + SQLite）
- 修订：v0.2（2026-12-30）按 fnOS 官方开发文档补正：目录只认官方授权目录；删除未鉴权探活接口；补充 WebUI 与飞牛 Web 面板两种打开方式。
- 修订：v0.3（2026-12-30）管理端鉴权彻底去掉 Cookie：access JWT（15 分钟，Authorization Bearer）+ 可轮换 refresh token（30 天）；并记录 fnOS 官方/社区令牌方案核实。

---

## 0. 结论（TL;DR）

可行。这个方向比“在 PikPakWeb 里塞一个下载页”重，但**独立 FPK + 单端口 + token 分权**是对的：产品边界干净，权限也不用再求别人。做法上不重写下载引擎——Aria2 Next 本身能力完整，我们重写的是**它的权限层、生命周期和界面**。

| 项 | 结论 |
| --- | --- |
| 形态 | 独立 fnOS FPK 应用（有自己的图标、入口、安装向导、生命周期） |
| 入口 | ① 直接 WebUI：`http://<NAS>:16800/`；② fnOS Web 桌面应用图标 → `type: iframe` 在 fnOS 面板内加载同一个 SPA |
| 前端 | Vue 3 + TypeScript + **Vuetify 3** + **webpack 5** + Pinia + Vue Router |
| 后端 | **Rust**（Axum / Tokio / SQLx-SQLite）；不是必须，但推荐 |
| 引擎 | Aria2 Next 3.1.5 作 sidecar，只监听 127.0.0.1 随机端口，外部完全不可见 |
| 端口 | **一个**对外端口（默认 16800），同时挂 Web UI、`/api`、`/api/events`、`/jsonrpc` |
| RPC 权限 | aria2 JSON-RPC 兼容；**同一端口，不同 token 不同权限**（scope + 目录白名单） |
| 管理端登录 | **零 Cookie**：access JWT（HS256，15 分钟）+ 可轮换 refresh token（30 天）；`Authorization: Bearer` |
| 状态 | SQLite 存账号/设置/token/审计；任务事实以 Aria2 为准（另加轻量 task_meta） |
| 第一优先 | **前端交互**。列表、新建任务、暂停/继续、删除这几条路必须顺手 |
| 参考边界 | 学它的 FPK 外形和原始 Motrix 的操作习惯；不学它的“受控白名单”；不抄代码 |

一句话：**把 Aria2 的完整能力关进我们自己的单端口网关，用 token 做分权，前端用 Vue 3 + Vuetify 写一套真给人用的下载管理器。**

---

## 1. 为什么要做一个新的

Motrix FNOS 的毛病已经被验证清楚了：

- 17081（回环 Proxy）和 17082（LAN）共用同一套受控 JSON-RPC 白名单，只实现 `aria2.getVersion` / `aria2.getGlobalOption` / `aria2.addUri` + `system.multicall`。`aria2.tellActive` / `tellWaiting` / `tellStatus` 全部返回 `-32601`。
- 即便把端口转到 17081 也一样。它把“远程推送”和“完整管理”故意拆开了，且文档明确不承诺兼容 Aria2 Explorer / AriaNg。
- 于是 PikPakWeb 的前端队列（要探并发、要轮询任务）永远接不上。
- 它的前端交互不好用，这个不用再多说。

我们需要的不是补它的洞，而是：**引擎用现成的，RPC 和权限自己做，界面按“日常工具”重新设计。**

参考仓库的定位：只看它的 FPK 平台知识、Aria2 Next 的二进制来源和“原版 Motrix 有哪些操作”。它的业务代码不进入我们仓库。

---

## 2. 目标与非目标

### v1 必须做到（验收线）

1. 从 fnOS 应用中心安装 FPK，设置管理密码后能打开 Web UI；应用重启/系统重启后能自动恢复。
2. 能新建任务：粘贴多行 URL、磁力链接、上传 `.torrent`；能做暂停、继续、移除、删除任务和文件、批量操作。
3. 能设置：下载目录、并发上限、全局限速、端口、主题；设置生效且掉电/重启后保留。
4. **PikPakWeb 的现有前端队列无需改代码就能用**：在 PikPakWeb 的 aria2 配置里填 `http://<NAS>:16800/jsonrpc` 和我们的 token 即可，`getVersion` / `getGlobalOption` / `tellActive` / `tellWaiting` / `tellStatus` / `addUri` 全部通畅。
5. 能管理 RPC token：新建、勾选 scope、限制目录、设置有效期、轮换、禁用、删除；越权调用返回明确的权限错误。
6. 在 600~1000 条任务下列表仍然流畅；桌面和手机浏览器都可用。
7. 任务状态在引擎重启后能恢复（Aria2 session）；已停止的任务也能在列表里看到。

### v1 不做（留到后续）

- 多用户/账号共享、公网访问内置 HTTPS、插件系统、RSS、定时任务、媒体刮削。
- 自研下载引擎、自己实现 BT/DHT（交给 Aria2 Next）。
- “极速”“智能”这类营销话术和 AI 助手。
- 接管 Motrix FNOS 的旧数据/旧任务：我们全新安装，不迁移；原下载文件还在原地，但旧任务记录不导入。
- BT 文件选择、任务排序拖动、代理规则等先放入 M2+（视进度决定）。

---

## 3. 总体架构

~~~text
桌面浏览器 / 手机浏览器 / fnOS App WebView / PikPakWeb
              │  http://<NAS>:16800  （唯一对外端口）
              ▼
   ┌──────────────────────────────────────────────┐
   │  modl-server（Rust / Axum）                   │
   │  /            静态 SPA（Vue 3 + Vuetify）      │
   │  /api/*       Web 管理 API（access JWT）          │
   │  /api/events  SSE 状态推送                     │
   │  /jsonrpc     aria2 JSON-RPC 兼容 + token 鉴权  │
   │  生命周期管理 / token 权限 / SQLite / 审计     │
   └───────────────┬──────────────────────────────┘
                   │ 127.0.0.1:随机端口 + 随机 secret
                   ▼
   ┌──────────────────────────────────────────────┐
   │  Aria2 Next 3.1.5 sidecar（真正的下载引擎）    │
   └──────────────────────────────────────────────┘
~~~

### 3.1 一个端口，四类入口

| 路径 | 认证 | 用途 |
| --- | --- | --- |
| `/` | 无（静态资源） | Web UI；未登录由前端跳登录页 |
| `/api/*` | 管理员 access JWT（`Authorization: Bearer`；仅 setup/login/refresh 免鉴权） | UI 专用 REST API |
| `/api/events` | 同上（fetch 流式读取） | SSE：快照/变化推送 |
| `/jsonrpc` | RPC token（见 §5） | aria2 JSON-RPC 兼容入口；PikPakWeb、AriaNg 等机器客户端 |

**默认端口 16800**（对齐原版 Motrix 的常见端口），安装时可改。整个应用只有这一个 TCP 监听端口；内部引擎端口绑 127.0.0.1，用随机空闲端口，不写进 FPK 端口声明，也不对外暴露。

**不设任何未鉴权的探活/健康检查接口。** 运行状态（引擎状态、版本、启动时间）只在管理员登录后由 `GET /api/system` 返回；FPK 的 `cmd/main status` 用 PID/运行态文件 + `service_port` 判定。

**不使用 Cookie**：`/api` 不读 Cookie、任何响应都不发 `Set-Cookie`。

不再有 17080 / 17081 / 17082 这种三分法。Web UI、管理 API、RPC 全部同源：一个端口、一套权限模型。

### 3.2 数据与文件

- 应用私有数据（fnOS 应用数据目录，最终以 FPK 环境变量为准）：`modl.sqlite`、`aria2.session`、`aria2-state/`（aria2-next 恢复/流恢复状态，0700）、`logs/`、`aria2.conf`（运行时生成，权限 0600）。
- 应用以专用包用户运行（`config/privilege` 的 `run-as=package`），不会天然拥有用户存储空间的写权限。
- 可写下载目录**只来自 fnOS 的授权目录**：用户在飞牛应用设置里添加，应用进程内读 `TRIM_DATA_ACCESSIBLE_PATHS`（冒号分隔）。我们自己的设置里不提供任意路径输入。
- 内部数据用 `TRIM_PKGVAR` / `TRIM_PKGETC` 等官方环境变量；下载写入只发生在已授权目录（或其子目录）里。
- 数据库只存“我们的东西”：管理员密码哈希、auth_sessions / refresh_tokens、设置、RPC token、审计、轻量 task_meta。
- 任务的运行事实（状态、进度、文件列表）来自 Aria2；不实时复制到数据库。重启后靠 Aria2 session 恢复。

### 3.3 两种入口，同一份 SPA

官方文档的「应用入口」写在 `app/ui/config`。我们只写一份前端，用它挂两个入口：

| 入口 | 用户怎么进 | 说明 |
| --- | --- | --- |
| 直接 WebUI | 浏览器打开 `http://<NAS>:16800/` | 独立端口服务，全屏浏览器；用我们自己的管理员密码登录 |
| 飞牛面板入口 | 飞牛 fnOS Web 桌面出现 MoDL 图标，点击后在 fnOS 桌面窗口内用 iframe 加载同一个 `http://<NAS>:16800/` | `app/ui/config` 的 `type: "iframe"`；同源同 JWT 存储，不另做一套前端 |

`app/ui/config`（草案）：
~~~json
{
  ".url": {
    "modl.main": {
      "title": "MoDL",
      "icon": "images/icon_{0}.png",
      "type": "iframe",
      "protocol": "http",
      "port": "16800",
      "url": "/",
      "allUsers": false,
      "control": { "accessPerm": "readonly" }
    }
  }
}
~~~
- manifest 里 `desktop_uidir=ui`、`desktop_applaunchname=modl.main`（应用中心卡片打开这个入口）。
- `allUsers=false` + `control.accessPerm=readonly`：只有管理员看得到，普通用户在应用设置里也改不了；符合我们 v1 单管理员的范围。
- `type: iframe` 是“在飞牛 fnOS 桌面窗口内打开”；`type: url` 是浏览器新标签。我们选 iframe；直接 WebUI 不依赖 fnOS 登录态，用独立端口。
- 面板内嵌时前端检测 `window.self !== window.top`：减少外层留白、收起重复标题、侧栏可折叠；同一路由/状态/登录。
- 手机飞牛 App 打开时，可用官方 `feature.app` WebUI 容器字段（1.36.0+）控制导航条背景等；v1 只设 `backgroundColor` 对齐主题，其余默认。
- 不接统一网关（`/app/modl` + Unix Socket + X-Trim-* Header）；v1 以简单直连为先。若以后要按 fnOS 用户分权（多用户/个人授权/ACL），再单独设计统一网关入口。

---

## 4. 技术选型

### 4.1 前端：Vue 3 + TypeScript + Vuetify 3 + webpack 5

- 按你的要求：**Vue 3 + Vuetify 3 + webpack 5**，不用 Vite。
- 组成：`vue` 3 + `vue-router` 4 + `pinia` + `vuetify` 3 + `@mdi/js`（线性图标）+ `sass`。
- 构建：`webpack` 5 + `vue-loader` 17 + `ts-loader` + `sass-loader` + `css-loader` + `webpack-dev-server`。开发时 dev server 代理 `/api`、`/jsonrpc` 到 Rust 的 16800；生产产物带 contenthash，交给 Rust 静态托管（可以直接 `include_dir`/`rust-embed` 打进二进制，或放同目录 `web/`）。
- Vuetify：用它的表单、菜单、对话框、snackbar、虚拟滚动等基础控件；**但不要默认的 Material 示例外观**。主题和核心列表用我们自己的 CSS + 设计 token。
- 状态：Pinia 管 UI 状态和快照；原始数据只由后端给，前端不自己拼 aria2 参数。
- 类型：前后端共享一份 `openapi`/TypeScript 类型（可手工维护）确保 `TaskSnapshot` 等字段一致。
- 测试：`vue-tsc` 类型检查 + Vitest（纯逻辑/组件）+ 后端 `cargo test` + 品牌 E2E（Playwright，可在 CI 的 ubuntu 上跑）。

### 4.2 后端：Rust 是推荐，不是信仰

你说“应该必须是 Rust？”——**技术上不是必须**，但这类应用我推荐 Rust：

- 单二进制、低常驻内存，适合丢在 NAS 上一直跑；x86_64 / aarch64 都能交叉编译或原生构建。
- 子进程/信号/超时/优雅退出这套东西，Tokio 写起来稳；失败后重启 Aria2 sidecar 也安全。
- Axum + tower-http 做单一监听器、静态资源、SSE、CORS 都成熟。
- 这个项目的核心是**鉴权网关 + 权限判断 + 生命周期**，是 Rust 擅长的类型严谨场景。
备选：Go 能更快写，但需要重搭子进程/SSE 和习惯。综合选 **Rust 1.x 稳定版 + Axum 0.8 + Tokio + SQLx(SQLite) + Serde + reqwest**；数据库访问用参数化 SQLx 查询，schema 迁移采用 GORM AutoMigrate 风格的声明式模型迁移（2026-12-30 决定，见 [auto-migration.md](auto-migration.md)），不再手写 SQL 迁移文件。
密码哈希用 Argon2id；access JWT 用 HS256 签名；refresh token / RPC token 用 CSPRNG 生成、库里存哈希；不手写加密。

不引入 Electron/Tauri：我们是 Web 应用；浏览器就是 UI。也不引入 Node 后端：FPK 里只带静态资源与 Rust 二进制。

### 4.3 引擎：Aria2 Next 3.1.5

- 直接用上游 Aria2 Next 3.1.5 的 Linux x86_64 / aarch64 二进制，随 FPK 分发；校验 sha256。它是 GPL-2.0：关于页和发布包附 `COPYING` 与源码链接，发布时保留 GPL 合规。
- Round 12（commit 536ac5b）：内置 Aria2 Next 升级到 3.1.5 官方预编译二进制（x86_64 / aarch64；与上游 checksum 对应行一致）；3.x 对 HTTP 429/503 会自动降速/退避，而不是直接失败；GLIBC 符号最高 2.35（静态检查，真机未验证）。
- 启动参数（内部）：`--enable-rpc=true`、`--rpc-listen-all=false`、`--rpc-listen-port=<随机空闲端口>`、`--rpc-secret=<每次启动随机>`、`--save-session=<data>/aria2.session`、`--input-file=<data>/aria2.session`、`--save-session-interval=30`、`--state-dir=<data>/aria2-state`（必须位于 MODL_DATA_DIR 且目录 0700，避免 aria2-next 3.x 默认落到不可写的 HOME 导致 error 17）、`--continue=true`、`--file-allocation=<设置 file_allocation，默认 falloc；可选 none>`、`--max-concurrent-downloads=<设置，默认 2、范围 1–5>`、`--max-download-result=1000`、`--max-tries=0`、`--retry-wait=10`、`--max-file-not-found=10`（对齐 Motrix 的 503 重试：503 每 10s 无限重试，404 最多 10 次；避免 aria2-next 默认 max-tries=5 连续 503 快速失败 error 29）。
- Round 13（commit 3f250ef）：曾按「aria2-next 3.1.5 默认 `file-allocation=none` → 64 连接在 HDD 上乱序分配 → 预览卡顿」的假设，把 `--file-allocation=falloc` 写死。后续对照确认卡顿来自资源本身（本地播放自动补帧掩盖、手动上传/不同资源也有卡顿），不是 aria2 写盘问题；`falloc` 仍保留为默认。Round 14 起设置页可选「预占空间（falloc）」或「边下边占（none）」：`PATCH /api/settings` 经 `aria2.changeGlobalOption` 热生效，RPC `changeGlobalOption` 也持久化；旧设置缺字段/非法值回退 `falloc`。设置页的「分片数」更名为「单任务连接数（split）」。`cargo test` 105 项。
- secret 不放进命令行（`ps` 可见）——写进私有 data 目录、权限 0600 的运行时配置文件。
- 生命周期：start → 轮询 `getVersion` 就绪 → ready；stop 时先 `aria2.saveSession` 再 `aria2.shutdown`，超时后 kill；崩溃时指数退避重启，UI 顶部提示“引擎异常，正在重启（第 N 次）”。
- 引擎的完整 RPC 只给 modl-server 用；UI 和 PikPakWeb 永远只对 16800 说话。

---

## 5. 单端口 + token 分级权限（这一版的核心设计）

### 5.1 三种身份，互不混用

| 身份 | 凭证 | 用在哪 | 能做什么 |
| --- | --- | --- | --- |
| 管理员（人） | 安装时设的管理密码 → 登录换 **access JWT**（`Authorization: Bearer`，15 分钟）+ refresh token（30 天，可轮换） | `/api/*`、`/api/events` | 全部 UI 操作 + 设置 + token 管理 |
| RPC token（机器） | 我们发出的随机 token；`params[0] = "token:<token>"` 或 `Authorization: Bearer <token>` | `/jsonrpc` | 按 scope + 目录白名单授权 |
| 内部引擎 secret | 每次启动随机，只藏在 Rust 进程里 | 127.0.0.1 内部端口 | 只有 modl-server 能用；永远不外泄 |

为什么需要 Rust 网关：Aria2 原生的 `rpc-secret` 只有一个值，**没有权限概念**。我们的做法是：Aria2 真正的 secret 永远不出进程；对外只发我们自己的 token。网关先校验 token → 检查 scope/目录 → 再把请求用内部 secret 转给 Aria2。

### 5.2 scope 设计（同一端口，不同 token 不同权限）

| scope | 含义 | v1 允许方法（摘要） |
| --- | --- | --- |
| `read` | 看得到 | `aria2.tellActive` / `tellWaiting` / `tellStopped` / `tellStatus` / `getGlobalStat` / `getFiles` / `getUris` / `getOption` / `getGlobalOption` / `getPeers` / `getServers` |
| `add` | 能加任务 | `aria2.addUri` / `addTorrent` / `addMetalink` |
| `control` | 能控制任务 | `aria2.pause` / `unpause` / `forcePause` / `pauseAll` / `unpauseAll` / `remove` / `forceRemove` / `removeDownloadResult` |
| `manage` | 能改设置 | `aria2.changeOption` / `changeGlobalOption` / `saveSession` / `purgeDownloadResult` |

补充规则：
- 任意组合 scope，不强制“全有或全无”。`manage` 不包含 `control`，需要的话自己勾。
- `aria2.getVersion` 永远匿名可调（和 aria2 一样，用来判断连通性）。
- `system.multicall` 可以拆开每个子调用单独鉴权；任一子调用越权就拒绝该子调用。
- **不暴露** `aria2.shutdown` / `forceShutdown`（生命周期由应用控制），也不允许通过 `changeGlobalOption` 改 `rpc-secret` / `rpc-listen-*` / session 路径等内部项。
- 所有 `getOption` / `getGlobalOption` 的返回都经过白名单清洗：去掉 `rpc-secret`、代理凭据、内部路径等敏感字段，同时保留 PikPakWeb 要读的 `max-concurrent-downloads` / `dir` / `max-connection-per-server` / `split` / `min-split-size` / `user-agent` 等。
- 按 UI 模板：**PikPakWeb 推送** = `read` + `add`（正好够它探并发、轮询、addUri，不能删/改设置）；**只读监控** = `read`；**完全控制** = 四项全选；**自定义** = 自己勾。

### 5.3 token 模型

字段：id、名称、token 前缀（UI 展示用）、token 哈希、scopes、allowed_dirs、expires_at（可空）、last_used_at、last_used_ip、created_at、revoked_at。
- token 格式：`mdl_` 前缀 + 32 字节 CSPRNG 的 base64url。**明文只显示一次**；数据库只存 SHA-256；比较用常量时间。
- 新建后弹窗只显示这一次，带“复制”；离开后无法再查看，只能轮换。
- 可轮换、禁用、删除；最后使用时间/来源 IP 记录（更新做节流，避免每次 poll 都写库）；可选过期时间。
- 请求认证两种写法都支持：`params[0] = "token:<token>"`（aria2 惯例，PikPakWeb 现状）或 `Authorization: Bearer <token>`。网关会剥掉这个 token，换成内部 secret 再转发。
- 错误码：无/错 token → `-32001 Unauthorized`；token 过期/禁用 → `-32002 Token expired or disabled`；scope 不足 → `-32003 Forbidden: requires scope <x>`（`error.data` 带 `requiredScope`）；目录越界 → `-32004 Directory not allowed`。未知方法才是 `-32601`。

### 5.4 目录白名单：只认 fnOS 的授权目录（v0.2 已按官方文档改）

官方文档核实（详见 §11）：
- 应用默认以专用包用户运行（`config/privilege` 的 `run-as=package`），不会天然拥有用户存储空间写权限。用户先授权目录，系统才会把对应路径的 ACL 授予应用用户。
- 官方叫「用户授权的可访问路径」：环境变量 `TRIM_DATA_ACCESSIBLE_PATHS`，多个用 `:` 分隔；`manifest` 的 `disable_authorization_path=false` 才会有“授权目录”设置。
- 不接开放 API 时，由用户在飞牛应用设置里手动添加授权目录；接 `trim.file.sharedAccess` 才能用 `pickSharedFile` 在应用内弹选择器（后续可选，见 §8）。
- 所以我们**不提供任意本地路径输入**；设置里的「默认下载目录」必须从已授权目录里选。没有授权目录时，不让添加任务，显示“去飞牛应用设置 → 授权目录”的引导 + 刷新按钮。
- 每个 RPC token 的 `allowed_dirs` 只是已授权目录的子集。`aria2.addUri` / `addTorrent` 的 `dir` 必须落在该 token 允许的授权目录（或其子目录）；未传就用 token 可访问的默认目录。
- 规范化后按路径边界判断；拒绝 `..`、空字节、`/vol1/share-other` 这类前缀伪装和符号链接逃逸。写/删前按官方建议判定 `writable` / `deletable`；没有 `manage` 的 token 不能改全局目录，有 `manage` 也只能在授权目录范围内改。
- 官方还提醒：授权目录只解决“应用用户 ACL”，不代表当前登录的 NAS 用户有权限；多用户场景需用统一网关的 `X-Trim-Userid` + `trim.file.checkUserACL`。v1 只有管理员、入口 `allUsers=false`，不向其他 NAS 用户开放；如果以后要多用户，再走统一网关挂这个检查（§3.3、§11）。
- 这样 PikPakWeb 即使 token 泄露，最多也只能往你指定的授权子目录里加任务/看任务，不能删文件、不能改设置。

### 5.5 CORS 与浏览器

- `/jsonrpc` 支持 `OPTIONS` 和 `Access-Control-Allow-Origin`，来源必须命中 `allowed_origins` 设置。默认只加 PikPakWeb 的生产来源（`https://pikpak-web-8dq.pages.dev`），你可在 UI 里增删。
- PikPakWeb 现在用 `Content-Type: text/plain` 发 JSON（避免预检）——照常接受；同时兼容 `application/json` 的预检。
- `/api/*` **不使用 Cookie**，改为 `Authorization: Bearer <access JWT>`；无 Cookie 自动携带，CSRF 面消失。`/api` 不开放跨源 CORS；写请求仍校验 Origin 作纵深防御。
- 同名 `Authorization: Bearer` 在两个作用域含义不同：`/api/*` 只认管理员 access JWT；`/jsonrpc` 只认 RPC token。两者互不通用。
- 部署在局域网即可；默认 `0.0.0.0:16800`。若以后要公网，请自己套 HTTPS 反代；v1 不内置 TLS。

### 5.6 请求与响应例子

~~~json
// PikPakWeb 的调用：read+add token
{"jsonrpc":"2.0","id":"pikpak-edge-1","method":"aria2.tellActive","params":["token:mdl_xxxxxxxx"]}
~~~

~~~json
// 这个 token 没有 control，于是 pause 被拒：
{"error":{"code":-32003,"message":"Forbidden: requires scope control","data":{"requiredScope":"control"}},"id":"x","jsonrpc":"2.0"}
~~~

~~~json
// 带目录的添加（适配 PikPakWeb 现在的 addUri + dir 用法）
{"jsonrpc":"2.0","id":"x","method":"aria2.addUri","params":["token:mdl_xxx",["https://..."],{"dir":"/vol1/1000/Downloads/电影/片名"}]}
~~~

写入 `/api` 的交互全部走管理员 access JWT，不复用 RPC token。

### 5.7 管理端 JWT 方案（v0.3，替代 HttpOnly 会话 Cookie）

**先核实“飞牛官方推荐什么”**：截至 2026-12-30，fnOS 官方文档**没有**给独立端口 FPK 规定用户登录 JWT 的算法、claims 或签发流程。官方 FAQ 的要求是：“应用应验证访问者身份，并检查其是否有权访问对应的数据或功能。确需使用独立端口提供服务时，也应自带鉴权。”官方最推荐的是**统一网关**——复用 NAS 登录态并转发 `X-Trim-Userid` / `X-Trim-Isadmin` / `X-Trim-Username`。`TRIM_API_TOKEN` 是系统给应用后端调开放 API 的服务令牌，只能后端用、不能下发前端、不能当用户登录令牌。所以管理端登录只能我们自己设计；下面按成熟的 bearer-token 实践定，并写进 §11 的核实记录。

**为什么不是“一个 7 天长命 JWT”**：JWT 适合短期、无状态校验；如果把它长期存 localStorage，泄漏后在到期前很难撤销。采用业界常用的 **access + rotating refresh**：短命 access 走每个请求；refresh 由服务端保存哈希，可轮换、可重放检测、可立即撤销。

| 令牌 | 形态 | 寿命 | 存在哪 | 用在哪 |
| --- | --- | --- | --- | --- |
| **access token** | JWT（HS256） | 15 分钟 | 只存在 JS 内存（Pinia / auth module） | `Authorization: Bearer <jwt>` 调 `/api/*`、`/api/events` |
| **refresh token** | 32 字节 CSPRNG 随机串（**不是 JWT**） | 30 天，单次轮换 | “保持登录”：localStorage；否则 sessionStorage | 只调 `POST /api/auth/refresh` |
| RPC token | `mdl_` 前缀随机串 | 可设过期 | 数据库哈希 | `/jsonrpc`，不是登录令牌 |
| TRIM_API_TOKEN | fnOS 注入 | 系统管理 | 仅后端 env | 调 fnOS 开放 API，永不下发前端 |

**access JWT claims**：`iss:"modl"`、`aud:"modl-api"`、`sub:"admin"`、`role:"admin"`、`sid:<auth_session id>`、`av:<auth_version>`、`iat`、`nbf`、`exp`、`jti`。HS256，签名密钥 32 字节随机（首次安装生成，存应用私有数据，不写日志）；严格校验 `alg` / `iss` / `aud` / `exp`，拒绝 `none`。JWT 只装这些标识，不放用户名、密码、邮箱或任何密钥。密码修改或“退出全部设备”把 `auth_version` +1，旧 access 下次校验 `av` 时立刻失效（一次 SQLite 主键读取，可做 1 秒内存缓存）。

**流程**：
1. `POST /api/auth/login {password}`：Argon2id 校验通过 → 建一条 `auth_sessions`（sid）并签一张 `refresh_tokens` → 返回 `{access_token, access_expires_at, refresh_token, refresh_expires_at}`。**响应不设任何 Set-Cookie**。
2. 前端 access 只放内存；刷新页面后先用 refresh 调 `POST /api/auth/refresh` 换新 access。收到 401 `token_expired` 时也静默刷新一次并重试原请求；仍失败才跳登录。
3. 每次 refresh 都轮换：旧 refresh 标 `used_at` 并立即失效、发新 refresh（同 sid）；已用 refresh 被再次提交 → 撤销整个 `auth_sessions.sid`（重放检测）。多标签用 `BroadcastChannel("modl.auth")` 做单飞刷新/同步登录态，避免两个标签同时消费同一个 refresh。
4. `POST /api/auth/logout` 撤销当前 `auth_sessions.sid`（该会话全部 refresh_tokens 失效）；`POST /api/auth/logout-all` 撤销全部会话并 `auth_version+1`。前端清内存/localStorage，并通过 BroadcastChannel 通知其他标签。
5. `POST /api/auth/password`（修改密码）→ 重设哈希 → `auth_version+1`、撤销全部 refresh。
6. 未带/无效 JWT → 401 `invalid_token`；过期 → 401 `token_expired`。响应体统一 `{error:{code,message}}`。
7. **零 Cookie**：不读 `Cookie`，不发 `Set-Cookie`，不使用 HttpOnly/SameSite；因此不会污染同主机的 fnOS 会话，也没有 CSRF。`/api/*` 不开放跨源 CORS；写请求仍校验 Origin 作纵深防御。localStorage/sessionStorage 按 origin（含端口）隔离，只属于 16800。
8. `GET /api/events` 的 SSE 用 `fetch(url, {headers: {Authorization: "Bearer …"}})` 读 ReadableStream 自行解析，不用原生 EventSource（它不能设 header），也**不把 JWT 放 URL**。断线用 AbortController + 指数退避重连。
9. 存储取舍：不用 HttpOnly 后 token JS 可读，XSS 是主要威胁。措施：严格 CSP（`default-src 'self'`、`connect-src 'self'`、禁第三方脚本/字体；Vuetify 需要时可保留 `style-src 'self' 'unsafe-inline'`）、不使用 `v-html`、依赖审计、iframe 的 `frame-ancestors` 仅放 fnOS 来源。JWT 不放 localStorage；只放可撤销的 refresh token。localStorage/sessionStorage 按 origin（协议+主机+端口）隔离，16800 的存储不会被 fnOS 面板端口读到。

说明：`/api/*` 与 `/jsonrpc` 同名 `Authorization: Bearer` 互不通用——前者只认 access JWT，后者只认 RPC token。

---

## 6. 前端设计（重点）

### 6.1 设计原则：像一个好用的小工具，不像 AI 展板

- **目标是每天打开 5 次都不烦**：新建、暂停、继续、找到刚下完的文件，每个动作 1~2 次点击。
- **信息密度优先**：任务列表是主角，一屏看得到足够多；不要大卡片墙、英雄区、欢迎语。
- **一个强调色**：只用主色 + 语义色（成功/警告/错误），其余靠层级、分隔线、留白。禁止渐变、发光、玻璃拟态、悬浮球。
- **文案说人话**：按钮=动词（新建任务 / 开始下载 / 继续 / 移除任务 / 删除任务和文件…）；不用“智能”“一键”“极致”“AI”。
- **不隐藏操作**：桌面 hover 才显示动作，但键盘 focus 也显示；触屏常显。危险动作永远单独确认。
- **状态不跳**：进度/速度用固定宽等宽数字；速度平滑 5 秒；列表刷新不清空输入、不闪 skeleton。
- **动静有度**：150ms 的过渡，尊重 `prefers-reduced-motion`；不搞弹簧、弹跳、漂浮。

### 6.2 视觉 token（Vuetify theme 上再包一层自己的 token）

| token | 建议 |
| --- | --- |
| 背景 | 浅色 #f6f7f8 / 深色 #0f1114，**不是纯黑纯白** |
| 表面 | #ffffff / #171a1f；只有一层，不用 3 层阴影叠卡片 |
| 主色 | 低饱和青绿（如 #2e8b7a）+ 深色模式提亮；与 PikPakWeb 现有主题保持同一色系（最终对齐其 token） |
| 语义 | 成功绿、警告琥珀、错误红；错误不要只靠颜色，配文字/图标 |
| 边框 | 1px 低对比灰；hover 行只改背景与边框，不放大位移 |
| 圆角 | 输入/按钮 6px，对话框 10px，任务行 0~6px；不要全站 24px 大圆角 |
| 字体 | 系统无衬线中文栈；数字用 tabular-nums；文件大小/速度固定宽度 |
| 间距 | 4 的倍数；主栏左右 24px；列表行 56–64px |
| 图标 | @mdi/js 线性图标 20px；不用 emoji |

**反 AI 味清单**：无紫色渐变、无大标题 Hero、无装饰性插画、无“发现更多”、无自动轮播、无假数据卡片、无“智能推荐”、无 emoji 图标。空状态一句话 + 一个主按钮，够了。

### 6.3 信息架构

~~~text
┌──────────────┬──────────────────────────────────────────────────┐
│ MoDL         │  下载                       [搜索…]  [+ 新建任务] │
│              │  下载中 12 · 等待 38 · 已暂停 2              12.4 MB/s │
│ ● 下载   52  │  [全部] [下载中] [等待中] [已暂停]  排序 ▾   ⋮ │
│ ✓ 已完成 831 │  ──────────────────────────────────────────────── │
│ ! 失败    2  │  ☐ filename…              12.4 MB/s  51%  ⋮     │
│              │    ▓▓▓▓▓▓░░░░░ 4.2 / 8.1 GB · 剩余 2:13          │
│              │  ──────────────────────────────────────────────── │
│ 设置          │  ☐ filename 2…            等待中（第 3 位）      │
│ RPC 凭据      │  ──────────────────────────────────────────────── │
│ 关于          │  ☐ filename 3…            已暂停 12%             │
│              │                                              │
│ ● 引擎正常    │                                              │
└──────────────┴──────────────────────────────────────────────────┘
~~~

- **左侧栏**：下载（未完成：active+waiting+paused）、已完成、失败；底部：设置、RPC 凭据、关于；最底一行引擎状态点 + 总速度。
- 主区域：标题行（页面名 + 计数）+ 搜索 + “新建任务”主按钮；下面是统计行与筛选 chips；再下是任务列表。
- 详情用右侧抽屉（宽 380–420px）；点击任意任务行打开，URL 带 `?task=<gid>`，刷新/返回还在。
- 点击已完成/失败行进入详情抽屉，不做“只有列表没有详情”。
- 手机：侧栏收起，顶部简化 + 底部三个入口；对话框全屏。

### 6.4 任务列表：每一行都要好读、好点

**行结构（桌面，两行式，无卡片）**
- 第一行：选择框（可隐藏，选中后显示）→ 文件类型小图标 → 文件名（超长省略，hover 看全名）→ 右侧、仅下载中显示速度 → 悬停才出现的操作（暂停/继续、更多 ⋮）。
- 第二行：进度条（占主宽度）+ 百分比 + `4.2 / 8.1 GB` + 剩余时间；在下载中才显示速度；等待中显示“排队中 · 第 3 位”；已暂停显示“已暂停 · 12%”；已完成显示“已完成 · 8.1 GB”；失败显示错误原因 + “重试”。
- **整行可点** → 打开详情。复选框、按钮、菜单点击不触发抽屉。
- 行悬停：抬起 1px 背景 + 显示操作；不会导致行高变化（动作区固定宽度，transition opacity/visibility）。键盘 focus-visible 同样显示。
- 进度条：细 4px，背景低对比，填充主色；`aria-valuenow`；不用彩虹色。等待/暂停不画“假进度”。
- 文件名：优先 `bittorrent.info.name` → 首文件 basename；极端长名截断，tooltip 显示全名。
- 下载速度用 5 秒 EMA 平滑，避免每秒数字狂跳；文件大小用 KB/MB/GB 自适应；剩余时间 <1 分钟显示秒，未知显示 `—`。
- 列表排序：默认 **加入队列顺序**（Aria2 的队列顺序），可切 名称 / 大小 / 进度 / 速度；切换是用户选择，记住在 localStorage/URL。
- 列表滚动用虚拟滚动（`v-virtual-scroll` 或自写）；1000 条不卡。

**筛选/搜索**
- 顶部 chips：全部 / 下载中 / 等待中 / 已暂停，括号显示数量；点击即时筛（前端筛，不重新请求）。
- 搜索：文件名、GID、保存路径；输入即筛选（debounce 200ms）；`/` 聚焦搜索；`Esc` 清空并退出。
- 空状态：`还没有下载任务` + `新建任务` 按钮；筛选空：`没有“等待中”的任务` + `清除筛选`。不要大插画。
- 加载中：首次用 3 行骨架；后续刷新保留现有行，不清屏。

### 6.5 新建任务对话框（第一优先级）

- 触发：右上角 `新建任务`；快捷键 `N`。
- 打开后 **自动焦点在 textarea**：占位“粘贴 URL 或 magnet，一行一个”。支持 `http(s)://`、`ftp://`、`magnet:`、`.torrent` 拖入。
- 自动 trim、去空行、去重（当前列表里已有相同 URL 的警告，但不阻止）。输入时实时显示“将添加 N 个任务”。
- “选择 .torrent 文件”：点按钮或把文件拖到区域；支持多选。文件大小上限与类型校验在前端先做。
- “保存到”：默认=设置里的默认下载目录；下拉可改（来自管理员设置且被 token 允许的目录——本弹窗走管理员登录，用全部授权目录）。高级选项折叠。
- 提交：`开始下载` 主按钮 + `Ctrl/Cmd+Enter`。提交时关闭按钮禁用；逐条显示结果。**部分失败不回滚已成功的**：失败行留在 textarea 并标注原因，成功的从输入移除；全部成功则关闭对话框 + toast `已添加 3 个任务`，自动切到下载中并滚动到新任务。
- 磁力链接：刚加入时状态 `正在获取元数据…`（不显示假进度），随后变成真实任务名与大小；`getVersion` 等不可用按钮禁用。
- 对话框不要做成三步向导：默认只有 textarea + 保存位置 + 开始下载，高级选项收起来。

### 6.6 任务详情抽屉

- 头部：文件名（可换行但不溢出）+ 状态标签 + 关闭；大进度/速度（下载中）。
- 信息：保存路径（点一下复制，toast `已复制路径`）、大小、已下载、连接数、GID（小号等宽，可复制）、保存目录、所属 token?（不用）。
- 操作：暂停/继续（主按钮）、重试（失败时）、复制源链接、打开所在目录（后面可做，浏览器无法直接打开 NAS 文件管理器则先不给假按钮）、移除任务、删除任务和文件…
- 种子/磁力：显示文件列表（name、size、progress）；v1 只读列表，文件选择放后续。
- 用 `v-navigation-drawer` 或自定义 side sheet；移动端改为 bottom sheet。Esc 关闭，关闭后焦点回到原来的行。

### 6.7 批量操作与键盘

- 勾选任务后，列表上方出现 **批量操作条**：`已选 4 项` + 暂停 / 继续 / 移除 / 删除任务和文件…（危险项排最后）+ `清除选择`。
- 支持 `Shift` 连选、`Ctrl` 点选、`Ctrl/Cmd+A` 选中当前可见列表、`Esc` 清空。
- 快捷键：`N` 新建任务，`/` 搜索，`Enter` 开详情，`Space` 暂停/继续当前焦点项（输入框内不触发），`Delete` 移除（弹确认），`Esc` 关弹窗/抽屉。设置里放一张小快捷键表。
- 批量结果逐项报告：`3 个已暂停，1 个失败（任务已结束）`，错误可展开；不会静默吞错。

### 6.8 删除语义：绝不模棱两可

- `移除任务`：停止并从列表移除，**保留已下载文件**；toast：`已移除，文件保留在 /vol1/...`。
- `删除任务和文件…`：单独的红色菜单项；弹窗列出将删除的任务数（超过 3 条可展开）、每个保存路径、总大小；按钮文字写 `删除 3 个任务和文件`，不是“确定”。明确写“无法恢复”。
- 批量删除同样区分；按钮永远写具体数量。
- 已完成页的“清空已完成”只清任务记录，不删文件；文案说清楚。
- 不把“删除文件”做成一键图标；必须经过菜单 + 确认。
- 如果部分任务已暂停/已停止，删除前先确认状态；aria2 不支持操作的任务给明确错误，不假装成功。

### 6.9 设置页

| 分组 | 内容 | 交互 |
| --- | --- | --- |
| 下载 | 默认下载目录（**只能从 fnOS 已授权目录里选**）；并发下载数（1–5，默认 2；旧库 >5 读取时 clamp 到 5）；全局限速（不限 / KB/s）；连接设置（每任务连接数、每服务器连接数，可先放“高级”） | 表单；保存时底部出现 `有未保存更改`，[放弃]/[应用]；应用成功 toast，失败保留输入并在字段下显示原因 |
| 网络 | 监听端口；允许的 CORS 来源列表 | 端口改动提示“保存后需要重启应用”；来源可增删；提示 PikPakWeb 地址 |
| 外观 | 主题：跟随系统/浅色/深色；密度：舒适/紧凑 | 立即生效，无需保存 |
| 关于 | 版本、构建 SHA、Aria2 Next 版本、GPL 声明与源码链接、日志导出 | 只读 |

- 每个字段下有一行“影响什么”的说明，不要只给一个裸输入框。例如“并发数：同时下载的任务数；waiting 中的任务不占连接”。
- 修改并发/限速调用 `changeGlobalOption`；显示“当前生效值”和“新值”。
- **下载目录列表来自 fnOS 授权（环境变量 `TRIM_DATA_ACCESSIBLE_PATHS`），本应用不提供任意路径文本框。** 授权目录为空时，主区域和设置页都显示“去 fnOS 应用设置 → 授权目录”的指引；用户添加后点「刷新授权目录」。
- 不在设置里放 RPC token（单独页），避免用户误以为它们是同一回事。

### 6.10 RPC 凭据页

- 顶部：当前 RPC 地址（`http://<NAS>:16800/jsonrpc`）+ 复制按钮；一行说明“这是给 PikPakWeb / AriaNg 等机器客户端用的；不要把 token 发到公开的地方”。
- token 列表（行式，不是营销卡片）：名称 | 权限 chips | 允许目录 | 最近使用 | 操作。空状态解释 + 推荐按钮“创建 PikPakWeb 推送 token”。
- 新建 token 对话框：名称 → 模板（**PikPakWeb 推送（推荐）**= read+add；只读；完全控制；自定义）→ 4 个 scope 复选框（带说明）→ 目录勾选 → 有效期（永不过期/30/90/365 天/自定义）→ 创建。
- 创建成功后的结果面板：显示 token 明文 + 复制（只显示这一次），同时给出 PikPakWeb 设置里怎么填（地址、密钥）的提示；按钮“我已保存”。
- 操作：轮换 token（旧立即失效，弹二次确认）、禁用/启用、删除（二次确认）。
- “最近使用”：`2 分钟前 · 192.168.1.37`；超过 7 天没用的可以筛选出来。
- 可选“活动日志”：最近 100 次鉴权失败/成功方法摘要，方便排查；审计记录本身也在 SQLite。

### 6.11 反馈、错误、断线、引擎故障

- 所有操作都有即时反馈：按钮 loading、成功后 toast（3–4 秒）、失败 inline + toast；批量操作显示逐条结果。
- 校验在前端：空输入、URL 协议、过大 torrent；后端错误给可操作的文案：`磁盘空间不足`、`文件已存在`、`路径无权限`、`引擎未就绪，已加入重试`，并在下面保留 aria2 原始错误码。
- 断网：顶部一条 slim banner `与 NAS 的连接已断开，正在重连…`，保留列表最后一帧；恢复后自动刷新，不糊数据。
- 引擎重启中：顶部 banner `下载引擎正在重启（第 2 次）`，新建/操作按钮禁用 + tooltip 原因，已存在的列表保留；恢复后自动消失。
- 任何后台操作失败都要出现在 UI 可读的位置，不能只进控制台。
- 不使用模态弹窗做普通提示；仅确认破坏性操作或需要完成的流程用模态。

### 6.12 响应式与可访问性

- 断点：≥1200 桌面（侧栏 + 抽屉）；768–1199 紧凑；<768 手机（底部导航/全屏 dialog）。
- 触控目标 ≥44×44；hover-only 操作在触屏全部进“更多”菜单。
- 文字对比度 ≥4.5:1；focus-visible 明显但克制；所有 icon button 有 aria-label；进度条有 aria-valuenow；错误不用颜色单独传达。
- 进度每秒变化不要用 aria-live 播报；只播报开始/完成/失败。
- `prefers-reduced-motion` 下关闭过渡；表单错误用 `aria-describedby` 关联。
- 中文文案 v1 固定简体中文；架构预留 i18n（不硬编码字符串到组件里）。

### 6.13 性能预算

- 1000 条任务：首屏 <500ms（局域网），滚动 60fps；列表用虚拟滚动；状态更新只改变化的行（key=gid）。
- 轮询/推送节流到 1s；标签页隐藏时暂停 SSE 或降频；重新可见时拉一次全量快照。
- 搜索防抖 200ms；所有数字格式化在一个 util 里做好缓存。
- 初始 bundle：Vuetify 全量可接受但优先按需；webpack `splitChunks` 拆 vendor；gzip 后目标 < 1.2MB。

---

## 7. 后端接口与状态模型

### 7.1 认证与入口

- 首次启动：`GET /api/setup` → `{needsSetup:true}`；`POST /api/setup` 设管理员密码（只能设一次，之后需本机重置）。
- `POST /api/auth/login {password}` → 校验密码 → 返回 access JWT + refresh token（**不设 Cookie**）；登录失败限速（按 IP，指数退避）；错误文案不泄露密码细节。
- `POST /api/auth/refresh {refresh_token}` → 轮换 refresh、发新 access JWT；`POST /api/auth/logout` / `logout-all` / `POST /api/auth/password` 按 §5.7 处理；`GET /api/auth/me` 返回当前管理员信息。
- 所有 `/api/*`（除 setup/login/refresh）都要求 `Authorization: Bearer <access JWT>`；中间件验签 + 校验 `iss`/`aud`/`exp`/`av`；无 Cookie、无 CSRF token；写请求校验 Origin。
- 未登录访问页面：SPA 显示登录页；API 401。

### 7.2 UI 用 REST（摘要）

| 方法 & 路径 | 作用 |
| --- | --- |
| `GET /api/snapshot` | 初始/兜底全量：engine 状态、统计、任务归一化列表 |
| `GET /api/tasks/:gid` | 任务详情（含 files/uris） |
| `POST /api/tasks/uri` | {urls:[...], dir?, options?} 逐条 addUri，返回每条结果 |
| `POST /api/tasks/torrent` | multipart .torrent 上传 → addTorrent |
| `POST /api/tasks/:gid/pause` / `unpause` / `retry` | 单任务操作 |
| `DELETE /api/tasks/:gid?deleteFiles=false` | 移除任务；true 时按确认删文件 |
| `POST /api/tasks/bulk` | {action, gids, deleteFiles?} 批量 pause/unpause/remove/delete |
| `POST /api/tasks/pause-all` / `unpause-all` | 全部暂停/继续 |
| `GET /api/settings` / `PATCH /api/settings` | 读/改设置（改动应用 → aria2 changeGlobalOption） |
| `GET /api/tokens`、`POST /api/tokens`、`PATCH /api/tokens/:id`、`DELETE /api/tokens/:id`、`POST /api/tokens/:id/rotate` | token 管理；POST 返回明文一次 |
| `GET /api/events` | SSE 状态流 |
| `GET /api/system` | 版本、引擎版本、构建、运行时间 |

统一错误形状：`{ error: { code, message, fields? } }`；HTTP 400/401/403/404/409/422/500 对应。

### 7.3 任务归一化模型

~~~json
{
  "gid": "0f1e…", "name": "电影.2026.4K.mkv", "kind": "http",
  "status": "active", "totalBytes": 8123456789, "completedBytes": 4200000000,
  "downloadSpeed": 12340000, "uploadSpeed": 0, "etaSeconds": 133,
  "connections": 8, "dir": "/vol1/1000/Downloads/电影", "errorCode": null, "error": null,
  "filesCount": 1, "files": [], "queuePosition": null
}
~~~

- 状态：`active` / `waiting` / `paused` / `complete` / `error` / `removing`。aria2 的 `removed` 也归到已停止视图里（v1 UI 可不显示）。
- 错误文案：错误码 1–32 的中文映射表放前端/共享模块；例如 13 文件已存在、16 文件 I/O 错误、20 连接失败；结尾带 `（错误码 16）` 以保留条理性。
- `queuePosition` 来自 `tellWaiting` 的 offset + index；UI 用“等待中 · 第 N 位”。
- `added_at` 来自 task_meta（我们记录），找不到显示 `—`；没有任务表也行，不阻塞。

### 7.4 状态同步（SSE）

- 后端有 `StateHub`：订阅者存在时，以 ≤1s 的节拍批量读 Aria2（`getGlobalStat` + `tellActive` + `tellWaiting` + 必要的 `tellStopped`），归一化后比较变化；
- 首次连接发 `event: snapshot`（全量）；随后发 `event: delta`：`{upsert:[Task], remove:[gid], stats, engine}`；每 15s 至少一次 heartbeat。
- 前端 `EventSource` 断线自动重连；重连成功先 fetch `/api/snapshot` 对比；SSE 不可用时 2s 轮询兜底。
- 页面隐藏（document.hidden）时停止更新或降频，回来立即拉一次 snapshot。
- 后端不要每次轮询都写 SQLite；last_used_at 以 30s 节流更新。

### 7.5 数据库骨架（v1）

~~~sql
settings(key TEXT PRIMARY KEY, value TEXT NOT NULL)
admins(id INTEGER PRIMARY KEY, password_hash TEXT NOT NULL, auth_version INTEGER NOT NULL DEFAULT 1, created_at TEXT NOT NULL)
auth_sessions(sid TEXT PRIMARY KEY, created_at TEXT NOT NULL, expires_at TEXT NOT NULL, revoked_at TEXT, last_used_at TEXT, ip TEXT)
refresh_tokens(id TEXT PRIMARY KEY, sid TEXT NOT NULL, token_hash BLOB NOT NULL UNIQUE, created_at TEXT NOT NULL,
               expires_at TEXT NOT NULL, used_at TEXT, replaced_by TEXT)
api_tokens(id TEXT PRIMARY KEY, name TEXT NOT NULL, token_prefix TEXT NOT NULL, token_hash BLOB NOT NULL,
           scopes TEXT NOT NULL, allowed_dirs TEXT NOT NULL, expires_at TEXT, last_used_at TEXT,
           last_used_ip TEXT, created_at TEXT NOT NULL, revoked_at TEXT)
audit_log(id INTEGER PRIMARY KEY, at TEXT NOT NULL, kind TEXT NOT NULL, token_id TEXT, ip TEXT, method TEXT, outcome TEXT)
task_meta(gid TEXT PRIMARY KEY, added_at TEXT NOT NULL, source TEXT, options_json TEXT)
~~~

- `settings` 里存 JSON：默认目录、root 列表、并发、限速、端口、主题、allowed_origins 等。
- 迁移：GORM AutoMigrate 风格的声明式模型迁移（`server/src/models.rs` 声明 schema，启动时 `schema::auto_migrate` 按现状自动对齐；2026-12-30 决定，取代 SQLx migrations / 手写 SQL；见 [auto-migration.md](auto-migration.md)）。升级前自动备份 DB 文件已实现：`VACUUM INTO` 一致性快照、同目录保留最新 5 份、备份失败则中止启动且不迁移（见 auto-migration.md §9）。
- 哈希：refresh token、RPC token 都是高熵随机串，用 SHA-256 足够（存哈希、比较常量时间）；只有管理员密码用 Argon2id。
- access JWT 的 HS256 签名密钥 = 32 字节 CSPRNG，首次安装生成，存应用私有数据（不入库日志）；`auth_sessions` 是一次登录会话，`refresh_tokens` 只存 refresh 哈希。
- task_meta 只做“我们知道的额外信息”（添加时间/来源）；任务是否存在与状态以 aria2 为准。

---

## 8. FPK 打包与 fnOS 集成

- 目录参考（最终照官方格式和 fnOS 文档）：`packaging/fnos/{manifest.template, config, cmd, wizard, i18n, ui, app}`。
- app 内：`modl-server`（Rust 二进制）、`web/`（webpack 产物）、`aria2/aria2-next`（x86_64 / aarch64 各一包）、LICENSE/关于信息。
- manifest（按官方字段名）：`appname=modl`、`display_name=MoDL`、`service_port=16800`、`checkport=true`、`desktop_uidir=ui`、`desktop_applaunchname=modl.main`、`micro_app=true`、`ctl_stop=true`、`disable_authorization_path=false`。端口声明只有 16800（不再有第二个端口）。
- 入口：`app/ui/config` 的 `modl.main`（§3.3）：`type=iframe`、`protocol=http`、`port=16800`、`url=/`、`allUsers=false`。这就是「飞牛 Web 面板出现 MoDL 图标 → 点击在 fnOS 窗口里加载我们面板」；同时浏览器直接开 `http://<NAS>:16800/` 也是完整 WebUI。
- 授权目录：**只认官方授权目录**。`TRIM_DATA_ACCESSIBLE_PATHS` 是唯一允许的下载根；`manifest.disable_authorization_path=false` 让用户在 fnOS 的应用设置里添加授权目录（安装向导不收集下载路径，也不接受任意路径）。UI 显示已授权目录并提供“刷新授权目录”；为空时引导用户去应用设置。
- 生命周期：`install_init` 不创建目录（官方生命周期里它在应用文件安装前执行，数据目录由 fnOS 安装后创建；真机实测预创建会失败）→ `start` 起 server（`ensure_var_dir` 兜底建数据目录）→ server 起 sidecar → ready；`stop` 优雅关闭。`cmd/main status` 按 PID/运行态文件 + `service_port` 返回 0(运行)/3(未运行)；**不设任何未鉴权探活接口**。
- 升级：保留 DB/settings/tokens/session/下载；DB migration 在启动时跑；不改 Aria2 session；不接管 Motrix FNOS 的数据。
- 卸载：向导问“保留数据 / 删除数据”；默认保留下载文件与数据，删除需明确。
- 无开发者账号前：先产出**未签名 FPK** 在 fnOS 的“允许第三方应用”模式里真机验证；账号下来后用 fnpack 官方签名，再走发布。
- 构建：GitHub Actions 矩阵 x86_64 + aarch64（Rust 交叉/原生 ARM runner、webpack build、打包 = fpk、校验 sha256），产物挂在 release；本地可 `cargo run` + `webpack serve` 迭代前端，不需要整个 FPK 才能看效果。
- 可选（S2+）：接入应用内授权选择——`config/resource` 声明 `api-scope: ["trim.file.sharedAccess"]`，后端用 `TRIM_API_TOKEN` 调 `trim.file.getSharedAccessibleFolders` 刷新；前端在微应用环境用 `@trimjs/web-app` 的 `pickSharedFile`。官方要求 JS SDK 必须 `micro_app=true`。v1 先用手动授权目录，不阻塞。
- 依赖：Aria2 Next 3.1.5 的 GLIBC 符号最高 2.35（静态检查已确认；fnOS 真机仍待实测）。Round 12 已按用户要求把内置引擎从 2.8.x 升级到 3.1.5：3.x 对 HTTP 429/503 自动降速/退避；`state-dir` 仍须位于 `MODL_DATA_DIR`（目录 0700），用于恢复/流恢复状态；Motrix 对齐的 503 重试配置（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）保留。

---

## 9. 里程碑（按这个顺序做）

| 阶段 | 交付 | 验收 |
| --- | --- | --- |
| **S0 脚手架** | 仓库（web/server/packaging/docs）；webpack+Vuetify 空壳；Rust 基础 API（`/api/system`）；开发代理；CI | `npm run build`、`cargo test` 通过；浏览器能看到壳 |
| **S0.5 前端原型** | 用 mock 数据做完整交互：列表、新建任务、详情、设置、token 页、空/错状态 | 先用静态原型定交互（因为前端是重点） |
| **S1 能替代 Motrix** | 登录/setup；起停 aria2 sidecar；snapshot/SSE；add URL；pause/unpause/remove；token read+add；PikPakWeb 队列连上 | 真机：用 PikPakWeb 批量发送 3 条 → 列表出现、进度走动、并发符合上限；替代 Motrix |
| **S2 交互完整** | .torrent 上传；批量选择/批量操作；删除文件确认；详情抽屉；settings（并发/限速/目录）；token 管理页；错误文案；快捷键；手机 | 手工验收清单（见附录）+ 600 任务流畅 |
| **S3 FPK** | manifest/lifecycle/向导/图标；未签名包真机安装；GH Actions 双架构；账号后签名 | fnOS 上安装 → 设置 → 启动 → 升级 → 卸载保留数据 |
| **S4 后续** | BT 文件选择、排序、代理配置、i18n、审计页、自更新 | 另开版本 |

建议：**S0.5 先把前端交互“看得到摸得到”打磨一轮**，你点过再接到后端。因为你说前端是重中之重，我不想先埋头写半个月 RPC 再给你一个难用的界面。

---
## 10. 风险、边界与待确认

### 风险

- fnOS FPK 的官方文档/签名流程还在你申请账号的阶段；先按公开 FPK 结构和未签名包验证。
- fnOS 的目录授权是硬约束：只认 `TRIM_DATA_ACCESSIBLE_PATHS` 里的授权目录；没授权就不能写。我们不做任意路径兜底；授权目录为空时只能引导用户去 fnOS 应用设置添加。
- 独立端口不接 NAS 登录态，拿不到当前用户的 uid：v1 只给管理员本人用（入口 `allUsers=false`）；多用户授权/ACL 检查必须等统一网关方案（§11）。
- 不用 Cookie 后 token 是 JS 可读的：XSS 是主要威胁。用严格 CSP、无第三方脚本、access 只放内存（15 分钟）+ 可撤销 refresh 缓解；如果以后放到公网，必须套 HTTPS。
- Aria2 Next 的崩溃/恢复边界、`tellStopped` 跨重启行为要用真实数据验证；不行就在 UI 上说明“重启后已清空记录”。
- 单端口同源下，RPC 是接口子集；必须持续跑 PikPakWeb 回归，避免 “aria2 兼容” 只在文档上成立。
- 全量 scope 之外，多 token 并发改设置可能互相影响；`manage` 权限只给信任的客户端。
- 引擎是 GPL-2.0；若我们分发 FPK，要附 license 和源码获取方式。
- 仓库无 LICENSE（2026-12-30 更新：已补根 `LICENSE` GPL-2.0-only 与 `THIRD_PARTY_NOTICES.md`；发布包附 `app/LICENSE` 与 `app/aria2/COPYING`）：不复制 motrix-fnos 任何业务源码；只参考平台事实和公开的 aria2 协议。

### 待你确认（确认后我按这个开工）
1. 工作名 **MoDL** 可以吗？默认端口 **16800** 可以吗？
2. scope 四档（read / add / control / manage）+ 目录白名单，够用吗？PikPakWeb 默认用 read+add，你是否要给它更大的权限？
3. 你的 fnOS 是 x86_64 吧？第一版先 x86_64，还是同时做 aarch64？
4. v1 的下载类型确认：URL / magnet / .torrent 都做吗？（BT 文件选择可后置）
5. 目录授权按官方来：安装后由你在飞牛「应用设置 → 授权目录」添加；MoDL 设置里只能从已授权目录里选，不再有自由填路径。可以吗？

---
## 11. fnOS 官方文档核实记录（2026-12-30）

官方来源：`https://developer.fnnas.com/llms-full.txt`（2026-12-30 抓取）及下列页面正文。

1. **目录授权是硬前提**（[授权与文件概览](https://developer.fnnas.com/api/authorization/overview/index.md)、[应用权限](https://developer.fnnas.com/docs/core-concepts/privilege/index.md)、[应用共享授权路径](https://developer.fnnas.com/api/authorization/shared-access/index.md)）
   - 应用服务通常以独立应用用户运行，访问用户存储空间前必须取得授权；系统把对应路径的 ACL 授予应用用户。
   - 没有接入授权 API 时，管理员需要进入应用设置手动添加授权目录；接入后可在应用内用 `pickSharedFile` 选择。
   - 官方术语是「用户授权的可访问路径 / 授权目录」，环境变量 `TRIM_DATA_ACCESSIBLE_PATHS`（冒号分隔；[环境变量](https://developer.fnnas.com/docs/core-concepts/environment-variables/index.md)）。
   - `manifest` 的 `disable_authorization_path=false` 才显示授权目录设置（[Manifest](https://developer.fnnas.com/docs/core-concepts/manifest/index.md)）。
   - 授权路径只给应用用户 ACL，不代表当前 NAS 用户有权限；要按用户 `trim.file.checkUserACL` 检查 readable / writable / deletable（[文件权限检查](https://developer.fnnas.com/api/authorization/file-acl/index.md)）。
2. **两种入口**（[应用入口](https://developer.fnnas.com/docs/core-concepts/app-entry/index.md)、[统一网关](https://developer.fnnas.com/docs/core-concepts/gateway-registration/index.md)）
   - 官方入口文件 `app/ui/config`；`type: "iframe"` = 在飞牛 fnOS 桌面窗口内打开；`type: "url"` = 浏览器标签/外部视图。
   - 端口服务写法：`protocol`、`port`、`url`；§3.3 的 JSON 就是官方示例的变体。
   - `manifest`：`desktop_uidir=ui`、`desktop_applaunchname=modl.main`；飞牛 App 可用 `feature.app` WebUI 容器（App 1.36.0+）。
   - 统一网关 `/app/{appname}` 是另一条路（Unix Socket + X-Trim-*），会带入 NAS 登录态；v1 我们走端口服务，不接统一网关，所有访问用我们自己的管理员密码。
3. **健康检查**
   - 官方生命周期用 `cmd/main status` 返回 0(运行)/3(未运行)；端口由 `service_port`/`checkport` 检查（[应用框架](https://developer.fnnas.com/docs/core-concepts/framework/index.md)、[Manifest](https://developer.fnnas.com/docs/core-concepts/manifest/index.md)）。
   - **本项目不设任何未鉴权探活接口**；运行状态只通过登录后的 `GET /api/system` 给出。
4. **其他按官方文档更新的字段**
   - `desktop_applaunchname`（不是 `desktop_appname`）；`micro_app=true`（接 JS SDK 时必需）；`disable_authorization_path=false`；`platform` 用 `x86`/`arm`。

5. **管理端鉴权（官方没有 JWT 规范）**：官方 FAQ “为什么建议应用增加鉴权？”要求应用验证身份、独立端口自带鉴权，并推荐统一网关复用 NAS 登录态（[常见问题](https://developer.fnnas.com/docs/faq/index.md)、[统一网关](https://developer.fnnas.com/docs/core-concepts/gateway-registration/index.md)）。官方没有规定 JWT 的算法/claims；`TRIM_API_TOKEN` 只准后端调用开放 API（[调用方式](https://developer.fnnas.com/api/calling/index.md)），不是用户登录令牌。
6. **社区参考（非官方）**：[TechFunWay/fungo 的统一登录流程](https://github.com/TechFunWay/fungo/blob/main/docs/unified-login-flow.md) 与 [core/auth/jwt.go](https://github.com/TechFunWay/fungo/blob/main/core/auth/jwt.go) 使用 HS256 JWT + `authVersion` + 前端 localStorage（默认 7 天），说明 Bearer JWT、无 Cookie 在 fnOS 生态有实践；它给网关域另种 HttpOnly cookie、且在网关入口才握手。我们不复用其 cookie 部分，改用 15 分钟 access + 轮换 refresh（§5.7）。

---

## 附录 A：PikPakWeb 兼容验收（必须逐项过）
- 用 `PikPakWeb → 设置 → 下载器 → aria2`：地址 `http://<NAS>:16800/jsonrpc`，密钥填 read+add token → 测试连接通过。
- `aria2.getVersion` 匿名可用；`aria2.getGlobalOption` 返回 PikPakWeb 需要的 option 键；`aria2.tellActive` / `tellWaiting` / `tellStatus` 正常。
- 只有 fnOS 已授权目录（或其子目录）才是合法 `dir`；未授权目录被 -32004 拒绝，不触达 aria2。
- `aria2.addUri` 带 `dir` 选项时，能落到已授权目录下的指定子目录；`getGlobalOption.dir` 只返回已授权目录中的默认目录（没有授权时为空）。
- 批量发送 600 条：页面显示的并发不超 `max-concurrent-downloads`；轮询不报 -32601；可以暂停/停止队列；刷新页面后状态不丢。
- 用 read+add token 调 `aria2.pause` / `changeGlobalOption` → `-32003`；调 `aria2.tellActive` → 成功；用错误 token → `-32001`。
- 用管理员在 UI 上改成 2 并发，再回 PikPakWeb 开新队列 → 同时 active 最多 2 个。

## 附录 B：v1 键盘/操作总表
| 场景 | 操作 |
| --- | --- |
| 新建任务 | `N` / 右上按钮 |
| 搜索 | `/` |
| 打开详情 | 点击行 / 焦点 Enter |
| 暂停/继续焦点行 | `Space` |
| 选择 | 点击 checkbox；`Shift` 范围；Ctrl 点选；`Ctrl/Cmd+A` |
| 移除 | `Delete`（确认）/ 更多菜单 |
| 关闭弹层 | `Esc` |

## 附录 C：本方案的取舍一句话版
- 不自研引擎（Aria2 Next 已经够好），自研的是**权限网关 + 生命周期 + 前端**。
- 不用 Electron（NAS 上跑 Web 服务更合理），也不照抄 Motrix 的 Rust 代码。
- 前端按你选的 Vue 3 + Vuetify 3 + webpack 5，但主题和核心交互自己做，不落“AI 味模板”。
- 一个端口、一套权限模型，token 决定能看/能加/能控/能改；真正的 Aria2 secret 永不外泄。

