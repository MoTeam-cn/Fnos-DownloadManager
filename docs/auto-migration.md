# 声明式数据库自动迁移（GORM AutoMigrate 风格）

> 状态：已落地。`server/migrations/0001_init.sql`、`0002_s1_tokens_audit_tasks.sql` 已删除，
> `sqlx::migrate!` 已从代码与 `Cargo.toml` 中移除。schema 的唯一真源是
> `server/src/models.rs` 里的 Rust 结构体声明，启动时由 `server/src/schema/` 自动对齐。

## 1. 一句话模型

```rust
#[derive(Model)]
#[model(table = "auth_sessions", index(name = "idx_auth_sessions_expires_at", columns = "expires_at"))]
pub struct AuthSession {
    #[model(primary_key)]
    pub sid: String,
    pub created_at: String,
    pub expires_at: String,
    pub revoked_at: Option<String>,
    pub last_used_at: Option<String>,
    pub ip: Option<String>,
}
```

结构体字段就是列；Rust 类型就是 SQLite 列类型；`Option<T>` 就是可空；改结构体 = 改 schema。
启动时 `db::connect_and_migrate` 连接 SQLite 后调用：

```rust
let report = schema::auto_migrate(&pool, models::all()).await?;
```

函数签名保持不变（仍返回 `Result<SqlitePool, StartupError>`）；`auto_migrate` 返回
`MigrationReport`（`tables_created` / `columns_added` / `tables_rebuilt` / `indexes_created`）并
用 `tracing` 记录每个动作。第二次运行针对已对齐的数据库返回空报告（0 变更）。

## 2. GORM 参考与取舍

参考源码（上游，只读参考、未照搬代码）：

- GORM `migrator/migrator.go` @ `ead4e04ba7c6a49654649131e587133b1d9f3eca`：`https://github.com/go-gorm/gorm/blob/ead4e04ba7c6a49654649131e587133b1d9f3eca/migrator/migrator.go`
- GORM SQLite driver `migrator.go` @ `31e8941fbf2bbe43ac37878cfab5a3ec878ff178`：`https://github.com/go-gorm/sqlite/blob/31e8941fbf2bbe43ac37878cfab5a3ec878ff178/migrator.go`

（开发时用于比对的本地只读 clone 在 `E:\Workbench\.local\gorm-ref`、`E:\Workbench\.local\gorm-sqlite-ref`。）

| GORM 概念 | 位置 | 本实现的对应 |
| --- | --- | --- |
| `AutoMigrate`：按 model 顺序逐表处理，缺表 `CreateTable`，已有表比对列并补索引 | gorm-ref 122–206 | `schema::auto_migrate(&pool, models::all())`，`models::all()` 按被引用表在前的顺序返回 7 个 `ModelDef` |
| `CreateTable`：由 schema 生成 CREATE TABLE + 声明索引 | gorm-ref 216–317 | `engine::create_table_sql` + `ensure_indexes`（`CREATE [UNIQUE] INDEX IF NOT EXISTS`） |
| `AddColumn`：缺列 `ALTER TABLE ADD COLUMN` | gorm-ref 374 起 | `engine::migrate_model` 的 missing 分支；`NOT NULL` 无默认值在非空表上直接报 `SchemaError::MissingDefault`（GORM/SQLite 同样加不上） |
| `MigrateColumn`：类型 / 可空 / 默认值 / 唯一约束漂移检测 | gorm-ref 470–598 | `engine::column_drift_reasons`：type、nullability、default、内联 `UNIQUE`、主键集合、`AUTOINCREMENT`、外键 |
| 主键跳过 type/nullable 比较 | gorm-ref 480–486、540 | 同；`INTEGER PRIMARY KEY` 在 `PRAGMA table_info` 里 `notnull=0`，照 GORM 跳过可空比较，避免无谓 rebuild |
| SQLite `AlterColumn` → `recreateTable`（建临时表→复制→DROP→RENAME） | gorm-sqlite-ref 81–111、400–489 | `engine::rebuild_table`，临时表 `__modl_tmp_<table>`，单事务内完成 |
| `RunWithoutForeignKey`：重建前 `PRAGMA foreign_keys=OFF`，结束后恢复 | gorm-sqlite-ref 19–29 | `auto_migrate` 在**同一 pooled connection** 上关闭外键（SQLite 在事务内改不了该 pragma），结束时恢复为启动前的值；重建后跑 `PRAGMA foreign_key_check` |
| 保留旧索引/触发器，RENAME 时 `legacy_alter_table` 防止视图/触发器重解析 | gorm-sqlite-ref 436–485 | 重建前从 `sqlite_master` 保存 index/trigger DDL，建新表后重放；`ALTER TABLE ... RENAME` 前后开关 `PRAGMA legacy_alter_table` |
| `AutoMigrate` 不删除 model 里没有的列/表 | gorm 行为 | 同：未知表、未知列都保留；rebuild 时未知列一并复制（见 §5 限制） |

