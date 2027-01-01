# fnOS FPK 打包（x86 未签名包；S3b 起，Round 14 已刷新）

状态（2026-12-31）：**S3b → Round 14 刷新**。`packaging/fnos` 已包含真实的 Linux x86_64 `modl-server`（不再占位）与 Aria2 Next v3.1.5 x86_64；前端快照已同步最终 `web/dist` 的生产构建（`js/app.3b4b7dc0.js`），并放入 `app/LICENSE` 与 `app/aria2/COPYING`。`fnpack 1.3.4 build --nosign` 通过，产出 `packaging/fnos/modl.fpk`（server 内嵌 `build.sha=d24b524`）。arm64（aarch64）包见 `packaging/fnos-arm/`。

**未完成 / 不可宣称**：该包**尚未在 Linux 或 fnOS 真机上运行过**（server 二进制只做了大小/SHA-256/ELF/内嵌校验，从未启动；端口监听（默认 16800 / 设置后的 listen_port）、SQLite 迁移、aria2 sidecar、SPA/CSP、授权目录、安装/升级/卸载流程均未实测）。也未签名、仅 x86。

字段与生命周期依据：`docs/design-v0.3.md` §3.3 / §8 / §11，以及官方 developer.fnnas.com 文档（Manifest、应用框架、环境变量、应用入口、应用权限、应用资源、用户向导、图标、fnpack）。模板 `E:\Workbench\.local\fnpack-scaffold\modlprobe` 只作结构参考，未复制其代码或文案。

## Round 14 变化摘要（commit d24b524）

- **`file_allocation` 设置化**：`falloc`（预占空间，默认）/ `none`（边下边占）可选；`PATCH /api/settings` 校验后经 `aria2.changeGlobalOption` 热生效并持久化，RPC `changeGlobalOption` 的 `file-allocation` 也持久化；旧设置缺字段/非法值回退 `falloc`；`build_conf` 不再硬编码。设置页新增「文件空间分配」；「分片数」更名「单任务连接数（split）」，说明 split 与 max-connection-per-server 取较小值而非相乘。
- **Round 13 纠偏**：卡顿后续对照确认来自资源本身（本地播放自动补帧掩盖、手动上传/换资源仍有卡顿），不是 aria2 写盘问题；`falloc` 仍保留为默认并可配置。
- **验证**：`cargo fmt` / `cargo test` **105** 项（55 unit）通过；真实 Windows aria2-next 3.1.5 e2e **65/65**（原 64 项 + `file_allocation` 默认 `falloc` 与 none→falloc 热切换）；server 内嵌 `build.sha=d24b524`（`date=2026-12-31T01:33:15+08:00`）；重打两包并通过 `verify_fpk.py --build-sha d24b524`。

## Round 12 变化摘要（commit 536ac5b）

- **Aria2 Next 升级到 3.1.5**：官方 v3.1.5 预编译 Linux 二进制（x86_64 19,248,656 B sha `628dc97a…64f119`；aarch64 18,295,512 B sha `726910b2…779416`），未修改，均与上游 `aria2-next-3.1.5-checksums.sha256` 对应行一致；GLIBC 符号最高 2.35（静态检查；真机未验证）。
- **3.x 行为**：HTTP 429/503 自动降速/退避而不是直接失败；Round-11 的 Motrix 对齐 503 重试配置保留（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）；About 页 / mock 同步显示 3.1.5。
- **验证**：真实 Windows aria2-next 3.1.5 e2e 64/64（1.37 仍通过；server `cargo test` 104 项不变）；server 内嵌 `build.sha=536ac5b`（`date=2026-12-31T00:06:19+08:00`），重打两包并通过 `verify_fpk.py --build-sha 536ac5b`。

## Round 11 变化摘要（commit 554d2d7）

