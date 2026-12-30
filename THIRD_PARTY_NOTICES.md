# Third-party notices

## MoDL

MoDL 的源代码以 GNU General Public License v2.0（SPDX：`GPL-2.0-only`）发布，完整条款见仓库根 [LICENSE](LICENSE)。

## Aria2 Next 2.8.6

MoDL 原样分发 Aria2 Next 2.8.6 的官方预编译 Linux 二进制（x86_64 与 aarch64；未修改）作为内置下载引擎。

- 上游项目：<https://github.com/AnInsomniacy/aria2-next>
- 对应源码：<https://github.com/AnInsomniacy/aria2-next/tree/v2.8.6>
- 许可证：GNU General Public License v2.0（GPL-2.0）；条款文本见 `packaging/fnos/app/aria2/COPYING`（arm64 包同路径）
- 发布包内位置：`app/aria2/aria2-next`

随包二进制与校验值（来自上游 v2.8.6 release 的 `aria2-next-2.8.6-checksums.sha256`）：

| 架构 | 上游文件 | 字节 | SHA-256 |
| --- | --- | ---: | --- |
| x86_64 | `aria2-next-2.8.6-linux-x86_64` | 19,252,656 | `51a053d0b4d63a33425ed757a4acbc2a5d479bbd811b82d9a68c7d7f7fe9020c` |
| aarch64 | `aria2-next-2.8.6-linux-aarch64` | 18,317,056 | `c72d3bc670aa3ede1ba1964109397c388b3b6bd85ca5d269370b87652e9694ad` |

## 前端依赖

`web/` 的 npm 依赖（Vue、Vuetify、Pinia、Vue Router、@mdi/js 等）保留各自的许可证；版本锁定见 `web/package-lock.json`，生产构建产物中保留第三方许可注释。