与 GORM 的差异（有意为之，保持小而透明）：

- 没有迁移版本表（`schema_migrations` / `_sqlx_migrations`）——schema 现状就是状态，声明与现状的 diff 即计划；
- SQLite 是唯一目标（MoDL 只支持 SQLite），不抽象多方言；
- 不支持 CHECK、生成列、列注释、复合主键以外的 GORM 高级 tag；本仓库所有表只需要当前子集；
- 不做「非唯一列被数据库额外加唯一约束」的反向拆除（不主动删约束）；
- Rust struct 只描述 schema，不承担 ORM 读写（handler 仍是参数化 sqlx 查询）。

## 3. `#[derive(Model)]` 语法（`server/modl-macro/`）

```rust
#[derive(modl_macro::Model as ModelDerive)] // models.rs 里别名导入以避免和 trait Model 重名
#[model(table = "api_tokens")]
#[model(index(name = "idx_audit_log_kind", columns = "kind,id"))] // 可多条，支持复合/唯一索引
pub struct ApiToken {
    #[model(primary_key)]
    pub id: String,
    #[model(unique)]
    pub token_hash: Vec<u8>,
    #[model(not_null, default = "1")]
    pub auth_version: i64,
    #[model(column = "db_name")] // 字段名≠列名时
    pub field: Option<String>,
}
```

字段属性（`#[model(...)]`）：

| 属性 | 含义 |
| --- | --- |
| `primary_key` | 列进入 PRIMARY KEY；非 `INTEGER` 主键生成 `"x" TEXT NOT NULL PRIMARY KEY` |
| `autoincrement` | 必须是 `primary_key` + `INTEGER`（`i64`）→ `"id" INTEGER PRIMARY KEY AUTOINCREMENT` |
| `not_null` | 非 `Option` 字段默认就 NOT NULL；对 `Option<T>` 用它强制 NOT NULL |
| `nullable` | 显式允许 NULL（一般直接用 `Option<T>`）；与 `not_null` 互斥 |
| `unique` | 列内联 `UNIQUE`（缺省时触发 rebuild 补上） |
| `default = "<SQL 表达式>"` | 原样拼进 `DEFAULT`，如 `"1"`、`"'draft'"`、`"CURRENT_TIMESTAMP"`（字符串字面量要自带单引号） |
| `column = "name"` | 覆盖列名（默认字段名） |
| `references = "table(column)"`（或 `table.column`）+ `on_delete = "CASCADE"` | 列级 `REFERENCES ... ON DELETE ...`；缺省/漂移会触发 rebuild |
| `index` / `unique_index` | 单列索引，自动命名 `idx_<table>_<column>`（唯一 / 普通） |
| `sql_type = "..."` | 覆盖自动推导的 SQLite 类型 |
| `ignore` | 该字段不建列 |

类型映射（`modl-macro/src/lib.rs::sql_type_of`）：

| Rust 类型 | SQLite 类型 | 可空 |
| --- | --- | --- |
| `String` | `TEXT` | 否 |
| `i8/i16/i32/i64/isize/u8/u16/u32/u64/usize/bool` | `INTEGER` | 否 |
| `f32/f64` | `REAL` | 否 |
| `Vec<u8>` | `BLOB` | 否 |
| `Option<T>`（T 为上面任一） | T 的类型 | 是 |

