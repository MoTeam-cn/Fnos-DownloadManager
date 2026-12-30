# fnOS FPK 打包（S3a 骨架，x86）

状态（2026-12-30）：**S3a FPK 源目录与未签名本地包已产出**；`fnpack 1.3.4 build --nosign` 通过，`bash -n` 通过。**还没有 Linux `modl-server` 二进制，也没有真机安装验证**，所以当前 `modl.fpk` 能通过 fnpack/解包检查，但不能真正启动服务（见「缺口」）。

字段与生命周期依据：`docs/design-v0.3.md` §3.3 / §8 / §11，以及官方 developer.fnnas.com 文档（Manifest、应用框架、环境变量、应用入口、应用权限、应用资源、用户向导、图标、fnpack）。模板 `E:\Workbench\.local\fnpack-scaffold\modlprobe` 只作结构参考，未复制其代码或文案。

## 目录

```text
packaging/fnos/
├── manifest                  # 应用元数据（固定端口 16800，x86）
├── ICON.PNG / ICON_256.PNG   # 64x64 / 256x256 包图标（MoDL 下载箭头，teal 圆角）
├── app/
│   ├── aria2/aria2-next      # Aria2 Next v2.8.6 官方 linux-x86_64 二进制（已校验）
│   ├── aria2/README.md       # 版本 / 来源 / sha256 / 许可证说明
│   ├── server/README.md      # 后端二进制占位说明（缺 Linux modl-server）
│   ├── ui/config             # modl.main iframe 入口
│   ├── ui/images/icon_{64,256}.png
│   └── web/                  # 从仓库 web/dist 复制的 S0.5 前端构建（21 个文件，939049 字节）
├── cmd/                      # main + install/upgrade/uninstall/config 生命周期脚本
├── config/privilege          # run-as: package
├── config/resource           # {}（不声明 data-share / api-scope）
├── wizard/install            # 仅 tips 的安装说明（无字段、无向导变量）
├── .gitattributes            # 包内文本保持 LF，二进制按 binary 处理
├── README.md
└── modl.fpk                  # 本次未签名构建产物（*.fpk 被 .gitignore 忽略，不提交）
```

## manifest / 入口 / 权限 / 资源

- `manifest`：`appname=modl`、`display_name=MoDL`、`version=0.1.0`、`platform=x86`、`source=thirdparty`、`service_port=16800`、`checkport=true`、`desktop_uidir=ui`、`desktop_applaunchname=modl.main`、`micro_app=true`、`ctl_stop=true`、`disable_authorization_path=false`。
- 固定端口 **16800**：没有安装端口向导，也不使用 `${wizard_port}`；`app/ui/config` 的 `port` 也是字面量 `16800`。未声明确认过的 `os_min_version`（没有真机实测，不虚报兼容范围）。
- `app/ui/config`：`modl.main` = `type: iframe`、`protocol: http`、`port: 16800`、`url: /`、`allUsers: false`、`control.accessPerm: readonly`；`icon: images/icon_{0}.png` → `app/ui/images/icon_64.png` / `icon_256.png`。`feature.app` 只设了 `backgroundColor: auto`（跟随 App 主题），其余容器字段用默认值。
- `config/privilege`：仅 `{"defaults":{"run-as":"package"}}`，不加 root、不加 `join-groups`。
- `config/resource`：`{}`。v1 不声明 `data-share`，不声明 `api-scope`；下载目录只认 fnOS 授权目录（`TRIM_DATA_ACCESSIBLE_PATHS`），由 `disable_authorization_path=false` 在应用设置里显示授权目录入口。
- `wizard/install`：两个 `type: tips` 的提示（去应用设置添加授权目录；固定端口 16800 / 首次设置管理员密码）。不含任何字段，不产生向导变量。
- 图标：自绘 MoDL 下载箭头（teal 圆角方块 + 白色箭头/托盘），sRGB ICC，144x 超采样后缩小；根目录与 `app/ui/images/` 两套一致；全部小于 1024 KB。

## 生命周期（`cmd/main`）

