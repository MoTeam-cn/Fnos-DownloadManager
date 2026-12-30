# Third-party notices

## MoDL

MoDL 的源代码以 GNU General Public License v2.0（SPDX：`GPL-2.0-only`）发布，完整条款见仓库根 [LICENSE](LICENSE)。

## Aria2 Next 3.1.5

MoDL 原样分发 Aria2 Next 3.1.5 的官方预编译 Linux 二进制（x86_64 与 aarch64；未修改）作为内置下载引擎。

- 上游项目：<https://github.com/AnInsomniacy/aria2-next>
- 对应源码：<https://github.com/AnInsomniacy/aria2-next/tree/v3.1.5>
- 许可证：GNU General Public License v2.0（GPL-2.0）；条款文本见 `packaging/fnos/app/aria2/COPYING`（arm64 包同路径）
- 发布包内位置：`app/aria2/aria2-next`

随包二进制与校验值（来自上游 v3.1.5 release 的 `aria2-next-3.1.5-checksums.sha256`；该 checksum 文件 SHA-256 `f2e79c36d1fe0d6c820b5f7bb5e8eacf0a0f97b3a9ca3991b9eb97192fa4276c`）：

| 架构 | 上游文件 | 字节 | SHA-256 |
| --- | --- | ---: | --- |
| x86_64 | `aria2-next-3.1.5-linux-x86_64` | 19,248,656 | `628dc97a0b467e108050e8a454b88ec9e94014605bbc1145a458a9a2de64f119` |
| aarch64 | `aria2-next-3.1.5-linux-aarch64` | 18,295,512 | `726910b2a0d40579e47bbdfb3223d29d2d64c15c0f41fa6cd1eca28eaa779416` |

Aria2 Next 3.x 对 HTTP 429/503 会自动降速/退避而不是直接失败；MoDL 仍保留 Motrix 对齐的 503 重试配置（`max-tries=0`、`retry-wait=10`、`max-file-not-found=10`）。两个架构的 GLIBC 符号最高均为 2.35（静态检查；真机未验证）。

## 前端依赖

`web/` 的 npm 依赖（Vue、Vuetify、Pinia、Vue Router、@mdi/js 等）保留各自的许可证；版本锁定见 `web/package-lock.json`，生产构建产物中保留第三方许可注释。