结构体属性：`#[model(table = "...")]` 必填；`#[model(index(name = "...", columns = "a,b", unique))]` 可选。
未知类型/未知属性在编译期报错，索引引用不存在的列也在编译期报错；运行时 `auto_migrate` 先
`validate_models`（重表/重列/重索引名、空类型、非法 FK action 等）。

## 4. 现有 7 个模型（覆盖原 0001 + 0002 全部表）

| 模型（`src/models.rs`） | 表 | 关键约束 |
| --- | --- | --- |
| `Setting` | `settings` | `key` PK |
| `Admin` | `admins` | `id` PK，`auth_version` NOT NULL DEFAULT 1 |
| `AuthSession` | `auth_sessions` | `sid` PK；索引 `idx_auth_sessions_expires_at(expires_at)` |
| `RefreshToken` | `refresh_tokens` | `id` PK；`sid` → `auth_sessions(sid)` ON DELETE CASCADE；`token_hash` UNIQUE；索引 `idx_refresh_tokens_sid(sid)` |
| `ApiToken` | `api_tokens` | `id` PK；`token_hash` UNIQUE |
| `AuditLog` | `audit_log` | `id INTEGER PRIMARY KEY AUTOINCREMENT`；复合索引 `idx_audit_log_kind(kind,id)` |
| `TaskMeta` | `task_meta` | `gid` PK |

旧迁移里的 `settings('schema', ...)` 种子行没有任何代码读取，未移植；其他表的列一一对应。

## 5. `auto_migrate` 的判定与动作（`server/src/schema/engine.rs`）

每张表：

1. `sqlite_master` 查不到表 → `CREATE TABLE`（模型列 + 模型索引），报告 `tables_created`。
2. 已有表 → 读 `pragma_table_info`、`pragma_index_list` / `pragma_index_info`、`pragma_foreign_key_list`，
   计算 `column_drift_reasons`：
   - 主键列集合/顺序不同；`AUTOINCREMENT` 有无不同（看 `sqlite_master.sql` 的词）；
   - 非主键列：declared type 不同（忽略大小写/空白）、NOT NULL 不同、DEFAULT 不同（去外层括号、`NULL` 视为无）、
     声明 `unique` 但库里没有单列唯一索引、声明了 `references` 但 FK 的 from/table/to/ON DELETE 不匹配；
   - 缺失列如果是 `PRIMARY KEY` / `UNIQUE` / `REFERENCES`（SQLite 的 `ALTER TABLE ADD COLUMN` 不允许）→ 需要 rebuild；
   - 缺失列是 `NOT NULL` 且无 `DEFAULT`：空表 → 走 rebuild 补；非空表 → `SchemaError::MissingDefault`，
     报错不会改库（提示加 DEFAULT 或改成 `Option<T>`）。
3. 有 drift 原因 → **rebuild**：
   - 新表 DDL = 模型列 + 未知旧列（按 `table_info` 重建 type/NOT NULL/DEFAULT）+ 模型未声明的旧 FK（表级子句）；
   - 单事务：`CREATE TABLE __modl_tmp_<t>` → `INSERT INTO tmp (旧列...) SELECT 旧列... FROM t` → `DROP TABLE t`
     → `PRAGMA legacy_alter_table=ON` → `ALTER TABLE tmp RENAME TO t` → 恢复 pragma → 重放旧 index/trigger DDL
     （引用了已不存在列/表的旧索引/触发器跳过并 warn）；
   - 事务外（同连接）已 `PRAGMA foreign_keys=OFF`，避免 DROP 父表时把子表 `ON DELETE CASCADE` 清空；
   - 结束跑 `PRAGMA foreign_key_check`，有违规行 → `SchemaError::ForeignKeyViolation`；
   - 报告 `tables_rebuilt`（含 reasons），随后 `ensure_indexes` 补模型里新增的索引。
