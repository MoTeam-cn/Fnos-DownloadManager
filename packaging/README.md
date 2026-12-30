# MoDL fnOS FPK 打包（x86_64 + aarch64）

MoDL 的 fnOS 应用包按架构分成两个独立 FPK 源目录：`fnos/`（x86_64）与 `fnos-arm/`（aarch64）。不提供 `all` 合并包——两包的 `modl-server` 与 `aria2/aria2-next` 是不同架构的 ELF，`manifest.platform` 分别为 `x86` 与 `arm`。

## 两个包

| | x86_64 | aarch64 |
| --- | --- | --- |
| 源目录 | `packaging/fnos/` | `packaging/fnos-arm/` |
| `manifest.platform` | `x86` | `arm` |
| `app/server/modl-server` | 9,196,712 B · `a56322a3514890496d06bc180edb5cabdc360a25608d73bdc26cc4ce8c8f12b0` | 8,493,472 B · `a4312b7353b59baf176e16381fa13845c2ebf35c15de3761597ae30a1f7477af` |
| ELF `e_machine` | 62 (`0x3e`, x86_64) | 183 (`0xb7`, aarch64) |
| `app/aria2/aria2-next` | 19,252,656 B · `51a053d0b4d63a33425ed757a4acbc2a5d479bbd811b82d9a68c7d7f7fe9020c` | 18,317,056 B · `c72d3bc670aa3ede1ba1964109397c388b3b6bd85ca5d269370b87652e9694ad` |
| 未签名 FPK 产物 | `fnos/modl.fpk`：12,541,096 B · `5ff08fea973efaf2d693f3d5f14a2ad18099c899099dca09049b0ae1c7fc00ad` | `fnos-arm/modl.fpk`：12,611,237 B · `092692d2b3306d1429663a7e6b96e012325ec15c7ae033d54b0399a1517b7b26` |
| 状态 | S3b → 本轮刷新（最终 web + 许可文本） | S3c（新增；最终 web + 许可文本） |

- 两个 `modl.fpk` 均在各自目录下并被 `.gitignore` 忽略（不入库）；每次 fnpack 构建的 tar 时间戳不同，重打后 SHA-256 会变（上表为当前磁盘产物）。
- 两包均为 `fnpack 1.3.4 build --nosign` 的**未签名**本地调试包，不能上架；**均未在 Linux/fnOS 真机上运行验证**（只做了打包/静态/内嵌校验）。
- 两包除 `manifest.platform`、`app/server/*`、`app/aria2/*` 与各自 README 外完全一致：同一份 `app/web/`（21 文件 / 939,830 B；`index.html` sha `5a3ad926…`，`js/app.b899fbee.js` 121,705 B sha `156cfce0…`）、`cmd/`、`config/`、`app/LICENSE`、`app/aria2/COPYING`、`wizard/install`、图标。两包本轮都已同步最终 `web/dist` 与许可文本并重打。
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

5. 校验：`tar -tvzf` 外层 `cmd/*` 为 `-rwxr-xr-x`；解 `app.tgz` 后确认两个二进制 mode `0755`、ELF `e_machine` 正确（x86_64=62、aarch64=183）、sha256 与上表一致，`app/LICENSE` 与 `app/aria2/COPYING` 都在，web 只有 `js/app.b899fbee.js`（无旧 `app.5973b82f.js`）且 `index.html` 为最终 hash。

## 许可

两包都随包附：`app/LICENSE`（MoDL 自身的 GPL-2.0-only 许可证文本）与 `app/aria2/COPYING`（Aria2 Next 的 GPL-2.0 许可证文本）。两文件各 18,092 B，SHA-256 `8177f97513213526df2cf6184d8ff986c675afb514d4e68a404010521b880643`，与仓库根 `LICENSE` 同文；仓库根 `THIRD_PARTY_NOTICES.md` 记录 Aria2 Next 来源、源码地址与两架构校验值。

## CI 发布构建（未实际运行）

`.github/workflows/release-fpk.yml` 支持 `workflow_dispatch` 与 `v*` tag：在 ubuntu-latest 上构建 web，用 `cargo-zigbuild 0.25.1 + Zig 0.15.2` 交叉编译 `x86_64-unknown-linux-gnu` / `aarch64-unknown-linux-gnu`，写入对应 `app/server/modl-server` 与最新 `web/dist`，用官方 `fnpack-1.3.4-linux-amd64` 打出两包未签名 FPK，并上传 `modl-fpk-x86_64` / `modl-fpk-aarch64` artifacts。

当前仓库没有配置 GitHub remote，该 workflow **尚未在 Actions 上实际跑过**；其步骤对应本地已手工验证的命令（两种 zigbuild、fnpack、解包校验）。Linux 下无需 mode 归一化（checkout 保留 git 100755）。
