# aria2-next（Linux aarch64）

`aria2-next` 是 Aria2 Next 的官方预编译二进制，原样放入，未作修改：

- 版本：v2.8.6
- 文件：`aria2-next-2.8.6-linux-aarch64`
- 来源：https://github.com/AnInsomniacy/aria2-next/releases/tag/v2.8.6
- 下载地址：https://github.com/AnInsomniacy/aria2-next/releases/download/v2.8.6/aria2-next-2.8.6-linux-aarch64
- 大小：18317056 字节
- SHA-256：`c72d3bc670aa3ede1ba1964109397c388b3b6bd85ca5d269370b87652e9694ad`
- 官方校验文件：https://github.com/AnInsomniacy/aria2-next/releases/download/v2.8.6/aria2-next-2.8.6-checksums.sha256（SHA-256 `f3dd78812f8136b9d6aea9dcd9d848b0ee19c0489150202dcda9a7dcc204cd62`，其中该文件对应行与上值一致）

许可证：Aria2 Next 仓库为 GPL-2.0（本二进制继承其许可证）。发布前需随包附许可证文本与源码获取说明；仓库目前没有 LICENSE 文件，已在 `README.md` 的缺口清单中记录。

二进制由 `cmd/main` 通过 `MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next` 传给 `modl-server`，服务端负责以独立进程方式启动/关闭 sidecar。
