# fnOS FPK 打包（S3 才产出可安装包）

当前是脚手架；还没有 FPK 产物，也没有真机安装验证。以下字段来自 `docs/design-v0.3.md` §3.3 / §8 与 fnOS 官方文档核实结果。

## 已确定

- `app/ui/config` 的 `modl.main`：`type=iframe`、`protocol=http`、`port=16800`、`url=/`、`allUsers=false`。
- `manifest` 用 `desktop_uidir=ui`、`desktop_applaunchname=modl.main`；`service_port=16800`；`checkport=true`；`disable_authorization_path=false`。
- 入口与直接 WebUI 是同一个 SPA、同一端口；**不要**设 `Set-Cookie`。
- `manifest` 的 `micro_app=true`：官方说接前端 JS SDK（`@trimjs/web-app`）必须；v1 先只用手动授权目录。
- 打包 x86 / arm 分开，不把两个架构的 Aria2 sidecar 塞进同一个包。

## 还没做

- `manifest.template`、`cmd/` 生命周期、wizard、i18n、图标、签名与未签名包真机验证。
- 注意：参考仓库里的 `desktop_appname` 是旧字段；官方当前文档是 `desktop_applaunchname`。

目录：
- `app/ui/config` 已放草案。
- 其余目录到 S3 再补。