4. 无 rebuild 且有缺失列 → `ALTER TABLE ... ADD COLUMN`（可空列 / 带 DEFAULT 的 NOT NULL 列），
   旧行保留并由 `DEFAULT` 回填；报告 `columns_added`。
5. `ensure_indexes`：按名字找索引；缺失 → `CREATE [UNIQUE] INDEX IF NOT EXISTS`；同名但列/唯一性/partial 不一致 →
   `DROP INDEX` 后重建；名字相同且定义一致 → 跳过。

`auto_migrate` 的约束：同一 `SqlitePool` 上只取 **一个** connection 完成全部迁移（pragma 是连接级的），
开始时若 `foreign_keys=1` 则置 OFF，最后无论成功失败都恢复为 ON；全部重建结束后才做一次外键检查。

### 哪些情况会 rebuild，哪些不会

| 变化 | 动作 | 数据 |
| --- | --- | --- |
| 新表 / 缺表 | CREATE TABLE + 索引 | — |
| 新字段：`Option<T>`，或带 `default` 的 NOT NULL | ALTER TABLE ADD COLUMN | 旧行保留，可空列为 NULL，DEFAULT 列回填 |
| 新字段：`NOT NULL` 无 `default` | 空表 rebuild；非空表 `MissingDefault` 错误 | 非空表报错时不改库 |
| 新字段：主键 / `unique` / `references` | rebuild | 旧行保留（NOT NULL 无默认且非空 → 错误） |
| 字段类型变化 | rebuild（重写声明类型；SQLite 按亲和性转换，如 `'42'`→`42`） | 保留 |
| `Option<T>` ↔ 非 `Option`（可空性变化） | rebuild | 保留 |
| `default` 变化 | rebuild | 保留 |
| `unique` 新声明 | rebuild（内联 UNIQUE）；表级 `index(unique)` 是 CREATE UNIQUE INDEX | 保留 |
| 主键 / `AUTOINCREMENT` 变化 | rebuild | 保留（`sqlite_sequence` 随 RENAME 走） |
| FK 新增 / ON DELETE 变化 | rebuild | 保留 |
| 表级索引缺失 / 定义漂移 | CREATE / DROP+CREATE INDEX | 不动数据 |
| 删除字段（模型里去掉） | **不删列**：旧列变成未知列被保留 | 保留 |
| 删除模型 / 多余表 | **不删表** | 保留 |
| 库里多出的未知列 | **不删**；rebuild 时复制（type/NOT NULL/DEFAULT 重建） | 保留 |
| 库里多出的索引/触发器 | rebuild 时原样重放 | 保留 |
| 库里多出的 FK（在模型未声明 FK 的列上） | rebuild 时作为表级 FK 保留 | 保留 |
| 库里多出的 CHECK / 未知列上的 UNIQUE 约束 | rebuild 时不重建（当前模型未使用） | 列数据保留，约束丢失 |

## 6. 如何加字段 / 改字段 / 加表

1. 在 `server/src/models.rs` 对应 struct 上加字段（或加新 struct 并在 `all()` 里按依赖顺序插入）。
2. 加索引：`#[model(index(name = "idx_<table>_<cols>", columns = "a,b"[, unique]))]`，
   或字段上 `#[model(index)]` / `#[model(unique_index)]`（自动名 `idx_<table>_<field>`）。
3. 新字段优先用 `Option<T>`，或 `#[model(default = "...")]` 给 NOT NULL 列一个默认值——这样对已上线
   数据库只走 `ADD COLUMN`，不 rebuild。
4. 测试：`cargo test --test auto_migrate`；涉及旧库升级时把旧 DDL 追加到测试 fixture 思路里验证
   首次 `auto_migrate` 的 report 为 0 变更。
5. 无需写 SQL 文件、无需登记版本号；不要手工改库结构（除临时调试）。

## 7. 启动接线

