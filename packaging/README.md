# MoDL fnOS FPK 打包（x86_64 + aarch64）

MoDL 的 fnOS 应用包按架构分成两个独立 FPK 源目录：`fnos/`（x86_64）与 `fnos-arm/`（aarch64）。不提供 `all` 合并包——两包的 `modl-server` 与 `aria2/aria2-next` 是不同架构的 ELF，`manifest.platform` 分别为 `x86` 与 `arm`。

## 两个包

| | x86_64 | aarch64 |
| --- | --- | --- |
| 源目录 | `packaging/fnos/` | `packaging/fnos-arm/` |
| `manifest.platform` | `x86` | `arm` |
| `app/server/modl-server` | 9,345,400 B · `89743bcb1d0068de3db42196b015468141d8a4f5d82b48f2f3fc38998693e64c` | 8,654,656 B · `4356a7e853f18ed0ccf1c68a393088a8a7f78cc52703b9d3652a793fe981fc1d` |
| ELF `e_machine` | 62 (`0x3e`, x86_64) | 183 (`0xb7`, aarch64) |
| `app/aria2/aria2-next`（3.1.5） | 19,248,656 B · `628dc97a0b467e108050e8a454b88ec9e94014605bbc1145a458a9a2de64f119` | 18,295,512 B · `726910b2a0d40579e47bbdfb3223d29d2d64c15c0f41fa6cd1eca28eaa779416` |
| 未签名 FPK 产物 | `fnos/modl.fpk`：12,605,399 B · `6011630358a46e3d00fdbf611e13714929d9bc8c6b2b6f780626caf38826c698` | `fnos-arm/modl.fpk`：12,677,395 B · `a0b2d951180f65a7404caf13bbfc604ff85461c9d9e4fee482cc6c1498b6e97e` |
| 状态 | S3b → Round 12 刷新（build sha 536ac5b） | S3c → Round 12 刷新（build sha 536ac5b） |

- 两个 `modl.fpk` 均在各自目录下并被 `.gitignore` 忽略（不入库）；每次 fnpack 构建的 tar 时间戳不同，重打后 SHA-256 会变（上表为当前磁盘产物）。
- 两包均为 `fnpack 1.3.4 build --nosign` 的**未签名**本地调试包，不能上架；**均未在 Linux/fnOS 真机上运行验证**（只做了打包/静态/内嵌校验）。
- 两包除 `manifest.platform`、`app/server/*`、`app/aria2/*` 与各自 README 外完全一致：同一份 `app/web/`（21 文件 / 950,724 B；`index.html` sha `3132211c…`，`js/app.422c9544.js` 125,071 B sha `d04cc732…`）、`cmd/`、`config/`、`app/LICENSE`、`app/aria2/COPYING`、`wizard/install`、图标。Round 12 两包都已同步最终 `web/dist`、server、aria2 3.1.5 与许可文本并重打。
- 选择：fnOS 机器为 x86_64 → `packaging/fnos/modl.fpk`；ARM64 设备 → `packaging/fnos-arm/modl.fpk`。两者不可混用。
- Round 12 的 fnpack 原始输出（未归一化，每次构建时间戳会变）：x86 `13,071,967 B` · `96a1cc53e228567cb2ec4c3f11872a2b72f0a2384ad2cfa5e777a600c6b19d42`；arm `13,272,410 B` · `2fae2a9f0c79564c820ee822a3cb800c9865d9e19d04d4680615252b458e35b4`。

## Round 12 变化摘要（commit 536ac5b）

- **Aria2 Next 升级到 3.1.5**：随包 `aria2-next` 换成官方 v3.1.5 预编译 Linux 二进制（x86_64 19,248,656 B sha `628dc97a…64f119`；aarch64 18,295,512 B sha `726910b2…779416`，均与上游 `aria2-next-3.1.5-checksums.sha256` 对应行一致）；未修改二进制；GLIBC 符号最高 2.35（静态检查，真机未验证）。
- **3.x 行为**：HTTP 429/503 会自动降速/退避而不是直接失败；Round-11 的 Motrix 对齐 503 重试配置保留（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）。About 页 / mock 的引擎版本同步为 3.1.5。
- **验证**：真实 Windows aria2-next 3.1.5 e2e 64/64 全过（1.37 仍通过；server `cargo test` 104 项不变，无 retired/unknown option 警告）；两个 server 内嵌 `build.sha=536ac5b`（`date=2026-12-31T00:06:19+08:00`），两包 `verify_fpk.py --build-sha 536ac5b` 均 OK。

## Round 11 变化摘要（commit 554d2d7）

- **HTTP 503 重试**（对齐 Motrix）：aria2 配置新增 `max-tries=0`、`retry-wait=10`、`max-file-not-found=10`——503 每 10s 重试不再被默认 `max-tries=5` 快速打为 error 29；404 等缺文件最多重试 10 次。
- **并发下载上限**：`max_concurrent` 默认 2、范围 1–5；旧库存储值 >5 在加载时 clamp 到 5；`PATCH /api/settings` 与 RPC `changeGlobalOption` 的校验同步收紧。
- **任务列表**：Motrix 风格 10 列密网格（选择、任务、大小、进度、状态、速度、剩余时间、连接数、添加/完成时间、操作）；表头可排序、骨架对齐、响应式隐藏列；保留选择/详情抽屉/暂停恢复/菜单/重试。
- **验证**：server `cargo fmt` / `clippy` / `cargo test`（104 passed）通过；web typecheck + build 通过；真实 Windows aria2 e2e 64/64 通过；两个 server 内嵌 `build.sha=554d2d7`，两包 `verify_fpk.py --build-sha 554d2d7` 均 OK。

