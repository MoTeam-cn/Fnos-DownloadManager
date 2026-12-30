# MoDL web — S0.5 mock 前端原型

Vue 3 + TypeScript + Vuetify 3 + webpack 5 + Pinia + Vue Router。前端是 MoDL 的第一优先项，本目录当前是可点的 **mock 原型**（不请求后端）。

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
- **真实 API 模式**：在地址后加 `?api=http`（或设 `localStorage["modl.apiMode"] = "http"`）。dev server 会把 `/api`、`/jsonrpc` 代理到 `http://127.0.0.1:16800`。当前后端只实现了 JWT 鉴权基础；任务/设置/RPC 端点尚未实现，切过去会显示空/错状态。

## 已覆盖的交互

- App shell：侧栏 下载 / 已完成 / 失败 / 设置 / RPC 凭据 / 关于，底部引擎状态点与总速度；手机底部导航。
- 任务列表：全部/下载中/等待中/已暂停筛选、搜索（`/` 聚焦）、排序、两行任务行、悬停操作、`?task=<gid>` 详情抽屉、键盘（N 新建、Space 暂停/继续、Delete 移除、Enter 打开、Esc 关闭）。
- 多选：checkbox、Shift 连选、Ctrl 点选、全选当前视图、批量条（暂停/继续/移除/删除任务和文件…）。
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

- 默认是 mock；真实 S1 接入尚未完成（`/api/snapshot`、`/api/tasks/*`、`/api/settings`、`/api/tokens*`、`/api/events`、`/jsonrpc` 等后端仍待实现）。
- 没有用 Cookie；JWT access 只放内存，refresh 按“保持登录”放 localStorage/sessionStorage，`credentials: omit`。
- 没有未鉴权健康检查接口；断线靠 `fetch` 流式 SSE 的失败/重连反馈，不走 EventSource（不能加 Authorization）。
- 未做浏览器自动化测试；验证为 `npm run typecheck`、`npm run build` 与 dev server 冒烟。
