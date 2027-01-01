/** MoDL API 数据类型（与 docs/design-v0.3.md §7 保持一致；手写维护，后端接入时以此为准）。 */

export type TaskStatus = 'active' | 'waiting' | 'paused' | 'complete' | 'error' | 'removing';
export type TaskKind = 'http' | 'ftp' | 'magnet' | 'torrent';
export type TaskView = 'downloads' | 'completed' | 'failed';
export type TaskFilter = 'all' | 'active' | 'waiting' | 'paused';
export type SortKey = 'added' | 'name' | 'size' | 'progress' | 'speed';

export interface TaskFile {
  index: number;
  path: string;
  name: string;
  length: number;
  completedLength: number;
  /** aria2 select-file 状态：false 表示不下载该文件。 */
  selected?: boolean;
}

export interface Task {
  gid: string;
  name: string;
  kind: TaskKind;
  status: TaskStatus;
  totalBytes: number;
  completedBytes: number;
  downloadSpeed: number;
  uploadSpeed: number;
  etaSeconds: number | null;
  connections: number;
  dir: string;
  errorCode: number | null;
  error: string | null;
  filesCount: number;
  files: TaskFile[];
  queuePosition: number | null;
  addedAt: string | null;
  completedAt?: string | null;
  uris: string[];
  /** 磁力链接：元数据尚未取回（不显示假进度）。 */
  metaPending?: boolean;
  /** 磁链元数据已解析，等待用户确认文件后才开始下载。 */
  awaitingConfirmation?: boolean;
  /** 由磁链元数据任务解析而来：原始元数据 GID（旧详情链接可据此找到本任务）。 */
  metadataGid?: string;
  /** 仅 mock 使用：预计取回元数据的时间（毫秒时间戳）。 */
  metaReadyAt?: number;
}

export type TaskFileContextStatus = 'available' | 'partial' | 'missing' | 'unavailable';

export type TaskFileContextReason =
  | 'task_not_complete'
  | 'no_files'
  | 'no_authorized_dir'
  | 'path_unauthorized'
  | 'path_unsafe'
  | 'dir_unavailable'
  | 'check_failed';

export interface TaskFileContextFile {
  index: number;
  name: string;
  path: string;
  exists: boolean;
  /** 实际磁盘大小（字节）；文件不存在时为 null。 */
  sizeBytes: number | null;
}

/** GET /api/tasks/:gid/file-context：只读检查任务文件是否仍在磁盘上。 */
export interface TaskFileContext {
  gid: string;
  status: TaskFileContextStatus;
  /** status 为 unavailable 时的细分原因（其余状态为 null）。 */
  reason: TaskFileContextReason | null;
  taskStatus: TaskStatus;
  dir: string;
  dirExists: boolean;
  files: TaskFileContextFile[];
  existingFiles: string[];
  missingFiles: string[];
  /** 仅单文件任务且文件存在时给出。 */
  openFilePath: string | null;
  /** 单个存在的文件，否则为存在的任务目录；不能安全打开时为 null。 */
  fileManagerPath: string | null;
  detailPaths: string[];
  checkedAt: string;
}

export interface TaskMetaRecheckMissingEntry {
  gid: string;
  addedAt: string;
  source: string | null;
  dir: string;
  name: string;
  path: string;
}

export interface TaskMetaRecheckUncheckedReason {
  /** no_dir / no_filename / awaiting_confirmation / no_authorized_dir / dir_not_authorized / path_unsafe / dir_unavailable / check_failed */
  code: string;
  count: number;
}

/** GET /api/task-meta/recheck：按任务创建时间复查 task_meta 记录的文件是否仍在磁盘上。 */
export interface TaskMetaRecheckResult {
  checkedAt: string;
  from: string | null;
  to: string | null;
  total: number;
  present: number;
  missing: number;
  unchecked: number;
  missingEntries: TaskMetaRecheckMissingEntry[];
  uncheckedReasons: TaskMetaRecheckUncheckedReason[];
}