- `src/db.rs::connect_and_migrate`：记下 DB 文件此前是否存在 → 建父目录 → 打开 pool（WAL、NORMAL、
  `foreign_keys=ON`、busy_timeout 5s、最多 8 连接）→ **若 DB 已存在，先 `VACUUM INTO` 备份**（失败即中止启动，
  不跑迁移）→ `schema::auto_migrate(&pool, models::all()).await?` → 记录 report（0 变更时记一条 info）→
  迁移成功后按同前缀清理旧备份（保留最新 5 份；清理失败只 warn）。
- `src/error.rs::StartupError::Migration` 现在包裹 `crate::schema::SchemaError`（不再引用 `sqlx::migrate`）；
  新增 `StartupError::Backup(String)` 表示迁移前备份失败（startup 直接失败，迁移不会执行）。
- `src/lib.rs` 增加 `pub mod models; pub mod schema;` 和 `extern crate self as modl_server;`
  （让 crate 内 `#[derive(Model)]` 的展开能引用 `::modl_server::schema`）。
- `Cargo.toml`：新增 path 依赖 `modl-macro = { path = "modl-macro" }`；移除 sqlx 的 `migrate` feature。
- `server/migrations/` 目录与两份 SQL 已删除。

## 8. 测试（`server/tests/auto_migrate.rs`，10 个）

1. `empty_database_creates_all_tables_then_second_run_is_a_noop`：空库建 7 表 + 3 索引（report 10 项）、
   列/类型/默认值/PK/FK/唯一约束/autoindex 都对，二次运行 `is_empty()`；
2. `legacy_sql_schema_is_adopted_without_rebuild_or_data_loss`：用旧 0001+0002 DDL（含 `_sqlx_migrations`）
   建库灌数据 → `auto_migrate` 报告空、数据与未知表都在、`foreign_keys` 恢复、CASCADE 仍生效；
3. `missing_columns_and_index_are_added_preserving_rows`：缺列（nullable + NOT NULL DEFAULT）与缺索引原地补齐；
4. `new_not_null_default_columns_backfill_old_rows`：新 NOT NULL DEFAULT 列回填旧行；
5. `nullability_drift_rebuilds_and_preserves_data_and_unknown_columns`：可空性变化触发 rebuild，
   数据、未知列（含默认值/data）、未知表都保留；
6. `type_drift_rebuilds_and_preserves_data`：TEXT→INTEGER 类型漂移 rebuild 后数据可读回；
7. `unique_indexes_and_unique_columns_are_created_and_enforced`：缺唯一索引补建、缺内联 UNIQUE 走 rebuild，
   重复插入被 SQLite 拒绝；
8. `parent_rebuild_keeps_children_and_foreign_keys`：rebuild 父表时子表不被级联清空、`foreign_key_check` 干净、
   FK 仍在且 `ON DELETE CASCADE` 继续生效；`foreign_key_drift_rebuilds_the_child_table`：缺 FK 的旧子表 rebuild 后
   新 FK 生效（拒绝悬挂引用）；
9. `missing_not_null_column_without_default_is_a_clear_error`：非空表加 NOT NULL 无默认列报 `MissingDefault`
   且不改库，空表则走 rebuild。

## 9. 迁移前自动备份（`VACUUM INTO`）

数据安全要求：**升级前必须自动备份 DB 文件**。实现在 `server/src/db.rs`，`auto_migrate` 之前完成。

- **何时备份**：`connect_and_migrate` 在连接前检查 `db_path.exists()`。文件已存在（旧库/已有数据）→ 备份；
  文件不存在（全新库）→ 不备份，直接建表。即使 schema 无变化，已有库的每次启动都会留一份快照。
- **怎么备份**：在已打开的 pool 上执行 `VACUUM INTO ?`（路径作为绑定参数，不拼 SQL，无引号/注入问题）。
  `VACUUM INTO` 在 WAL 模式下读取一个一致性快照（包含已提交但还在 `-wal` 里的数据）并写出独立数据库，
  不会只拷主文件漏 WAL，也不需要停写；输出文件是普通可读的 SQLite 库（`PRAGMA integrity_check` = ok）。
