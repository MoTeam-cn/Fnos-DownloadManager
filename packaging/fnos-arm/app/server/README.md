# app/server — Linux aarch64 后端二进制（Round 13 已嵌入）

`modl-server` 是 MoDL 后端的 Linux aarch64 release 构建，已在 Round 13 更新到本目录。

| 项 | 值 |
| --- | --- |
| 文件 | `server/modl-server`（FPK 内 `app/server/modl-server`） |
| 大小 | 8,653,128 字节 |
| SHA-256 | `dec2c9304d9caa0cff7d4aef518ba83006245befbd0392904e482d45d5523827` |
| 格式 | ELF64 little-endian，aarch64（e_machine=183，`7f 45 4c 46 02 01 01 03 … b7 00`） |
| 版本 | MoDL 0.1.0 |
| 构建目标 | `aarch64-unknown-linux-gnu` |
| 构建方式 | `cargo zigbuild --release --locked --target aarch64-unknown-linux-gnu`（cargo-zigbuild 0.25.1 + Zig 0.15.2；rustc 1.94.1；在 Windows 上交叉编译） |
| 嵌入构建元数据（`/api/system.build`） | `sha=3f250ef` · `date=2026-12-31T00:53:59+08:00` · `target=` `aarch64-unknown-linux-gnu` |
| 编译产物原路径 | `E:\Workbench\.local\modl-linux-target\aarch64-unknown-linux-gnu\release\modl-server` |
| 来源 | Lead 于 2026-12-30 提供（含静态 SPA/CSP 的服务器端构建） |

**验证边界**：目前只做了文件大小、SHA-256、ELF 头，以及 FPK 外层 / `app.tgz` 内嵌文件 hash 的静态核对。**该二进制尚未在 Linux 或 fnOS 真机上运行过**：启动、监听 16800、SQLite 迁移、Aria2 sidecar、SPA/CSP、授权目录等运行时行为均未验证。真机验证前不要宣称可用。

`cmd/main` 通过 `MODL_DATA_DIR=$TRIM_PKGVAR`、`MODL_WEB_DIR=$TRIM_APPDEST/web`、`MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next` 找到运行资源；数据只写 `TRIM_PKGVAR`，不回写 `app/`。`cmd/main start` 会检查 `server/modl-server` 可执行；缺失或不可执行时写 `TRIM_TEMP_LOGFILE` 并以 1 退出（Windows 构建的 FPK 内文件若丢失可执行位，`cmd/main` 与 `install_callback` 会尝试 `chmod 0755` 兜底）。