/** 本机文件扫描结果里的单个文件。 */
export interface LocalFileEntry {
  name: string;
  path: string;
  size: number;
}

/** 扫描时被跳过的条目计数（隐藏文件、系统文件、符号链接等）。 */
export interface LocalFilesSkipped {
  hidden: number;
  system: number;
  symlink: number;
  unreadable: number;
  depth: number;
}

/** GET /api/local-files?dir=：只读扫描授权目录，得到磁盘上实际存在的文件清单。 */
export interface LocalFilesResult {
  checkedAt: string;
  root: string;
  files: LocalFileEntry[];
  total: number;
  truncated: boolean;
  skipped: LocalFilesSkipped;
}

export interface TaskStats {
  active: number;
  waiting: number;
  paused: number;
  complete: number;
  error: number;
  total: number;
  totalSpeed: number;
}

export interface EngineInfo {
  name: string;
  version: string | null;
  available: boolean;
  /** 后端可选的细分状态；mock 会填充 running / restarting / error / not_configured。 */
  status?: 'running' | 'restarting' | 'error' | 'not_configured' | 'stopped' | string;
  restarting?: boolean;
  restartCount?: number;
  lastError?: string | null;
}

export interface Snapshot {
  tasks: Task[];
  engine: EngineInfo | null;
  serverTime?: string;
}

// ── 管理端鉴权（与 server/ 契约一致：snake_case） ─────────────────────────────

export interface SetupStatus { needsSetup: boolean; }

export interface AuthTokens {
  access_token: string;
  access_expires_at: string;
  refresh_token: string;
  refresh_expires_at: string;
}

export interface AdminInfo {
  id: number;
  username: string;
  role: 'admin';
  auth_version: number;
  session_id: string;
  session_expires_at: string;
  created_at: string;
}

export interface BuildInfo {
  sha?: string;
  date?: string;
  profile?: string;
  target?: string;
  [key: string]: string | undefined;
}

export interface SystemInfo {
  version: string;
  build: BuildInfo;
  engine: EngineInfo;
  started_at: string;
  uptime_seconds: number;
}

// ── 诊断 ────────────────────────────────────────────────────────────────────

export type DebugLogLevel = 'error' | 'warn' | 'info' | 'debug' | 'trace';

export interface DebugLogEntry {
  seq: number;
  /** 最近一次出现时间（RFC3339 UTC，毫秒精度）。 */
  at: string;
  /** 首次出现时间；repeat_count > 1 时用于提示合并窗口。 */
  first_at: string;
  level: DebugLogLevel | string;
  /** 模块 / tracing target。 */
  target: string;
  message: string;
  /** 连续相同消息的合并次数（>= 1）。 */
  repeat_count: number;
}

export interface DebugLogStats {
  capacity: number;
  count: number;
  /** 因环形缓冲已满被淘汰的条数（累计）。 */
  dropped: number;
  total_pushed: number;
  next_seq: number;
  approx_bytes: number;
  counts_by_level: Record<string, number>;
}

export interface DiagnosticsLogFile {
  name: string;
  size_bytes: number;
  modified_at: string | null;
  tail_bytes: number;
  included: boolean;
}

export interface DiagnosticsLogsInfo {
  stats: DebugLogStats;
  files: DiagnosticsLogFile[];
  total_bytes: number;
  file_count: number;
}

export interface DiagnosticsBundleLimits {
  format: string;
  max_bytes: number;
  per_file_tail_bytes: number;
  max_log_files: number;
  max_ring_entries: number;
}

export interface DiagnosticsProcessInfo {
  pid: number;
  listen_port: number;
}

export interface DiagnosticsInfo {
  system: SystemInfo;
  logs: DiagnosticsLogsInfo;
  bundle: DiagnosticsBundleLimits;
  data_dir: string;
  db_size_bytes: number;
  process: DiagnosticsProcessInfo;
}

export interface DiagnosticsLogsPayload {
  entries: DebugLogEntry[];
  stats: DebugLogStats;
}

export interface ClearDiagnosticsLogsResult {
  cleared: number;
  stats: DebugLogStats;
}

