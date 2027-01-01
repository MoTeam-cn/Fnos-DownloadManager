import type {
  AdminInfo, AddTaskOptions, AddTorrentOutcome, AddUriOutcome, ApiToken, AppSettings, AuditEntry, AuthTokens,
  BulkAction, BulkOutcome, ClearDiagnosticsLogsResult, DebugLogLevel, DiagnosticsBundleDownload, DiagnosticsInfo,
  DiagnosticsLogsPayload, EngineInfo, HubEvent, MockDevTools, SetupStatus, SettingsPayload, Snapshot,
  LocalFilesResult, SystemInfo, Task, TaskFileContext, TaskMetaRecheckResult, TokenCreateInput, TokenSecretResult, TokensPayload,
} from '@/types/api';

/** 统一的 API 错误：HTTP 状态 + 业务 code + 可直接展示的中文 message + 字段级错误。 */
export class ApiError extends Error {
  readonly status: number;
  readonly code: string;
  readonly fields?: Record<string, string>;

  constructor(status: number, code: string, message: string, fields?: Record<string, string>) {
    super(message);
    this.name = 'ApiError';
    this.status = status;
    this.code = code;
    this.fields = fields;
  }
}

export function isApiError(e: unknown): e is ApiError {
  return e instanceof ApiError || (!!e && typeof e === 'object' && (e as { name?: string }).name === 'ApiError');
}

/** 前端唯一依赖的服务接口。mock 与真实 HTTP 实现都满足它，Pinia 只依赖本接口。 */
export interface ModlApi {
  readonly kind: 'mock' | 'http';
  /** access JWT 只放内存，由 auth store 注入；真实实现每个请求带 Authorization: Bearer。 */
  setAccessToken(token: string | null): void;
  /** access 过期时由 auth store 提供的单飞刷新钩子；返回 true 表示可以重试原请求。 */
  setRefreshHandler(handler: (() => Promise<boolean>) | null): void;

  // setup / auth（除 setup/login/refresh 外都要 Bearer）
  getSetupStatus(): Promise<SetupStatus>;
  setup(password: string): Promise<void>;
  login(password: string): Promise<AuthTokens>;
  refresh(refreshToken: string): Promise<AuthTokens>;
  logout(): Promise<void>;
  me(): Promise<AdminInfo>;

  // 系统与任务
  getSystem(): Promise<SystemInfo>;
  getSnapshot(): Promise<Snapshot>;
  getTask(gid: string): Promise<Task>;
  /** 只读检查任务文件是否仍在磁盘上（用于「已完成」视图的本地文件状态与打开动作）。 */
  getTaskFileContext(gid: string): Promise<TaskFileContext>;
  /** 按任务创建时间范围（RFC 3339，省略为不限）复查 task_meta 记录，返回磁盘上已缺失的文件。 */
  recheckTaskMeta(input: { from?: string; to?: string }): Promise<TaskMetaRecheckResult>;
  /** 只读递归扫描授权目录下磁盘上实际存在的文件，返回可供 PikPakWeb 对比的清单。 */
  scanLocalFiles(dir: string): Promise<LocalFilesResult>;
  addUris(input: { urls: string[]; dir?: string; options?: AddTaskOptions }): Promise<AddUriOutcome[]>;
  addTorrent(input: { file: File; dir?: string; options?: AddTaskOptions }): Promise<AddTorrentOutcome>;
  pauseTask(gid: string): Promise<void>;
  unpauseTask(gid: string): Promise<void>;
  retryTask(gid: string): Promise<void>;
  /** 确认待确认磁链的文件选择（省略 fileIndexes = 全部文件）并开始下载。 */
  confirmTask(gid: string, fileIndexes?: number[]): Promise<void>;
  removeTask(gid: string, deleteFiles: boolean): Promise<void>;
  bulk(action: BulkAction, gids: string[], deleteFiles?: boolean): Promise<BulkOutcome[]>;
  /** 订阅 SSE 语义的实时事件；返回取消订阅函数。 */
  subscribe(listener: (event: HubEvent) => void): () => void;

  // 设置
  getSettings(): Promise<SettingsPayload>;
  updateSettings(patch: Partial<AppSettings>): Promise<SettingsPayload>;
  /** 从 fnOS 本地开放 API 重新读取共享授权目录并刷新服务端白名单。 */
  refreshAuthorizedDirs(): Promise<SettingsPayload>;

  // RPC 凭据
  listTokens(): Promise<TokensPayload>;
  createToken(input: TokenCreateInput): Promise<TokenSecretResult>;
  rotateToken(id: string): Promise<TokenSecretResult>;
  setTokenDisabled(id: string, disabled: boolean): Promise<ApiToken>;
  deleteToken(id: string): Promise<void>;

  // 诊断（Bearer 鉴权；诊断包走带 Authorization 的 fetch 下载，不把令牌放进 URL）
  getDiagnosticsInfo(): Promise<DiagnosticsInfo>;
  getDebugLogs(options?: { level?: DebugLogLevel | 'all'; limit?: number }): Promise<DiagnosticsLogsPayload>;
  clearDebugLogs(): Promise<ClearDiagnosticsLogsResult>;
  downloadDiagnosticsBundle(): Promise<DiagnosticsBundleDownload>;

  /** 只有 mock 实现提供；真实环境为 undefined。 */
  dev?: MockDevTools;
}

export type { AdminInfo, AuditEntry, EngineInfo, HubEvent, SystemInfo };
