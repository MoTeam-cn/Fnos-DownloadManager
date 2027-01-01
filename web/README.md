# MoDL web

Vue 3 + TypeScript + Vuetify 3 + webpack 5 + Pinia + Vue Router。同一份界面支持 **mock 原型** 与 **真实 S1 API**；生产构建由 Rust 服务在单端口 16800 托管。

## 运行

```bash
npm install
npm run dev        # http://localhost:5188
npm run typecheck  # vue-tsc --noEmit
npm run build      # webpack production → dist/
```

- 默认 **mock 模式**：自动种入演示任务并直接进入主界面；mock 数据存在 `localStorage` 的 `modl.mock.*` 键里。
- “关于 → 原型演示工具”可以切换断线/引擎重启/加载错误等场景、清空/恢复演示数据、重置为首次安装（setup）。
- 退出登录后 mock 默认密码是任意 ≥4 个字符（未设密码时）；`重置为首次安装` 后需 ≥8 位初始化密码。
- **真实 API 模式**：`npm run dev` 默认 mock；`npm run build` 的生产 bundle 被 modl-server 托管时默认走同源真实 `http` API（无需参数）。也可在地址后加 `?api=http` / `?api=mock` 强切，或设 `localStorage["modl.apiMode"]`。dev server 会把 `/api`、`/jsonrpc` 代理到 `http://127.0.0.1:16800`。

### 单端口真实模式

```bash
cd web && npm run build
cd ../server && MODL_WEB_DIR=../web/dist cargo run   # 默认 0.0.0.0:16800
# 打开 http://localhost:16800/ → 首次 setup / 登录后使用真实任务 API
```

后端 S1 已实现：`/api/snapshot`、`/api/tasks/*`、`/api/settings`、`/api/tokens*`、`/api/events`（fetch SSE）、`/jsonrpc`。SPA 由 Rust 服务托管（fallback/CSP/iframe）。

## 已覆盖的交互

- App shell：侧栏 下载 / 已完成 / 失败 / 设置 / RPC 凭据 / 关于，底部引擎状态点与总速度；手机底部导航。
- 任务列表：全部/下载中/等待中/已暂停筛选、搜索（`/` 聚焦）、排序、两行任务行、悬停操作、`?task=<gid>` 详情抽屉、键盘（N 新建、Space 暂停/继续、Delete 移除、Enter 打开、Esc 关闭）。
- 多选：checkbox、Shift 连选、Ctrl 点选、全选当前视图、批量条（暂停/继续/移除/删除任务和文件…）。
- 失败页一键导出：工具栏「导出失败文件」直接复制所有失败任务的全部文件清单（`# MODL-UNFINISHED-V1` + 每行 `{name,path,size}`），整段粘贴到 PikPakWeb「按清单找回」重新取链发送；剪贴板不可用时弹窗兜底，可手动复制或下载 .txt。
- 新建任务：多行 URL / magnet、去重与校验、.torrent 选择与拖入、保存到（授权目录）、高级选项、逐条结果、部分失败不回滚。
- 删除语义：`移除任务` 保留文件 vs `删除任务和文件…` 单独危险确认（显示数量/路径/大小，不可恢复）。
- 设置：下载/网络/外观/关于，未保存更改条，保存失败 inline 错误；授权目录空态与“去 fnOS 应用设置添加”的引导（没有自由输入路径）。
- RPC 凭据：templates（PikPakWeb 推送 = read+add）、scope、允许目录、过期、明文只显示一次、轮换/禁用/删除。
- 登录/初始化原型、空态、骨架加载、断线 banner、引擎重启/失败 banner、toast。

## 结构

```text
src/
  App.vue, main.ts, router/, plugins/
  components/   AppShell, AppSidebar, TaskRow, TaskDrawer, NewTaskDialog, DeleteTaskDialog, BulkBar, ...
  views/        TasksView, SettingsView, RpcView, AboutView, LoginView, SetupView
  stores/       auth.ts (access 只在内存、refresh 存 storage), tasks.ts, settings.ts, tokens.ts, ui.ts
  services/     contract.ts 定义 ModlApi；mock/ 与 http/ 两个实现；index.ts 按模式切换
  styles/, types/, utils/, composables/
```

## 已知边界

- `npm run dev` 默认 mock；生产构建默认真实 API。真实 API 的 **64 项 e2e 全过**（含 12 项单端口静态 SPA/CSP/fallback 检查；验证脚本为 lead 的临时脚本，未入仓库）；没有 headless 浏览器，未做逐页 UI 自动化。
- 没有用 Cookie；JWT access 只放内存，refresh 按“保持登录”放 localStorage/sessionStorage，`credentials: omit`。
- 没有未鉴权健康检查接口；断线靠 `fetch` 流式 SSE 的失败/重连反馈，不走 EventSource（不能加 Authorization）。
- 验证为 `npm run typecheck`、`npm run build`、dev server 冒烟；SPA 的实际托管由 `server/tests/static_spa.rs` 和真实二进制 smoke 覆盖。