- HTTP 503 重试对齐 Motrix：`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`（503 每 10s 重试，404 最多 10 次；避免 aria2-next 默认 `max-tries=5` 让 PikPak 直链的 503 快速失败为 error 29）。
- `max_concurrent` 默认 2、范围 1–5；旧库存储值 >5 在加载时 clamp 到 5；设置/RPC 校验同步收紧，`max-concurrent-downloads` 仍写入 aria2 并热更新。
- 任务列表改为 Motrix 风格 10 列密网格：选择、任务、大小、进度、状态、速度、剩余时间、连接数、添加/完成时间、操作；表头可排序、骨架对齐、响应式隐藏列；保留选择/详情抽屉/暂停恢复/菜单/重试。
- 验证：`cargo test` 104 passed；真实 Windows aria2 e2e 64/64；本轮 server 内嵌 `build.sha=554d2d7`，重打两包并通过 `verify_fpk.py --build-sha 554d2d7`。

## 目录

```text
packaging/fnos/
├── manifest                  # 应用元数据（service_port=16800，x86）
├── ICON.PNG / ICON_256.PNG   # 64x64 / 256x256 包图标（MoDL M 形标，深色圆角底 + teal 字形）
├── app/
│   ├── aria2/aria2-next      # Aria2 Next v3.1.5 官方 linux-x86_64 二进制（sha256 628dc97a…）
│   ├── aria2/README.md       # 版本 / 来源 / sha256 / 许可证说明
│   ├── aria2/COPYING         # Aria2 Next GPL-2.0 许可证文本
│   ├── LICENSE               # MoDL GPL-2.0-only 许可证文本（同仓库根 LICENSE）
│   ├── server/modl-server    # Round 14：真实 Linux x86_64 release 后端（9,353,240 B，sha256 ae2d840a…）
│   ├── server/README.md      # 后端完整文档（与仓库 server/README.md 同步）
│   ├── ui/config             # modl.main iframe 入口
│   ├── ui/images/icon_{64,256}.png
│   └── web/                  # 从 web/dist 刷新的生产构建（21 文件，954,206 字节；app.3b4b7dc0.js）
├── cmd/                      # main + install/upgrade/uninstall/config 生命周期脚本
├── config/privilege          # run-as: package
├── config/resource           # {}（不声明 data-share / api-scope）
├── wizard/install            # 仅 tips 的安装说明（无字段、无向导变量）
├── .gitattributes            # 包内文本保持 LF，二进制按 binary 处理
├── README.md
└── modl.fpk                  # 本次未签名构建产物（*.fpk 被 .gitignore 忽略，不提交）
```

另：`packaging/tools/normalize_fpk_modes.py` 是 Windows 构建用的 FPK 后处理工具（见「Windows 构建与 mode」）。

## manifest / 入口 / 权限 / 资源

- `manifest`：`appname=modl`、`display_name=MoDL`、`version=0.7.0`、`platform=x86`、`source=thirdparty`、`service_port=16800`、`checkport=true`、`desktop_uidir=ui`、`desktop_applaunchname=modl.main`、`micro_app=true`、`ctl_stop=true`、`disable_authorization_path=false`（`desc` 以当前文件为准）。
- **端口（Round 7 更新）**：`manifest.service_port` 与 `app/ui/config` 的 `port` 仍固定为 **16800**；没有安装端口向导，也不使用 `${wizard_port}`。server 默认绑定 16800；登录后在「设置 → 网络」保存新的 `listen_port` 并重启应用后，server 优先使用 DB 里保存的端口，绑定成功后把实际端口写到 `<TRIM_PKGVAR>/listen_port`（一行数字）。`cmd/main` 的启动就绪探测读取该 marker（缺失或非法时回退 `TRIM_SERVICE_PORT`）。
- **改端口后的限制（未真机验证）**：`app/ui/config` 的 iframe `port` 与 `manifest.service_port` 仍写死 16800，所以飞牛桌面图标入口与 fnOS 应用中心/启动前的端口检查可能仍指向/检查 16800；修改端口后请直接访问 `http://<NAS>:<新端口>/`，桌面图标可能打不开。
- 未声明 `os_min_version`（没有真机实测，不虚报兼容范围）。
- `app/ui/config`：`modl.main` = `type: iframe`、`protocol: http`、`port: 16800`、`url: /`、`allUsers: false`、`control.accessPerm: readonly`；`icon: images/icon_{0}.png` → `app/ui/images/icon_64.png` / `icon_256.png`。`feature.app` 只设了 `backgroundColor: auto`（跟随 App 主题），其余容器字段用默认值。
- `config/privilege`：仅 `{"defaults":{"run-as":"package"}}`，不加 root、不加 `join-groups`。
- `config/resource`：声明 `api-scope: ["trim.file.sharedAccess"]`，供应用内 `@trimjs/web-app` 的 `pickSharedFile()` 与后端 `trim.file.getSharedAccessibleFolders` 查询共享授权目录；不声明 `data-share`。授权目录仍由 fnOS 控制，`disable_authorization_path=false` 也保留应用设置入口。
- `wizard/install`：三个 `type: tips` 的提示（去应用设置添加授权目录；默认 16800 / 首次设置管理员密码，可在登录后「设置 → 网络」改端口并重启；改端口后桌面图标/端口检查仍指向 16800，需直接 URL 访问）。不含任何字段，不产生向导变量。
- 图标：自绘 MoDL M 形标志（深色圆角底 + teal 字形，与页面 BrandLogo 同源）；根目录 `ICON.PNG`/`ICON_256.PNG` 与 `app/ui/images/icon_64.png`/`icon_256.png` 两套逐字节一致（后者是 `ui/config` 中 `icon: images/icon_{0}.png` 真正加载的图标）；全部小于 1024 KB。