- `start`：先在 `TRIM_PKGVAR` 建 PID/日志目录；检查 `server/modl-server` 可执行、`web/index.html` 存在、`aria2/aria2-next` 可执行、数据目录可写。然后 `cd $TRIM_APPDEST` 并以干净环境启动：

  ```text
  MODL_LISTEN=0.0.0.0:${TRIM_SERVICE_PORT:-16800}
  MODL_DATA_DIR=$TRIM_PKGVAR
  MODL_WEB_DIR=$TRIM_APPDEST/web
  MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next
  RUST_LOG=${RUST_LOG:-modl_server=info}
  ```

  PID 写 `${TRIM_PKGVAR}/modl.pid`，stdout/stderr 追写 `${TRIM_PKGVAR}/modl.log`。启动后最多等 30 秒：PID 必须存活，且（Linux 有 procfs 时）`/proc/net/tcp` 里 `16800` 必须进入 `0A` LISTEN 状态；超时会 TERM→KILL 本次拉起的进程并返回 1。**全程不调用 curl/wget，也没有任何 HTTP 健康检查**（`grep -nE 'curl|wget|health' cmd/*` 无命中）。
- `stop`：读 PID 文件，`kill -TERM`，最多等 20 秒；仍存活则 `kill -KILL`；清理 PID 文件。没有运行时返回 0。数据（DB / token / 下载文件 / aria2 session）都由 server 自己按优雅关闭处理，不由脚本删除。
- `status`：**只看 PID**。PID 文件缺失/内容非数字/进程不存在 → 清理过期 PID 并 `exit 3`；`kill -0` 成功（且 `/proc/$pid/stat` 非僵尸）→ `exit 0`。没有任何 HTTP 请求。
- `install_init`：只 `mkdir -p $TRIM_PKGVAR`，可重复执行。`install_callback`：不写用户数据，只对 `aria2-next` / `modl-server` 做一次 `chmod 0755` 兜底（见「Windows 构建」）。`upgrade_*`、`config_*`、`uninstall_*`：无操作 `exit 0`；升级迁移由 server 启动时执行；卸载**不删除**任何用户数据。
- `cmd/main` 对缺少环境变量有本地干跑兜底（`$SCRIPT_DIR/../target`、`../var`）；fnOS 运行时以 `TRIM_APPDEST` / `TRIM_PKGVAR` / `TRIM_SERVICE_PORT` 为准。
- `cmd/main` 会把可读错误同时写入 `${TRIM_TEMP_LOGFILE}`（若设置）与 `${TRIM_PKGVAR}/modl.log`，然后非零退出。

## 已做验证（Windows，Git Bash / fnpack 1.3.4）

1. `bash -n cmd/*` 全部通过（9 个脚本）。`app/ui/config`、`config/privilege`、`config/resource`、`wizard/install` 均通过 JSON 解析；manifest 关键字段解析核对通过。
2. `cmd/main` 用假 server 干跑（`TRIM_APPDEST` / `TRIM_PKGVAR` / `TRIM_SERVICE_PORT` 指到 `.local` 临时目录）：`status` 3 → `start` 0（2s，Windows 无 procfs 走存活兜底）→ `status` 0 → 重复 `start` 仍 0 → `stop` 0（假 server 收到 TERM，约 1s 退出）→ `status` 3；PID 消失、PID 文件被清。子进程实际拿到的 `MODL_LISTEN=0.0.0.0:16899`、`MODL_DATA_DIR`、`MODL_WEB_DIR`、`MODL_ARIA2_BIN`、`RUST_LOG` 已回显核对。
3. 边界：过期 PID → `status` 3 且清理 PID 文件；缺 server → `start` 1，`TRIM_TEMP_LOGFILE` 写「缺少可执行的后端程序…」；server 立即退出 → `start` 1 并写用户错误；忽略 TERM 的假 server → 等 20s 后 KILL，`stop` 0（22s），`status` 3；未知子命令/无参数 → 1。
4. `fnpack build --nosign`：通过。本 session 里**直接** `cd packaging/fnos && fnpack build --nosign` 在压包阶段因环境报 `open ...\.modl.fpk-*: Access is denied`（`Verifying files...` / `Packing in progress...` 已通过，不是 manifest 校验失败）；改用可写 cwd + `-d` 指向本目录即成功：

   ```text
   cd E:\Workbench\.local\fnpack-out4
   TEMP=E:\Workbench\.local\fnpack-tmp TMP=E:\Workbench\.local\fnpack-tmp \
     E:\Workbench\.local\fnpack\fnpack.exe build --nosign -d E:\Code\MoTeam-cn\MoDL\packaging\fnos
   # Verifying files... / Packing in progress... / Packing successfully. The output file modl.fpk can be found in the working directory.
   ```

   产物已复制回本目录的 `modl.fpk`（gitignored）。
