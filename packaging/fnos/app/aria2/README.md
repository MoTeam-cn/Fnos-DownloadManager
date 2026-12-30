# aria2-next（Linux x86_64）

`aria2-next` 是 Aria2 Next 的官方预编译二进制，原样放入，未作修改：

- 版本：v3.1.5
- 文件：`aria2-next-3.1.5-linux-x86_64`
- 来源：https://github.com/AnInsomniacy/aria2-next/releases/tag/v3.1.5
- 下载地址：https://github.com/AnInsomniacy/aria2-next/releases/download/v3.1.5/aria2-next-3.1.5-linux-x86_64
- 大小：19248656 字节
- SHA-256：`628dc97a0b467e108050e8a454b88ec9e94014605bbc1145a458a9a2de64f119`
- 官方校验文件：https://github.com/AnInsomniacy/aria2-next/releases/download/v3.1.5/aria2-next-3.1.5-checksums.sha256（SHA-256 `f2e79c36d1fe0d6c820b5f7bb5e8eacf0a0f97b3a9ca3991b9eb97192fa4276c`，其中该文件对应行与上值一致）
- GLIBC：依赖最高 GLIBC 2.35（静态检查；未在 fnOS 真机验证）
- 3.x 行为：HTTP 429/503 会自动降速/退避，而不是直接失败；MoDL 仍保留 Motrix 对齐的 503 重试配置（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）

许可证：Aria2 Next 仓库为 GPL-2.0（本二进制继承其许可证）。包内随附 `app/aria2/COPYING`（GPL-2.0 文本）与仓库根 `LICENSE`；来源、源码地址与校验值见 `THIRD_PARTY_NOTICES.md`。

二进制由 `cmd/main` 通过 `MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next` 传给 `modl-server`，服务端负责以独立进程方式启动/关闭 sidecar。