## 生命周期（`cmd/main`）

- `start`：先在 `TRIM_PKGVAR` 建 PID/日志目录；检查 `server/modl-server` 可执行、`web/index.html` 存在、`aria2/aria2-next` 可执行、数据目录可写。然后 `cd $TRIM_APPDEST` 并以干净环境启动：

  ```text
  MODL_LISTEN=0.0.0.0:${TRIM_SERVICE_PORT:-16800}
  MODL_DATA_DIR=$TRIM_PKGVAR
  MODL_WEB_DIR=$TRIM_APPDEST/web
  MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next
  RUST_LOG=${RUST_LOG:-modl_server=info}
  ```

  `MODL_LISTEN` 只作为首次启动默认；已保存的 `settings.listen_port` 由 server 优先采用。
  PID 写 `${TRIM_PKGVAR}/modl.pid`，stdout/stderr 追写 `${TRIM_PKGVAR}/modl.log`。启动前 `cmd/main` 用 `rm -f $TRIM_PKGVAR/listen_port` 清掉上次遗留的 marker；启动后最多等 30 秒：每轮重新读 `effective_port`（`<TRIM_PKGVAR>/listen_port` 内容为 1..65535 的纯数字则采用，否则回退 `$TRIM_SERVICE_PORT`），并探测该端口在 `/proc/net/tcp` 里是否处于 `0A` LISTEN 状态（marker 尚未出现时先探测 16800 / `TRIM_SERVICE_PORT` 等待）。PID 必须存活且实际探测端口进入 LISTEN；超时会 TERM→KILL 本次拉起的进程并返回 1，就绪/超时日志与错误使用实际探测端口。无 procfs 时退化为 PID 存活确认。**全程不调用 curl/wget，也没有任何 HTTP 健康检查**（`grep -nE 'curl|wget|health' cmd/*` 无命中）。
