import { t as tr } from '@/i18n';
import { ApiError } from '@/services/contract';
import type { ModlApi } from '@/services/contract';
import { signedRequestHeaders } from './signing';
import type {
  AdminInfo, AddTaskOptions, AddTorrentOutcome, AddUriOutcome, ApiToken, AppSettings, AuthTokens, BulkAction,
  BulkOutcome, ClearDiagnosticsLogsResult, DebugLogLevel, DiagnosticsBundleDownload, DiagnosticsInfo,
  DiagnosticsLogsPayload, EngineInfo, HubEvent, LocalFilesResult, RpcScope, SetupStatus, SettingsPayload, Snapshot, SystemInfo,
  Task, TaskFileContext, TaskMetaRecheckResult, TokenCreateInput, TokenSecretResult, TokensPayload,
} from '@/types/api';

/**
 * 真实后端适配器（S1 接入用）。默认应用跑在 mock 模式；把 localStorage['modl.apiMode'] 设为 'http'
 * 或设置 window.__MODL_API_MODE__ = 'http' 即切换到同源 /api（开发时 webpack-dev-server 代理到 16800）。
 * 只使用 docs/design-v0.3.md 的端点；不存在任何未鉴权健康检查。
 */
export function createHttpApi(): ModlApi {
  let accessToken: string | null = null;
  let refreshHandler: (() => Promise<boolean>) | null = null;

  interface ApiEnvelope { errno: number; data: unknown; msg: string; time: number; }
  function isEnvelope(value: unknown): value is ApiEnvelope {
    if (!value || typeof value !== 'object') return false;
    const object = value as Record<string, unknown>;
    return object.errno !== undefined && 'data' in object && object.msg !== undefined && object.time !== undefined;
  }

  /// Errors travel as `envelope.data.error`; public routes still return the legacy `{ error }`.
  function errorFromPayload(value: unknown): { code?: string; message?: string; fields?: Record<string, string> } | undefined {
    if (!value || typeof value !== 'object') return undefined;
    if (isEnvelope(value)) {
      const data = value.data as { error?: { code?: string; message?: string; fields?: Record<string, string> } } | null;
      return data && typeof data === 'object' ? data.error : undefined;
    }
    return (value as { error?: { code?: string; message?: string; fields?: Record<string, string> } }).error;
  }

  function unwrapEnvelope<T>(value: unknown): T {
    return (isEnvelope(value) ? value.data : value) as T;
  }

  interface RequestOptions {
    body?: unknown;
    form?: FormData;
    query?: Record<string, string | number | boolean | undefined>;
    noRetry?: boolean;
  }

  function buildUrl(path: string, query?: RequestOptions['query']): string {
    const params = new URLSearchParams();
    if (query) {
      for (const [key, value] of Object.entries(query)) {
        if (value !== undefined) params.set(key, String(value));
      }
    }
    const qs = params.toString();
    return qs ? `${path}?${qs}` : path;
  }

  async function toApiError(res: Response): Promise<ApiError> {
    let code = `http_${res.status}`;
    let message = res.status >= 500 ? tr('服务暂时不可用，请稍后重试。') : tr('请求失败，请稍后重试。');
    let fields: Record<string, string> | undefined;
    try {
      const error = errorFromPayload(await res.json());
      if (error) {
        code = error.code ?? code;
        message = error.message ?? message;
        fields = error.fields;
      }
    } catch { /* 非 JSON 响应 */ }
    return new ApiError(res.status, code, message, fields);
  }

  async function raw<T>(method: string, path: string, options: RequestOptions = {}): Promise<T> {
    const headers: Record<string, string> = { Accept: 'application/json' };
    let body: BodyInit | undefined;
    let signBody: string | null = '';
    if (options.form) { body = options.form; signBody = null; }
    else if (options.body !== undefined) {
      headers['Content-Type'] = 'application/json';
      const serialized = JSON.stringify(options.body);
      body = serialized;
      signBody = serialized;
    }
    const url = buildUrl(path, options.query);
    if (accessToken) {
      const queryAt = url.indexOf('?');
      const signPath = queryAt >= 0 ? url.slice(0, queryAt) : url;
      const signQuery = queryAt >= 0 ? url.slice(queryAt + 1) : '';
      try {
        Object.assign(headers, await signedRequestHeaders(accessToken, method, signPath, signQuery, signBody));
      } catch {
        throw new ApiError(0, 'sign_unavailable', tr('安全校验脚本加载失败，请刷新页面后重试。'));
      }
      headers.Authorization = `Bearer ${accessToken}`;
    }
    let res: Response;
    try {
      res = await fetch(url, { method, headers, body, credentials: 'omit' });
    } catch {
      throw new ApiError(0, 'network_error', tr('与 NAS 的连接已断开，请检查网络后重试。'));
    }
    if (res.status === 401 && !options.noRetry && refreshHandler) {
      const probe = await res.clone().json().catch(() => null);
      if (errorFromPayload(probe)?.code === 'token_expired') {
        const refreshed = await refreshHandler();
        if (refreshed) return raw<T>(method, path, { ...options, noRetry: true });
      }
    }
    if (!res.ok) throw await toApiError(res);
    if (res.status === 204) return undefined as T;
    const text = await res.text();
    if (!text) return undefined as T;
    const ct = res.headers.get('content-type') ?? '';
    if (ct.includes('application/json')) return unwrapEnvelope<T>(JSON.parse(text));
    try { return unwrapEnvelope<T>(JSON.parse(text)); } catch { return text as unknown as T; }
  }

  function normalizeList<T>(data: T[] | { results: T[] }, key = 'results'): T[] {
    if (Array.isArray(data)) return data;
    const value = (data as Record<string, unknown>)[key];
    return Array.isArray(value) ? (value as T[]) : [];
  }

  /** 下载二进制附件（诊断包）：带 Bearer，401 token_expired 时单次刷新后重试；令牌不进入 URL。 */
  interface DownloadResult { blob: Blob; filename: string; contentType: string; }
  async function rawDownload(path: string): Promise<DownloadResult> {
    let refreshed = false;
    for (;;) {
      const headers: Record<string, string> = { Accept: 'application/zip, application/octet-stream;q=0.9, */*;q=0.5' };
      if (accessToken) {
        try {
          Object.assign(headers, await signedRequestHeaders(accessToken, 'GET', path, '', ''));
        } catch {
          throw new ApiError(0, 'sign_unavailable', tr('安全校验脚本加载失败，请刷新页面后重试。'));
        }
        headers.Authorization = `Bearer ${accessToken}`;
      }
      let res: Response;
      try {
        res = await fetch(path, { method: 'GET', headers, credentials: 'omit', cache: 'no-store' });
      } catch {
        throw new ApiError(0, 'network_error', tr('与 NAS 的连接已断开，请检查网络后重试。'));
      }
      if (res.status === 401 && !refreshed && refreshHandler) {
        const probe = await res.clone().json().catch(() => null);
        if (errorFromPayload(probe)?.code === 'token_expired') {
          refreshed = true;
          if (await refreshHandler()) continue;
        }
      }
      if (!res.ok) throw await toApiError(res);
      const disposition = res.headers.get('content-disposition') ?? '';
      const match = /filename="?([^";]+)"?/i.exec(disposition);
      let filename = match?.[1]?.trim() ?? '';
      if (!filename) {
        const stamp = new Date().toISOString().replace(/[-:]/g, '').replace(/\..+$/, '').replace('T', '-');
        filename = `modl-diagnostics-${stamp}.zip`;
      }
      return { blob: await res.blob(), filename, contentType: res.headers.get('content-type') ?? 'application/zip' };
    }
  }

  function normalizeSnapshot(data: unknown): Snapshot {
    const d = (data ?? {}) as { tasks?: Task[]; engine?: EngineInfo | null };
    return { tasks: Array.isArray(d.tasks) ? d.tasks : [], engine: d.engine ?? null };
  }

  // ── SSE：fetch 流式读取（原生 EventSource 不能带 Authorization，也绝不把 JWT 放 URL） ──
  function subscribe(listener: (event: HubEvent) => void): () => void {
    let stopped = false;
    let attempt = 0;
    let generation = 0;
    let controller: AbortController | null = null;
    let retryTimer: ReturnType<typeof setTimeout> | null = null;
    let authTimer: ReturnType<typeof setInterval> | null = null;

    const stopAuthTimer = (): void => {
      if (authTimer != null) { clearInterval(authTimer); authTimer = null; }
    };

    const scheduleRetry = (generationAtStart: number): void => {
      if (stopped || generationAtStart !== generation) return;
      stopAuthTimer();
      listener({ type: 'connection', state: 'disconnected' });
      const delay = Math.min(15000, 1000 * 2 ** Math.min(attempt, 4));
      attempt += 1;
      retryTimer = setTimeout(() => { void connect(); }, delay);
    };

    /** Periodically revalidate an already-open SSE stream. The 401 refresh path only runs at connect time. */
    const recheckAuth = async (generationAtStart: number): Promise<void> => {
      if (stopped || generationAtStart !== generation) return;
      try {
        await raw<AdminInfo>('GET', '/api/auth/me');
      } catch (error) {
        if (stopped || generationAtStart !== generation) return;
        if (!(error instanceof ApiError) || error.status !== 401) return;
        const refreshed = refreshHandler ? await refreshHandler().catch(() => false) : false;
        if (stopped || generationAtStart !== generation) return;
        if (refreshed) return;
        // Session revoked/password changed: fence this stream so its stale frames cannot be applied.
        generation += 1;
        stopAuthTimer();
        controller?.abort();
        listener({ type: 'connection', state: 'disconnected' });
      }
    };

    const handleFrame = (frame: string): void => {
      let eventName = 'message';
      const dataLines: string[] = [];
      for (const line of frame.split(/\r?\n/)) {
        if (line.startsWith('event:')) eventName = line.slice(6).trim();
        else if (line.startsWith('data:')) dataLines.push(line.slice(5).trimStart());
      }
      if (!dataLines.length) return;
      let payload: unknown;
      try { payload = JSON.parse(dataLines.join('\n')); } catch { return; }
      if (eventName === 'snapshot') {
        listener({ type: 'snapshot', snapshot: normalizeSnapshot(payload) });
      } else if (eventName === 'delta') {
        const d = payload as { upsert?: Task[]; remove?: string[]; engine?: EngineInfo; stats?: unknown };
        listener({ type: 'delta', upsert: d.upsert, remove: d.remove, engine: d.engine });
      }
    };

    const connect = async (): Promise<void> => {
      if (stopped) return;
      stopAuthTimer();
      const generationAtStart = ++generation;
      controller = new AbortController();
      const headers: Record<string, string> = { Accept: 'text/event-stream' };
      try {
        if (accessToken) {
          Object.assign(headers, await signedRequestHeaders(accessToken, 'GET', '/api/events', '', ''));
          headers.Authorization = `Bearer ${accessToken}`;
        }
        const res = await fetch('/api/events', { headers, signal: controller.signal, credentials: 'omit', cache: 'no-store' });
        if (stopped || generationAtStart !== generation) return;
        if (res.status === 401 && refreshHandler) {
          const refreshed = await refreshHandler();
          if (refreshed) { if (!stopped && generationAtStart === generation) void connect(); return; }
        }
        if (!res.ok || !res.body) throw new Error(`SSE ${res.status}`);
        if (stopped || generationAtStart !== generation) return;
        attempt = 0;
        listener({ type: 'connection', state: 'connected' });
        authTimer = setInterval(() => { void recheckAuth(generationAtStart); }, 15000);
        const reader = res.body.getReader();
        const decoder = new TextDecoder('utf-8');
        let buffer = '';
        // eslint-disable-next-line no-constant-condition
        while (true) {
          const { value, done } = await reader.read();
          if (done) break;
          if (stopped || generationAtStart !== generation) return;
          buffer += decoder.decode(value, { stream: true });
          let sep = buffer.search(/\r?\n\r?\n/);
          while (sep >= 0) {
            const frame = buffer.slice(0, sep);
            buffer = buffer.slice(sep + (buffer[sep] === '\r' ? 4 : 2));
            handleFrame(frame);
            sep = buffer.search(/\r?\n\r?\n/);
          }
        }
        stopAuthTimer();
        if (!stopped) scheduleRetry(generationAtStart);
      } catch {
        stopAuthTimer();
        if (!stopped) scheduleRetry(generationAtStart);
      }
    };

    void connect();
    return () => {
      stopped = true;
      generation += 1;
      stopAuthTimer();
      if (retryTimer != null) clearTimeout(retryTimer);
      controller?.abort();
    };
  }

  return {
    kind: 'http',
    setAccessToken(token) { accessToken = token; },
    setRefreshHandler(handler) { refreshHandler = handler; },

    async getSetupStatus(): Promise<SetupStatus> {
      return raw<SetupStatus>('GET', '/api/setup');
    },
    async setup(password: string): Promise<void> {
      await raw<{ ok: boolean }>('POST', '/api/setup', { body: { password } });
    },
    async login(password: string): Promise<AuthTokens> {
      return raw<AuthTokens>('POST', '/api/auth/login', { body: { password } });
    },
    async refresh(refreshToken: string): Promise<AuthTokens> {
      return raw<AuthTokens>('POST', '/api/auth/refresh', { body: { refresh_token: refreshToken } });
    },
    async logout(): Promise<void> {
      await raw<{ ok: boolean }>('POST', '/api/auth/logout', { body: {} });
    },
    async me(): Promise<AdminInfo> {
      return raw<AdminInfo>('GET', '/api/auth/me');
    },

    async getSystem(): Promise<SystemInfo> {
      return raw<SystemInfo>('GET', '/api/system');
    },
    async getSnapshot(): Promise<Snapshot> {
      return normalizeSnapshot(await raw<unknown>('GET', '/api/snapshot'));
    },
    async getTask(gid: string): Promise<Task> {
      return raw<Task>('GET', `/api/tasks/${encodeURIComponent(gid)}`);
    },
    async getTaskFileContext(gid: string): Promise<TaskFileContext> {
      return raw<TaskFileContext>('GET', `/api/tasks/${encodeURIComponent(gid)}/file-context`);
    },
    async recheckTaskMeta(input: { from?: string; to?: string }): Promise<TaskMetaRecheckResult> {
      return raw<TaskMetaRecheckResult>('GET', '/api/task-meta/recheck', { query: { from: input.from, to: input.to } });
    },
    async scanLocalFiles(dir: string): Promise<LocalFilesResult> {
      return raw<LocalFilesResult>('GET', '/api/local-files', { query: { dir } });
    },
    async addUris(input: { urls: string[]; dir?: string; options?: AddTaskOptions }): Promise<AddUriOutcome[]> {
      const data = await raw<AddUriOutcome[] | { results: AddUriOutcome[] }>('POST', '/api/tasks/uri', {
        body: { urls: input.urls, dir: input.dir, options: input.options },
      });
      return normalizeList<AddUriOutcome>(data);
    },
    async addTorrent(input: { file: File; dir?: string; options?: AddTaskOptions }): Promise<AddTorrentOutcome> {
      const form = new FormData();
      form.append('file', input.file, input.file.name);
      if (input.dir) form.append('dir', input.dir);
      if (input.options) form.append('options', JSON.stringify(input.options));
      return raw<AddTorrentOutcome>('POST', '/api/tasks/torrent', { form });
    },
    async pauseTask(gid: string): Promise<void> {
      await raw<{ ok: boolean }>('POST', `/api/tasks/${encodeURIComponent(gid)}/pause`, { body: {} });
    },
    async unpauseTask(gid: string): Promise<void> {
      await raw<{ ok: boolean }>('POST', `/api/tasks/${encodeURIComponent(gid)}/unpause`, { body: {} });
    },
    async retryTask(gid: string): Promise<void> {
      await raw<{ ok: boolean }>('POST', `/api/tasks/${encodeURIComponent(gid)}/retry`, { body: {} });
    },
    async confirmTask(gid: string, fileIndexes?: number[]): Promise<void> {
      await raw<{ ok: boolean }>('POST', `/api/tasks/${encodeURIComponent(gid)}/confirm`, {
        body: fileIndexes === undefined ? {} : { fileIndexes },
      });
    },
    async removeTask(gid: string, deleteFiles: boolean): Promise<void> {
      await raw<{ ok: boolean }>('DELETE', `/api/tasks/${encodeURIComponent(gid)}`, { query: { deleteFiles } });
    },
    async bulk(action: BulkAction, gids: string[], deleteFiles = false): Promise<BulkOutcome[]> {
      const data = await raw<BulkOutcome[] | { results: BulkOutcome[] }>('POST', '/api/tasks/bulk', {
        body: { action, gids, deleteFiles },
      });
      return normalizeList<BulkOutcome>(data);
    },
    subscribe,

    async getSettings(): Promise<SettingsPayload> {
      return raw<SettingsPayload>('GET', '/api/settings');
    },
    async updateSettings(patch: Partial<AppSettings>): Promise<SettingsPayload> {
      return raw<SettingsPayload>('PATCH', '/api/settings', { body: patch });
    },
    async refreshAuthorizedDirs(): Promise<SettingsPayload> {
      return raw<SettingsPayload>('POST', '/api/settings/refresh-authorized-dirs', { body: {} });
    },

    async listTokens(): Promise<TokensPayload> {
      return raw<TokensPayload>('GET', '/api/tokens');
    },
    async createToken(input: TokenCreateInput): Promise<TokenSecretResult> {
      return raw<TokenSecretResult>('POST', '/api/tokens', { body: input });
    },
    async rotateToken(id: string): Promise<TokenSecretResult> {
      return raw<TokenSecretResult>('POST', `/api/tokens/${encodeURIComponent(id)}/rotate`, { body: {} });
    },
    async setTokenDisabled(id: string, disabled: boolean): Promise<ApiToken> {
      return raw<ApiToken>('PATCH', `/api/tokens/${encodeURIComponent(id)}`, { body: { disabled } });
    },
    async deleteToken(id: string): Promise<void> {
      await raw<void>('DELETE', `/api/tokens/${encodeURIComponent(id)}`);
    },

    async getDiagnosticsInfo(): Promise<DiagnosticsInfo> {
      return raw<DiagnosticsInfo>('GET', '/api/diagnostics/info');
    },
    async getDebugLogs(options?: { level?: DebugLogLevel | 'all'; limit?: number }): Promise<DiagnosticsLogsPayload> {
      const level = options?.level && options.level !== 'all' ? options.level : undefined;
      return raw<DiagnosticsLogsPayload>('GET', '/api/diagnostics/logs', { query: { level, limit: options?.limit } });
    },
    async clearDebugLogs(): Promise<ClearDiagnosticsLogsResult> {
      return raw<ClearDiagnosticsLogsResult>('DELETE', '/api/diagnostics/logs');
    },
    async downloadDiagnosticsBundle(): Promise<DiagnosticsBundleDownload> {
      return rawDownload('/api/diagnostics/bundle');
    },
  };
}

export type { RpcScope };
