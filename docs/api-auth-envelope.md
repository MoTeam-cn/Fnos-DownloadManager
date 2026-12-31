# MoDL 直接接口签名与统一响应（v0.7.0）

## 1. 适用范围

- **统一响应包**：所有受保护的 `/api/*` JSON 响应。
- **请求头签名校验**：所有受保护的 `/api/*` 直接调用（含 GET / POST / PATCH / DELETE、SSE 连接、诊断包下载）。
- **排除**：
  - `/jsonrpc`（保留 aria2 JSON-RPC 自己的 token / scope / Origin 机制，无响应包、无签名头）；
  - 公开接口：`GET/POST /api/setup`、`POST /api/auth/login`、`POST /api/auth/refresh`；
  - 签名脚本的公开引导接口：`GET /api/pre.js`、`GET /api/hash.js`；
  - SPA 静态资源与兜底 HTML；
  - 非 JSON 响应：`GET /api/events`（SSE，但连接本身需要签名）、`GET /api/diagnostics/bundle`（ZIP，需要签名，但二进制不套 JSON 包）。

## 2. 统一响应包

受保护直接接口的成功响应：

```json
{ "errno": 0, "data": { "ok": true }, "msg": "ok", "time": 1798725606 }
```

受保护直接接口的错误响应（HTTP 状态码保留，`errno` 与 HTTP 状态一致；错误明细保持原 `{error:{code,message,fields?}}` 结构放在 `data` 内）：

```json
{ "errno": 401, "data": { "error": { "code": "missing_signature", "message": "Request signature headers are required" } }, "msg": "Request signature headers are required", "time": 1798725606 }
```

- `time` 是服务端 Unix 秒。
- `204 No Content` 统一转为 `200` + `{errno:0,data:null,msg:"ok",time}`（受保护接口唯一一个空响应是删除 RPC 凭据）。
- 公开接口、`/jsonrpc`、SSE、ZIP 保持原响应格式。
- 中间件：`server/src/api_envelope.rs`（最外层包裹，逐路径判定；只读取 `application/json` 响应）。

## 3. 请求头与签名算法

每个受保护直接请求必须同时带：

| 头 | 值 |
|---|---|
| `X-Modl-Time` | Unix 秒，允许与服务器相差 ±300 秒 |
| `X-Modl-Nonce` | 16 字节 CSPRNG 的小写 hex（32 字符，允许 16–64 位字母数字） |
| `X-Modl-Sign` | 64 位小写 hex HMAC-SHA256 |

规范化请求（`\n` 连接，无尾随换行）：

```text
MODL-AUTH-V1
<METHOD 大写>
<原始 raw path>
<原始 raw query 或空串>
<body digest>
<X-Modl-Time>
<X-Modl-Nonce>
```

- `body digest`：除 `multipart/form-data` 外，为**实际请求体字节**的 SHA-256 小写 hex；空 body 是 `e3b0c442...`。
- `multipart/form-data`（torrent 上传）的 digest 固定为 `-`：浏览器生成 boundary，客户端无法在发送前得到完全相同字节；该请求仍受完整 path/query/method/time/nonce 签名约束，且 nonce 一次性，不能重放。
- 密钥材料：`hex(SHA-256("MODL-AUTH-KEY-V1:" + access_token))` 的 ASCII 字节（64 位 hex 字符串作为 HMAC key）。
- 签名：`hex(HMAC-SHA256(key material, canonical))`。
- 服务端在 Bearer JWT + 会话校验通过后校验签名；因此过期 token 仍先返回 `401 token_expired`（前端刷新后重试），不会因签名失败误触发刷新。
- 校验成功后 nonce 写入进程内一次性缓存，有效期至 `max(time, now) + 330s`，过期条目在每次校验时清理。
- 新增错误码（均为 `401`）：`missing_signature`、`invalid_signature`、`signature_expired`、`nonce_replayed`。

实现：`server/src/auth/signature.rs`（HMAC、canonical、常量时间摘要比较、nonce cache）与 `server/src/auth/middleware.rs`（读取精确 body 后重建请求）。

## 4. 客户端算法下发：pre.js → hash.js

1. 前端首次发出需要签名的请求时（登录成功之后），`web/src/services/http/signing.ts` 动态插入 `GET /api/pre.js`。
2. `pre.js` 由后端生成，返回后动态创建 `<script src="/api/hash.js?v=1">`，并把加载结果挂到 `window.__MODL_SIGN_READY__`（Promise）。
3. `hash.js` 由 `server/scripts/build-auth-hash.mjs` 生成，命令：

```bash
node server/scripts/build-auth-hash.mjs
```

4. `hash.js` 不是明文函数：它包含一个栈式字节码 VM（`PUSH_STR` / `LOAD_ARG` / `CONCAT` / `CALL` / `RETURN`），程序字节和字符串表用位置相关异或加密后以数字数组返回，SHA-256/HMAC 作为 VM 宿主原语随脚本下发。规范请求的拼接与 key 派生在字节码中完成，对外只暴露 `window.__MODL_HASH__.sign(...)`。
5. `hash.js` 请求为 `no-store`，`pre.js` / `hash.js` 均为同源脚本，符合现有 CSP `script-src 'self'`；不使用 `eval`。
6. 前端只从 `hash.js` 拿 `{time, nonce, sign}`，随后组装 `X-Modl-Sign`、`X-Modl-Nonce`、`X-Modl-Time`；`Authorization: Bearer` 仍是主鉴权。

**边界**：任何在浏览器执行的算法都可被逆向；VM 字节码 + 字符串加密用于提高静态分析成本，不应当作保密算法或替代 HTTPS/网关。真正的鉴权锚点仍是 access token、一次性 nonce、时间窗与标准 HMAC-SHA256。

## 5. 前端适配

`web/src/services/http/httpApi.ts`：
- `raw`：JSON body 的 `JSON.stringify` 结果就是签名 body；FormData 传 `null`；先签名再 `fetch`；成功响应自动解包 `{errno,data,msg,time}`（公开接口/旧响应原样使用）；错误自动读取 `data.error`。
- `rawDownload`：诊断 ZIP 的 GET 也附签名头，错误仍解析响应包。
- `subscribe`：SSE 的 `fetch` 连接也附签名头；`recheckAuth` 走同一 `raw`。
- 401 `token_expired` 探测同时支持旧的 `error.code` 和新的 `data.error.code`。
- 没有 `pre.js` 加载（例如 mock 模式）不会触碰后端；`/api` 模式下加载失败会给出 `sign_unavailable` 错误提示。

## 6. 测试覆盖

- Rust 单元：RFC 4231 HMAC 向量、空串 SHA-256、canonical 形状、浏览器 VM 与 Rust 的 golden signature（`91da62ca...`）、nonce 重放/时间过期。
- `server/tests/signing_envelope.rs`：精确四字段包、错误包、公开接口不套包、缺签名/伪造签名/过期/改 path/重放 nonce。
- 现有集成测试 helper 自动签名请求并解包响应；带 `envelope` 字段可检查原始四字段包。
- 浏览器真机流程（本地真实 server + 构建后的 web）：setup → login → `/api/pre.js` → `/api/hash.js?v=1` → `/api/auth/me`、`/api/snapshot`、`/api/settings`、`/api/tokens`、`/api/events` 均 200，控制台无错误。