- `stop`：读 PID 文件，`kill -TERM`，最多等 20 秒；仍存活则 `kill -KILL`；清理 PID 文件与 `listen_port` marker。没有运行时返回 0。数据（DB / token / 下载文件 / aria2 session）都由 server 自己按优雅关闭处理，不由脚本删除。
- `status`：**只看 PID**。PID 文件缺失/内容非数字/进程不存在 → 清理过期 PID 并 `exit 3`；`kill -0` 成功（且 `/proc/$pid/stat` 非僵尸）→ `exit 0`。没有任何 HTTP 请求。
- `install_init`：**什么都不做，仅 `exit 0`**。官方生命周期里 `install_init` 在应用文件安装前执行，`/var/apps/<appname>` 的数据目录结构是安装后才由 fnOS 创建；真机实测在此 `mkdir -p $TRIM_PKGVAR` 会失败并中断安装（「无法创建应用数据目录」）。数据目录在 `start` 时由 `cmd/main` 的 `ensure_var_dir` 兜底创建。`install_callback`：不写用户数据，只对 `aria2-next` / `modl-server` 做一次 `chmod 0755` 兜底（见「Windows 构建与 mode」）。
- `config_callback`：fnOS 更新配置变量后，若服务正在运行则 **`main stop` → `main start`**，让新的 `TRIM_DATA_ACCESSIBLE_PATHS`（应用设置 → 可访问文件）生效。应用内选目录后还会调用 `POST /api/settings/refresh-authorized-dirs`，由 server 通过 fnOS 本地网关实时刷新白名单（无需重启）。`config_init`、`upgrade_*`、`uninstall_*`：无操作 `exit 0`；升级迁移由 server 启动时执行；卸载**不删除**任何用户数据。
- `cmd/main` 对缺少环境变量有本地干跑兜底（`$SCRIPT_DIR/../target`、`../var`）；fnOS 运行时以 `TRIM_APPDEST` / `TRIM_PKGVAR` / `TRIM_SERVICE_PORT` 为准。
- `cmd/main` 会把可读错误同时写入 `${TRIM_TEMP_LOGFILE}`（若设置）与 `${TRIM_PKGVAR}/modl.log`，然后非零退出。

## Windows 构建与 mode（S3b 处理）

`fnpack 1.3.4` 在 Windows 上写出的 tar 成员 mode 全是 `0666`（连 `cmd/*` 和二进制也不是 755）。为保证 fnOS 解包后 `cmd/main`、`aria2-next`、`modl-server` 可执行，本次在 fnpack 产出后再跑 `packaging/tools/normalize_fpk_modes.py`：

- 目录 → `0755`；`cmd/*`、`app/aria2/aria2-next`、`app/server/modl-server` → `0755`；其它文件 → `0644`；
- 按 fnpack 自己的规则重算 `manifest.checksum = md5(app.tgz)`（原 fnpack 写出的值先核对，相等才重写）；
- 只改 tar 元数据与 checksum，不改任何文件内容。

最终 fpk 的 `tar -tvzf` 显示 `cmd/*` 为 `-rwxr-xr-x`；解出 `app.tgz` 验证 `server/modl-server`、`aria2/aria2-next` 为 `0755`。**若在 Windows 上重新 fnpack，需要重新执行该归一化**；若在 Linux checkout 上构建且 git index 中 `cmd/*`/两个二进制为 100755，fnpack Linux 可直接产出正确 mode（无需归一化）。

## 已做验证（2026-12-30，Windows，Git Bash / fnpack 1.3.4）

1. `bash -n cmd/*` 全部通过（9 个脚本）。`app/ui/config`、`config/privilege`、`config/resource`、`wizard/install` 均通过 JSON 解析；manifest 关键字段解析核对通过。
2. S3a 时用假 server 干跑 `cmd/main`（`cmd/*` 自 S3a 未改）：`status` 3 → `start` 0（Windows 无 procfs 走存活兜底）→ `status` 0 → 重复 `start` 0 → `stop` 0（假 server 收到 TERM）→ `status` 3；子进程收到的 5 个 env、PID/日志均核对。另测过期 PID、缺 server、server 立即退出、忽略 TERM 20s 后 KILL、未知命令。**这些不是 Linux/fnOS 真机验证**。
3. 本轮刷新 `fnpack build --nosign` 通过（本 session 直接 `cd packaging/fnos` 仍会在压包阶段被环境拒绝 `open .modl.fpk-*: Access is denied`，故用可写 cwd + `-d`）：

   ```text
   mkdir -p E:\Workbench\.local\fnpack-out16 && cd /d E:\Workbench\.local\fnpack-out16
   set TEMP=E:\Workbench\.local\fnpack-tmp&& set TMP=E:\Workbench\.local\fnpack-tmp
   E:\Workbench\.local\fnpack\fnpack.exe build --nosign -d E:\Code\MoTeam-cn\MoDL\packaging\fnos
   # Verifying files... / Packing in progress... / Packing successfully. The output file modl.fpk can be found in the working directory.
   python E:\Code\MoTeam-cn\MoDL\packaging\tools\normalize_fpk_modes.py modl.fpk modl-fixed.fpk
   copy /Y modl-fixed.fpk E:\Code\MoTeam-cn\MoDL\packaging\fnos\modl.fpk
   ```

   fnpack 原始输出（未归一化）：13,102,097 字节，SHA-256 `2adc2b58588208140fed84ad50a29db4c5ae4aa4ac913f243d2a2596616018cd`（每次打包时间戳不同，hash 会变）。归一化后的最终产物见下一条。