/** 带鉴权下载的诊断包（真实后端为脱敏 ZIP；mock 为 JSON Blob）。 */
export interface DiagnosticsBundleDownload {
  blob: Blob;
  filename: string;
  contentType: string;
}

// ── 设置 ────────────────────────────────────────────────────────────────────

/** 服务端设置（snake_case）。外观（theme / density）仅保存在本机，不在服务端。 */
export type FileAllocation = 'falloc' | 'none';

export interface AppSettings {
  default_dir: string;
  max_concurrent: number;
  /** 全局限速，KiB/s；0 = 不限。 */
  global_download_limit: number;
  split: number;
  max_connection_per_server: number;
  /** 文件空间分配：falloc = 预占空间（默认）；none = 边下边占。 */
  file_allocation: FileAllocation;
  listen_port: number;
  allowed_origins: string[];
}

export interface SettingsPayload {
  settings: AppSettings;
  effective: AppSettings;
  authorized_dirs: string[];
  restart_required: boolean;
}

// ── RPC 凭据 ────────────────────────────────────────────────────────────────

export type RpcScope = 'read' | 'add' | 'control' | 'manage';

export interface ApiToken {
  id: string;
  name: string;
  token_prefix: string;
  scopes: RpcScope[];
  allowed_dirs: string[];
  expires_at: string | null;
  last_used_at: string | null;
  last_used_ip: string | null;
  created_at: string;
  /** 禁用后立即失效，可重新启用。 */
  disabled: boolean;
}

export interface TokenCreateInput {
  name: string;
  scopes: RpcScope[];
  allowed_dirs: string[];
  expires_at: string | null;
}

export interface TokenSecretResult {
  token: ApiToken;
  /** 明文 token，只在创建 / 轮换的响应中出现一次。 */
  secret: string;
}

export interface AuditEntry {
  id: string;
  at: string;
  kind: 'rpc' | 'token' | 'auth';
  outcome: 'ok' | 'denied' | 'error';
  method: string;
  token_name: string | null;
  ip: string;
  note?: string;
}

export interface TokensPayload {
  tokens: ApiToken[];
  activity: AuditEntry[];
}

// ── 任务操作 ────────────────────────────────────────────────────────────────

export interface AddTaskOptions {
  /** KiB/s；0 / 未填 = 不限。 */
  max_download_limit?: number;
  split?: number;
  max_connection_per_server?: number;
  user_agent?: string;
}

export interface AddUriOutcome {
  input: string;
  ok: boolean;
  gid?: string;
  task?: Task;
  error?: { code: string; message: string };
}

export interface AddTorrentOutcome {
  file_name: string;
  ok: boolean;
  gid?: string;
  task?: Task;
  error?: { code: string; message: string };
}

export type BulkAction = 'pause' | 'unpause' | 'retry' | 'remove' | 'delete';

export interface BulkOutcome {
  gid: string;
  ok: boolean;
  message?: string;
}

// ── 实时事件 ────────────────────────────────────────────────────────────────

export type ConnectionState = 'connected' | 'disconnected' | 'reconnecting';

export type HubEvent =
  | { type: 'snapshot'; snapshot: Snapshot }
  | { type: 'delta'; upsert?: Task[]; remove?: string[]; engine?: EngineInfo }
  | { type: 'connection'; state: ConnectionState };

export interface ApiErrorBody {
  error: { code: string; message: string; fields?: Record<string, string> };
}

/** 仅 mock 实现提供的原型演示能力；真实接入时不存在。 */
export type DemoScenario = 'normal' | 'disconnected' | 'engine_restarting' | 'engine_failed' | 'no_dirs';
export interface MockDevTools {
  getScenario(): DemoScenario;
  setScenario(scenario: DemoScenario): Promise<void>;
  simulateSnapshotFailure(): void;
  clearTasks(): Promise<void>;
  restoreSeed(): Promise<void>;
  resetSetup(): Promise<void>;
  getSeedRefreshToken(): string | null;
}