## 目录

```text
packaging/
├── README.md                       # 本文件
├── fnos/                           # x86_64 源目录 + modl.fpk（Round 12 刷新）
├── fnos-arm/                       # aarch64 源目录 + modl.fpk（Round 12 刷新）
└── tools/normalize_fpk_modes.py    # Windows fnpack 输出后处理（mode + manifest.checksum）
```

两个源目录的完整结构、manifest 字段、`cmd/main` 生命周期语义、共同的缺口（未签名、无真机验证、无 i18n/卸载向导/`os_min_version` 等）见各自的 `README.md`。

## 重打与归一化（Windows）

1. 同步资源：`web/dist` 重新 build 后分别清空并复制到 `packaging/fnos/app/web` 与 `packaging/fnos-arm/app/web`；许可文本复制到 `app/LICENSE` 与 `app/aria2/COPYING`（两包同文，与仓库根 `LICENSE` 相同）。
2. 从 `packaging/fnos/` 复制出 `packaging/fnos-arm/`（排除 `modl.fpk`），把 `manifest` 的 `platform=x86` 改成 `platform=arm`，替换 `app/server/modl-server`、`app/aria2/aria2-next` 为 aarch64 构建，并更新 `app/server/README.md`、`app/aria2/README.md` 与根 README。
3. 在可写 cwd（本 session 直接在源目录会被环境拒绝写 `.modl.fpk-*`）分别执行：

   ```text
   fnpack.exe build --nosign -d E:\Code\MoTeam-cn\MoDL\packaging\fnos
   fnpack.exe build --nosign -d E:\Code\MoTeam-cn\MoDL\packaging\fnos-arm
   ```

4. Windows 上 fnpack 写出的 tar mode 全是 `0666`，必须再归一化（`cmd/*`、`aria2-next`、`modl-server` → 0755，其它文件 0644 或目录 0755，并重算 `manifest.checksum = md5(app.tgz)`）：

   ```text
   python packaging/tools/normalize_fpk_modes.py modl.fpk packaging/fnos/modl.fpk
   python packaging/tools/normalize_fpk_modes.py modl.fpk packaging/fnos-arm/modl.fpk
   ```

5. 校验：`tar -tvzf` 外层 `cmd/*` 为 `-rwxr-xr-x`；解 `app.tgz` 后确认两个二进制 mode `0755`、ELF `e_machine` 正确（x86_64=62、aarch64=183）、sha256 与上表一致，`app/LICENSE` 与 `app/aria2/COPYING` 都在，web 只有 `js/app.422c9544.js`（旧 hash 文件已清除）且 `index.html` 为最终 hash。

## 静态校验工具

`packaging/tools/verify_fpk.py` 可在不装 fnOS 的情况下校验 `.fpk`：`manifest.checksum == md5(app.tgz)`、platform x86/arm、service_port 16800、外层/内层必需文件与 mode（cmd/* 与两个二进制 0755、其它 0644）、ELF e_machine、web index 的 app chunk 引用、以及 `cmd/install_init` 不得含非注释 `mkdir`（防止再次在 fnOS 创建应用目录前预创建数据目录导致安装失败）。

```text
python packaging/tools/verify_fpk.py packaging/fnos/modl.fpk --build-sha 536ac5b
python packaging/tools/verify_fpk.py packaging/fnos-arm/modl.fpk --build-sha 536ac5b
```

两包当前均输出 `OK ... members=19/40 fpk_sha256=<hash>`。`--build-sha` 可省略（省略时不检查内嵌构建 SHA）。

## 许可

两包都随包附：`app/LICENSE`（MoDL 自身的 GPL-2.0-only 许可证文本）与 `app/aria2/COPYING`（Aria2 Next 的 GPL-2.0 许可证文本）。两文件各 18,092 B，SHA-256 `8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643`，与仓库根 `LICENSE` 同文；仓库根 `THIRD_PARTY_NOTICES.md` 记录 Aria2 Next 来源、源码地址与两架构校验值。

## CI 发布构建（未实际运行）

`.github/workflows/release-fpk.yml` 支持 `workflow_dispatch` 与 `v*` tag：在 ubuntu-latest 上构建 web，用 `cargo-zigbuild 0.25.1 + Zig 0.15.2` 交叉编译 `x86_64-unknown-linux-gnu` / `aarch64-unknown-linux-gnu`，写入对应 `app/server/modl-server` 与最新 `web/dist`，用官方 `fnpack-1.3.4-linux-amd64` 打出两包未签名 FPK，并上传 `modl-fpk-x86_64` / `modl-fpk-aarch64` artifacts。

当前仓库没有配置 GitHub remote，该 workflow **尚未在 Actions 上实际跑过**；其步骤对应本地已手工验证的命令（两种 zigbuild、fnpack、解包校验）。Linux 下无需 mode 归一化（checkout 保留 git 100755）。