4. 最终 `packaging/fnos/modl.fpk`：**12,636,598 字节**，SHA-256 `ef424d19072ceb188e0c3da39611e580feda428cb9b888b989d8d93edaf8b8da`。解包核对：外层 19 项（16 文件 + 3 目录，含 9 个 cmd 均为 755）；`app.tgz` 40 项（32 文件 + 8 目录，含 `server/modl-server` 与 `aria2/aria2-next` 均 755、`web/` 21 文件、`ui/`、`config`、`server/README.md`、`LICENSE`、`aria2/COPYING`）；`manifest.checksum == md5(app.tgz)`；`app.tgz` 内所有文件与源文件逐字节一致（sha256 比对 0 差异）。
5. **`server/modl-server`**：9,353,240 字节，SHA-256 `ae2d840a44ebf2391d1fb239f4fda6c1a53c1ef32ea42ae1593a919ba1fe9309`；ELF64 little-endian x86_64（`7f 45 4c 46 02 01 01 03 … 3e 00`）；外层 `app.tgz` 内 `server/modl-server` 的 size/sha 与源二进制及任务给定值一致。构建：cargo-zigbuild 0.25.1 + Zig 0.15.2，rustc 1.94.1，`x86_64-unknown-linux-gnu`（glibc 2.30 目标 `.2.30`），内嵌 `build.sha=d24b524` / `date=2026-12-31T01:33:15+08:00`，含静态 SPA/CSP；完整 server 文档见 `app/server/README.md`（与仓库 `server/README.md` 同步）。
6. **`aria2-next`**：官方 v3.1.5 `aria2-next-3.1.5-linux-x86_64`，19,248,656 字节，SHA-256 `628dc97a0b467e108050e8a454b88ec9e94014605bbc1145a458a9a2de64f119`；与官方 `aria2-next-3.1.5-checksums.sha256` 对应行及 GitHub release asset digest 一致；ELF x86-64。
7. **刷新后的前端（最终 web/dist）**：`app/web/` 21 文件、954,206 字节；`js/app.3b4b7dc0.js` 125,412 字节，SHA-256 `62b6963a6c56b351c2bd826aa4dac77497d6601dbb94fd2aa23e2e09235b2bd1`；`web/index.html` 870 字节，SHA-256 `9b197350e54a8af8e0c02ad84e90b7a91aca6782ddeeadbf1d5a2ea58967dd24`；本轮变更的 hash 文件为 `js/app.3b4b7dc0.js`、`js/runtime.903789e1.js`、`js/540.102ab9c6.chunk.js`、`js/759.73bddbd5.chunk.js`、`css/app.47bbeac6.css`、`css/540.17bba9c4.css`、`css/759.1f09e3d9.css`、`index.html`；旧 hash 已清除。生产 bundle 默认走 http API。
8. 图标：`ICON.PNG`/`icon_64.png` = 3335 字节，SHA-256 `222b16e22a606c022252942d0e68d1b531b7d104f41c6aaed973703f12381cb6`；`ICON_256.PNG`/`icon_256.png` = 14913 字节，SHA-256 `38dbdee8bdbbae632efe1c6f72abc7bb301f673b23ff6ffa5fc25754c84a4cdc`。
9. `python packaging/tools/verify_fpk.py packaging/fnos/modl.fpk --build-sha d24b524` → 输出 `OK packaging/fnos/modl.fpk: platform=x86 members=19/40 fpk_sha256=ef424d19072ceb188e0c3da39611e580feda428cb9b888b989d8d93edaf8b8da`。