5. 产物 `modl.fpk`：**8661891 字节**，SHA-256 `b6480fff27a54dacc18e1aa97a00e9522067d34d6010a96f875bf9a358bfa57d`。解包核对：外层含 `app.tgz`、`cmd/*`（9）、`config/*`、`ICON*.PNG`、`manifest`、`wizard/install`；`app.tgz` 37 项含 `aria2/aria2-next`、`web/`（21 文件）、`ui/`、`server/README.md`，并与源文件逐文件 SHA-256 比对一致（29 个文件，0 差异）。fnpack 落入包内的 manifest 会补齐并追加 `checksum` 字段，属正常。
6. `aria2-next`：官方 v2.8.6 `aria2-next-2.8.6-linux-x86_64`，**19252656 字节**，SHA-256 `51a053d0b4d63a33425ed757a4acbc2a5d479bbd811b82d9a68c7d7f7fe9020c`；与官方 `aria2-next-2.8.6-checksums.sha256` 的对应行及 GitHub release asset digest 一致；ELF x86-64（`7f 45 4c 46 02 01 01 03 … 3e 00`）。
7. 图标：`ICON.PNG`/`icon_64.png` = 3756 字节，SHA-256 `c02ca3c59d81d9ec07d0e593801e2ffbb0df024d4d311c9598425b83c5ab9565`；`ICON_256.PNG`/`icon_256.png` = 11822 字节，SHA-256 `6c6a2b3bab112cc50c1fa0b34511e423936d4ac720ff09b7c712b809f165a9b7`。`app/web/index.html` = SHA-256 `f5e2233ae9c25b06c6711dac03f5bef81cbc5b887b1efe744f2a7f798f3c27aa`。

## 缺口 / 待办（不阻塞 S3a 骨架，但阻塞可用/可发布）

- **缺 Linux `modl-server` 二进制**：`app/server/` 只有 `README.md` 占位。需 S1 后端收尾后在 Linux 上 `cargo build --release --locked`，把 `server/target/release/modl-server` 放到 `app/server/modl-server`（保持可执行），再重新打包。缺失时 `cmd/main start` 会明确报错退出 1。
- **没有真机 fnOS 安装/启动验证**：也没有验证 16800 端口 LISTEN 就绪分支（本机 Windows 无 `/proc/net/tcp`，只验证了存活兜底分支）、真实 server + aria2 sidecar 的启动/停止、卸载数据保留、升级流程。
- **Windows 构建丢可执行位**：fnpack 在 Windows 打出的 tar 里所有文件为 `0666`（`cmd/*`、`aria2-next` 都不是 755）。代码里有 `cmd/main` 启动前与 `install_callback` 的 `chmod 0755` 兜底；受 git 跟踪的可执行位需由 git index 的 `100755` 保证（本次已用 `git add --chmod=+x` 把 `cmd/*` 与 `app/aria2/aria2-next` 写入 index）。**正式包应在 Linux/CI 构建**（git 保存 100755 后，fnpack Linux 会按实际 mode 打包）；若只在 Windows 构建，需确认解包后 `cmd/main` 与 `aria2-next` 的权限（见上）。
- **未签名**：`--nosign` 产物只供本地调试，不能上架；签名需要开发者证书。
- **仅 x86**：没有 arm/aarch64 包（Aria2 Next 有 linux-aarch64；server 需 ARM 构建）；`platform=x86`。
- **许可证/关于信息不完整**：仓库根目前没有 LICENSE 文件；Aria2 Next 是 GPL-2.0，发布前需在包内附许可证文本与源码获取方式（目前只有 `app/aria2/README.md` 的来源说明）。
- **没有 i18n**（未找到 fnOS 官方 i18n 文件规范；`display_name=MoDL` 语言中性，desc/wizard 为中文）。
- **没有卸载向导**：不会询问「保留/删除数据」；当前所有卸载脚本都不删除数据。fnOS 卸载自身如何处理应用数据目录未真机核实。
- 未设置 `os_min_version` / `os_max_version`；需要真机确认后按实测值补。

## 后续刷新资源 / 重新打包

```bash
# 刷新前端快照（web 重新 build 之后）
mkdir -p packaging/fnos/app/web && cp -r web/dist/. packaging/fnos/app/web/

# 放入 Linux 后端二进制（从 Linux 构建机拷贝）
cp server/target/release/modl-server packaging/fnos/app/server/modl-server

# 在源码目录打包（若当前环境可写）；本 session 的等价用法见「已做验证」第 4 条
cd packaging/fnos && fnpack build --nosign
```

> 每次 fnpack 构建因 tar 时间戳不同，`modl.fpk` 的 SHA-256 会变；上面记录的是本目录当前产物的 hash。
