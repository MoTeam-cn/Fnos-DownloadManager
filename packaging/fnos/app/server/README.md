# app/server — 后端二进制（S3a 已知缺口）

当前 FPK 源目录**没有**放入 Linux x86_64 的 `modl-server`：服务器端 S1 仍在收尾，本机是 Windows，未产出可用的 Linux 构建。

因此现在打出的 `.fpk` 可以完成 fnpack 构建/解包检查，但**不能真正启动**：`cmd/main start` 会检查 `server/modl-server` 是否存在且可执行，缺失时会向 `TRIM_TEMP_LOGFILE` 写用户可见错误并以 1 退出。

补齐方式（在 Linux 构建机 / CI 上）：

1. 在仓库 `server/` 下执行 `cargo build --release --locked`（目标 `x86_64-unknown-linux-gnu`）。
2. 把 `server/target/release/modl-server` 复制到本目录，文件名保持 `modl-server`，并保留可执行位（0755）。
3. 重新执行 `fnpack build --nosign`。

`cmd/main` 通过 `MODL_DATA_DIR=$TRIM_PKGVAR`、`MODL_WEB_DIR=$TRIM_APPDEST/web`、`MODL_ARIA2_BIN=$TRIM_APPDEST/aria2/aria2-next` 找到运行资源；无需把任何数据写回 `app/` 目录。