## 许可

- `app/LICENSE`：MoDL 自身的 GPL-2.0-only 许可证文本副本（与仓库根 `LICENSE` 相同）。
- `app/aria2/COPYING`：Aria2 Next 的 GPL-2.0 许可证文本（与仓库根 `LICENSE` 相同；Aria2 Next 上游为 GPL-2.0）。
- 仓库根 `THIRD_PARTY_NOTICES.md` 记录 Aria2 Next v3.1.5 的来源、源码地址与两架构校验值。

## 缺口 / 待办

- **没有在 Linux / fnOS 上运行验证**（最重要）：`server/modl-server` 从未启动过；`cmd/main` 的 LISTEN 就绪分支、真实 server + aria2 sidecar 的启动/停止、SQLite 迁移、SPA/CSP 与端口访问（默认 16800 / 设置后的 listen_port）、授权目录、卸载数据保留、升级流程、glibc 兼容性均未实测。本 README 的所有「通过」只指 Windows 上的静态/打包/假 server 校验。
- **Windows 构建丢可执行位**：fnpack Windows 输出 tar 一律 0666，本次用 `packaging/tools/normalize_fpk_modes.py` 后处理修成 0755/0644 并重算 manifest checksum（详见上节）。git index 中 `cmd/*`、`app/aria2/aria2-next`、`app/server/modl-server` 应为 100755（本次已 `git add --chmod=+x`）。在 Windows 重新打包后需重跑归一化；Linux/CI 构建更稳。
- **未签名**：`--nosign` 产物只供本地调试，不能上架；签名需要开发者证书。
- **仅 x86**：本包只含 x86_64 二进制（`platform=x86`）；arm64/aarch64 包见 `packaging/fnos-arm/`（`platform=arm`），两个架构包不可混用。
- **许可**：已随包附 GPL 文本——`app/LICENSE` 是 MoDL 的 GPL-2.0-only 许可证副本，`app/aria2/COPYING` 是 Aria2 Next 的 GPL-2.0 文本（均与仓库根 `LICENSE` 同文）；仓库根 `THIRD_PARTY_NOTICES.md` 记录 Aria2 Next 来源与校验值。发布前仍需核对与最终分发方式相符。
- **没有 i18n**（未找到 fnOS 官方 i18n 文件规范；`display_name=MoDL` 语言中性，desc/wizard 为中文）。
- **没有卸载向导**：不会询问「保留/删除数据」；当前所有卸载脚本都不删除数据。fnOS 卸载自身如何处理应用数据目录未真机核实。
- 未设置 `os_min_version` / `os_max_version`；需要真机确认后按实测值补。
- `app/web/` 与 server 的「静态 SPA/CSP」并存：最终实际由哪一个 SPA 提供、与 `MODL_WEB_DIR` 的优先级如何，需在 Linux 跑起来后确认。

## 后续刷新资源 / 重新打包

```bash
# 刷新前端快照（web 重新 build 之后；先清旧目录，避免旧 hash 残留）
rm -rf packaging/fnos/app/web && cp -r web/dist packaging/fnos/app/web

# 放入 Linux 后端二进制（cargo zigbuild 产物）
cp <modl-linux-target>/x86_64-unknown-linux-gnu/release/modl-server packaging/fnos/app/server/modl-server

# 在可写 cwd 打包（本 session 的等价绕法）；然后 Windows 下必须归一化 mode
cd <writable-dir> && fnpack.exe build --nosign -d E:\Code\MoTeam-cn\MoDL\packaging\fnos
python packaging/tools/normalize_fpk_modes.py modl.fpk packaging/fnos/modl.fpk
```

> 每次 fnpack 构建的 tar 时间戳不同，`modl.fpk` 的 SHA-256 会变；上面记录的是当前 `packaging/fnos/modl.fpk` 的 hash。