- **命名**：与 DB 同目录，`<db 文件名>.bak-<unix-ms>`，如 `modl.db.bak-1767090000000`。`VACUUM INTO` 的
  目标不能已存在，因此分配名字时会从当前 unix-ms 起遇到已存在名字就 +1ms（`next_free_backup_path`），
  同毫秒连续启动也不会撞名；`VACUUM INTO` 返回“已存在”时最多重试 8 次。
- **保留策略**：同目录、同前缀（`<db 文件名>.bak-`）最多保留最近 5 份（`db::BACKUP_RETENTION = 5`）。
  清理发生在 `auto_migrate` 成功之后；按文件名（固定宽度 unix-ms）排序删最旧的。清理的读目录/删除失败只
  `tracing::warn!`，不影响启动成功。
- **失败语义**：备份创建失败（目录不可写、`VACUUM INTO` 报错、分配不到名字）→ 返回
  `StartupError::Backup("VACUUM INTO `...` failed for database `...`: ...")`，`connect_and_migrate` 关闭 pool
  并返回 Err，`auto_migrate` **不会执行**，不会出现“没备份就迁移”。
- **实现入口**：`connect_and_migrate(db_path)` → `connect_and_migrate_with_backup_dir(db_path, backup_dir)`；
  后者是私有的，测试可注入一个不存在的 `backup_dir` 强制备份失败而不动文件系统 ACL。
- **不做**：不压缩、不异地/云备份、不备份 `-wal`/`-shm`（`VACUUM INTO` 已含其内容）；备份文件不会被自动
  升级或删除（除 5 份保留策略）。

### 备份测试

- `server/tests/db_backup.rs`（3 个 integration test）：
  1. `fresh_database_has_no_backup_and_existing_database_gets_a_wal_consistent_snapshot`：新库无备份；
     已有库第二次 `connect_and_migrate` 生成 1 份 `modl.db.bak-<ms>`，`PRAGMA integrity_check=ok`，
     且在第一个 pool 仍打开（数据可能在 WAL）时写入的行也在备份里；
  2. `retention_keeps_the_latest_five_backups`：连续 1+6 次启动，第 6 次后只剩 5 份；最新一份是新生成的，
     最旧一份被删；剩余 5 份内容依次是 v1..v5（gen6 备份在写 v6 前拍下 v5），live DB 是 v6；
  3. `legacy_database_backup_is_taken_before_migration_and_stays_readable`：构造只有 `settings` + 旧 `admins`
     （无 `auth_version`）的旧库 → 启动后备份仍是迁移前 schema（无 S1 表、旧 `admins` 列、旧行在、
     `integrity_check=ok`），live 库已迁移（7 表、旧 admin 回填 `auth_version=1`、旧数据保留）；
     备份在迁移后仍存在可读；再启动一次会多一份“已迁移”快照；
- `src/db.rs` 单元测试（2 个）：
  `backup_failure_aborts_startup_before_migration`（注入不存在的备份目录 → `StartupError::Backup`，
  只有旧 `settings` 表、无迁移痕迹、无备份文件）；`backup_names_avoid_same_millisecond_collisions`
  （同一 unix-ms 下已存在 `...bak-1000` → 依次选到 `...bak-1001`、`...bak-1002`）。

## 10. 已知限制

- 一次启动的迁移不是全局单事务（每个 rebuild 各自事务；CREATE/ADD COLUMN 逐条执行）。中途失败可能留下已完成的
  前几步——重跑幂等，再跑一次会继续补齐。
- rebuild 对未知列只重建 type / NOT NULL / DEFAULT，不重建未知列上的 UNIQUE/CHECK（当前 schema 不含这种列）。
- DEFAULT 表达式原样拼接，模型属性是编译期常量（非用户输入），不存在注入面。
- 删除列/删表不是 AutoMigrate 的职责（GORM 也不删）；如需清理请手工处理。
- 备份是整库全量快照（大小≈DB 体积），不压缩、不异地存放；每次已有库启动都会新增一份（最多 5 份）。
- rebuild 是事务内的 temp→copy→rename，失败回滚保留原表。