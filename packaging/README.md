# MoDL fnOS FPK 打包（x86_64 + aarch64）

MoDL 的 fnOS 应用包按架构分成两个独立 FPK 源目录：`fnos/`（x86_64）与 `fnos-arm/`（aarch64）。不提供 `all` 合并包——两包的 `modl-server` 与 `aria2/aria2-next` 是不同架构的 ELF，`manifest.platform` 分别为 `x86` 与 `arm`。

## 两个包

| | x86_64 | aarch64 |
| --- | --- | --- |
| 源目录 | `packaging/fnos/` | `packaging/fnos-arm/` |
| `manifest.platform` | `x86` | `arm` |
| `app/server/modl-server` | 9,341,912 B · `96ab417dea94a7a2f9ede986a852ddc83267bfe99d186d03d6e8ae697e01bc6e` | 8,636,360 B · `6753c65632f0a60aae312597f16e7a48c04b6e4d17959a5f01961457bf9e3e39` |
| ELF `e_machine` | 62 (`0x3e`, x86_64) | 183 (`0xb7`, aarch64) |
| `app/aria2/aria2-next` | 19,252,656 B · `51a053d0b4d63a33425ed757a4acbc2a5d479bbd811b82d9a68c7d7f7fe9020c` | 18,317,056 B · `c72d3bc670aa3ede1ba1964109397c388b3b6bd85ca5d269370b87652e9694ad` |
| 未签名 FPK 产物 | `fnos/modl.fpk`：12,597,307 B · `ddb3a492c2a38db05231020803daecf4994ae878ef2a0d5f44fb69954344bec6` | `fnos-arm/modl.fpk`：12,674,629 B · `ee78afed872f117aff270a1b007d7719099e63d2801718f81f178d092a495b27` |
| 状态 | S3b → 本轮刷新（最终 web + 许可文本） | S3c（新增；最终 web + 许可文本） |

- 两个 `modl.fpk` 均在各自目录下并被 `.gitignore` 忽略（不入库）；每次 fnpack 构建的 tar 时间戳不同，重打后 SHA-256 会变（上表为当前磁盘产物）。
- 两包均为 `fnpack 1.3.4 build --nosign` 的**未签名**本地调试包，不能上架；**均未在 Linux/fnOS 真机上运行验证**（只做了打包/静态/内嵌校验）。
- 两包除 `manifest.platform`、`app/server/*`、`app/aria2/*` 与各自 README 外完全一致：同一份 `app/web/`（21 文件 / 943,034 B；`index.html` sha `46136c4f…`，`js/app.a86d0b33.js` 124,611 B sha `ee9db793…`）、`cmd/`、`config/`、`app/LICENSE`、`app/aria2/COPYING`、`wizard/install`、图标。两包本轮都已同步最终 `web/dist` 与许可文本并重打。
- 选择：fnOS 机器为 x86_64 → `packaging/fnos/modl.fpk`；ARM64 设备 → `packaging/fnos-arm/modl.fpk`。两者不可混用。

## 目录

```text
packaging/
├── README.md                       # 本文件
├── fnos/                           # x86_64 源目录 + modl.fpk（S3b，本轮刷新）
├── fnos-arm/                       # aarch64 源目录 + modl.fpk（S3c）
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

5. 校验：`tar -tvzf` 外层 `cmd/*` 为 `-rwxr-xr-x`；解 `app.tgz` 后确认两个二进制 mode `0755`、ELF `e_machine` 正确（x86_64=62、aarch64=183）、sha256 与上表一致，`app/LICENSE` 与 `app/aria2/COPYING` 都在，web 只有 `js/app.a86d0b33.js`（无旧 `app.5973b82f.js`）且 `index.html` 为最终 hash。

## 静态校验工具

`packaging/tools/verify_fpk.py` 可在不装 fnOS 的情况下校验 `.fpk`：`manifest.checksum == md5(app.tgz)`、platform x86/arm、service_port 16800、外层/内层必需文件与 mode（cmd/* 与两个二进制 0755、其它 0644）、ELF e_machine、web index 的 app chunk 引用、以及 `cmd/install_init` 不得含非注释 `mkdir`（防止再次在 fnOS 创建应用目录前预创建数据目录导致安装失败）。

```text
python packaging/tools/verify_fpk.py packaging/fnos/modl.fpk --build-sha 442d365
python packaging/tools/verify_fpk.py packaging/fnos-arm/modl.fpk --build-sha 442d365
```

两包当前均输出 `OK ... members=19/40 fpk_sha256=<hash>`。`--build-sha` 可省略（省略时不检查内嵌构建 SHA）。

## 许可

两包都随包附：`app/LICENSE`（MoDL 自身的 GPL-2.0-only 许可证文本）与 `app/aria2/COPYING`（Aria2 Next 的 GPL-2.0 许可证文本）。两文件各 18,092 B，SHA-256 `8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643`，与仓库根 `LICENSE` 同文；仓库根 `THIRD_PARTY_NOTICES.md` 记录 Aria2 Next 来源、源码地址与两架构校验值。

## CI 发布构建（未实际运行）

`.github/workflows/release-fpk.yml` 支持 `workflow_dispatch` 与 `v*` tag：在 ubuntu-latest 上构建 web，用 `cargo-zigbuild 0.25.1 + Zig 0.15.2` 交叉编译 `x86_64-unknown-linux-gnu` / `aarch64-unknown-linux-gnu`，写入对应 `app/server/modl-server` 与最新 `web/dist`，用官方 `fnpack-1.3.4-linux-amd64` 打出两包未签名 FPK，并上传 `modl-fpk-x86_64` / `modl-fpk-aarch64` artifacts。

当前仓库没有配置 GitHub remote，该 workflow **尚未在 Actions 上实际跑过**；其步骤对应本地已手工验证的命令（两种 zigbuild、fnpack、解包校验）。Linux 下无需 mode 归一化（checkout 保留 git 100755）。
