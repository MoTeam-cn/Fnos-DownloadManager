# aria2-next（Linux x86_64）

`aria2-next` 是 Aria2 Next 的官方预编译二进制，原样放入，未作修改：

- 版本：v2.8.6
- 文件：`aria2-next-2.8.6-linux-x86_64`
- 来源：https://github.com/AnInsomniacy/aria2-next/releases/tag/v2.8.6
- 下载地址：https://github.com/AnInsomniacy/aria2-next/releases/download/v2.8.6/aria2-next-2.8.6-linux-x86_64
- 大小：19252656 字节
- SHA-256：`51a053d0b4d63a33425ed757a4acbc2a5d479bbd811b82d9a68c7d7f7fe9020c`
- 官方校验文件：https://github.com/AnInsomniacy/aria2-next/releases/download/v2.8.6/aria2-next-2.8.6-checksums.sha256（SHA-256 `f3dd78812f8136b9d6aea9dcd9d848b0ee19c0489150202dcda9a7dcc204cd62`，其中该文件对应行与上值一致）

许可证：Aria2 Next 仓库为 GPL-2.0（本二进制继承其许可证）。发布前需随包附许可证文本与源码获取说明；仓库目前没有 LICENSE 文件，已在 `README.md` 的缺口清单中记录。

二进制由 `cmd/main` 通过 `MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next` 传给 `modl-server`，服务端负责以独立进程方式启动/关闭 sidecar。
