import { t as tr } from '@/i18n';
import { ApiError } from '@/services/contract';
import type { ModlApi } from '@/services/contract';
import type {
  AdminInfo, AddTaskOptions, AddTorrentOutcome, AddUriOutcome, ApiToken, AppSettings, AuditEntry, AuthTokens, BulkAction,
  BulkOutcome, ClearDiagnosticsLogsResult, DebugLogEntry, DebugLogLevel, DebugLogStats, DemoScenario,
  DiagnosticsBundleDownload, DiagnosticsInfo, DiagnosticsLogsPayload, EngineInfo, HubEvent, MockDevTools, RpcScope,
  SetupStatus, SettingsPayload, Snapshot, SystemInfo, Task, TaskFile, TaskFileContext, TaskFileContextFile,
  LocalFilesResult, TaskFileContextReason, TaskFileContextStatus, TaskMetaRecheckMissingEntry, TaskMetaRecheckResult,
  TokenCreateInput, TokenSecretResult, TokensPayload,
} from '@/types/api';
import {
  AUTHORIZED_DIRS, DEFAULT_SETTINGS, MOCK_DB_VERSION, createSeedActivity, createSeedTasks, createSeedTokens, makeGid,
} from './data';
import { tokenStatus } from '@/utils/tokens';

const MB = 1024 * 1024;
const DAY = 86400000;
const MIN = 60000;
const HOUR = 3600000;

const LS_DB = 'modl.mock.db.v1';
const LS_AUTH = 'modl.mock.auth.v1';
const SEED_RT = 'mock_seed_rt_0001';

type Listener = (event: HubEvent) => void;

interface MockDb {
  version: number;
  tasks: Task[];
  tokens: ApiToken[];
  activity: AuditEntry[];
  settings: AppSettings;
  effective: AppSettings;
}

interface MockAuthState {
  needsSetup: boolean;
  /** 原型限定：仅 mock 保存管理员密码用于演示登录校验，真实实现只存 Argon2id 哈希。 */
  password: string | null;
  refreshTokens: string[];
  seedAvailable: boolean;
}

function sleep(ms: number): Promise<void> {
  return new Promise((resolve) => { setTimeout(resolve, ms); });
}

function clone<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T;
}

function nowIso(): string { return new Date().toISOString(); }

function readStorage<T>(key: string): T | null {
  try {
    const raw = window.localStorage.getItem(key);
    if (!raw) return null;
    return JSON.parse(raw) as T;
  } catch { return null; }
}

function writeStorage(key: string, value: unknown): void {
  try { window.localStorage.setItem(key, JSON.stringify(value)); } catch { /* 隐私模式 / 配额不足时忽略 */ }
}

function healthyEngine(): EngineInfo {
  return { name: 'aria2', version: '3.1.5', available: true, status: 'running', restarting: false, restartCount: 0, lastError: null };
}

function createSeedDebugLogs(): DebugLogEntry[] {
  const now = Date.now();
  const rows: Array<{ level: DebugLogLevel; target: string; message: string; repeat: number; ago: number }> = [
    { level: 'info', target: 'modl_server::engine', message: 'aria2 engine state engine_status=running engine_version=3.1.5', repeat: 1, ago: 41 * MIN },
    { level: 'info', target: 'modl_server::hub', message: 'SSE subscriber connected', repeat: 1, ago: 38 * MIN },
    { level: 'debug', target: 'modl_server::settings', message: 'getGlobalOption ok; effective settings refreshed', repeat: 3, ago: 25 * MIN },
    { level: 'warn', target: 'modl_server::engine', message: 'aria2 tellWaiting returned a task without metadata; retrying once', repeat: 2, ago: 12 * MIN },
    { level: 'info', target: 'modl_server::tasks', message: 'bulk pause completed ok=2 failed=0', repeat: 1, ago: 6 * MIN },
    { level: 'error', target: 'modl_server::rpc', message: 'RPC token rejected: scope read is not allowed for method aria2.changeGlobalOption (token_prefix=mdl_3f9a, path=/jsonrpc)', repeat: 1, ago: 2 * MIN },
  ];
  return rows.map((row, index) => {
    const at = new Date(now - row.ago).toISOString();
    return {
      seq: index + 1,
      at,
      first_at: row.repeat > 1 ? new Date(now - row.ago - 90_000).toISOString() : at,
      level: row.level,
      target: row.target,
      message: row.message,
      repeat_count: row.repeat,
    };
  }).reverse();
}

function seedDb(): MockDb {
  return {
    version: MOCK_DB_VERSION,
    tasks: createSeedTasks(),
    tokens: createSeedTokens(),
    activity: createSeedActivity(),
    settings: clone(DEFAULT_SETTINGS),
    effective: clone(DEFAULT_SETTINGS),
  };
}

function seedAuth(): MockAuthState {
  return { needsSetup: false, password: null, refreshTokens: [], seedAvailable: true };
}

function randomBytesBase64Url(length: number): string {
  const bytes = new Uint8Array(length);
  crypto.getRandomValues(bytes);
  let binary = '';
  for (const b of bytes) binary += String.fromCharCode(b);
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '');
}

function generateSecret(): string {
  return `mdl_${randomBytesBase64Url(32)}`;
}

function isSupportedUrl(raw: string): boolean {
  const url = raw.trim();
  if (/^magnet:\?/i.test(url)) return /[?&]xt=urn:/i.test(url);
  if (/^https?:\/\/[^\s/]+/i.test(url)) return true;
  if (/^ftp:\/\/[^\s/]+/i.test(url)) return true;
  return false;
}

function deriveNameFromUrl(url: string): string {
  try {
    const u = new URL(url);
    const segments = u.pathname.split('/').filter(Boolean);
    const last = segments.length ? decodeURIComponent(segments[segments.length - 1]) : '';
    if (last) return last;
    return u.hostname || tr('未命名任务');
  } catch {
    return tr('未命名任务');
  }
}

function hashString(input: string): number {
  let h = 2166136261;
  for (let i = 0; i < input.length; i += 1) {
    h ^= input.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return Math.abs(h >>> 0);
}

function deterministicSize(seed: string): number {
  const h = hashString(seed);
  const mb = 60 + (h % 2600);
  return Math.round(mb * MB);
}

function magnetMeta(url: string): { name: string; total: number } {
  try {
    const u = new URL(url);
    const dn = u.searchParams.get('dn');
    const xl = Number(u.searchParams.get('xl'));
    return {
      name: dn ? decodeURIComponent(dn) : '',
      total: Number.isFinite(xl) && xl > 0 ? xl : 0,
    };
  } catch {
    return { name: '', total: 0 };
  }
}

function magnetFiles(dir: string, name: string, total: number): TaskFile[] {
  const count = /录屏|合集|全集/.test(name) ? 4 : 1;
  const dot = name.lastIndexOf('.');
  const stem = dot > 0 ? name.slice(0, dot) : name;
  const ext = dot > 0 ? name.slice(dot) : '.mkv';
  const files: TaskFile[] = [];
  for (let i = 0; i < count; i += 1) {
    const fileName = count === 1 ? name : `${stem}.part${String(i + 1).padStart(2, '0')}${ext}`;
    const length = Math.floor(total / count);
    files.push({ index: i + 1, path: `${dir}/${fileName}`, name: fileName, length, completedLength: 0, selected: true });
  }
  return files;
}

function initialSpeed(task: Task): number {
  if (task.totalBytes > 0 && task.totalBytes < 60 * MB) return Math.round(0.6 * MB);
  const h = hashString(task.gid);
  return Math.round((3.2 + (h % 90) / 10) * MB);
}

export function createMockApi(): ModlApi & { dev: MockDevTools } {
  let db: MockDb = readStorage<MockDb>(LS_DB) ?? seedDb();
  if (!db || db.version !== MOCK_DB_VERSION || !Array.isArray(db.tasks) || !Array.isArray(db.tokens)) db = seedDb();
  let auth: MockAuthState = readStorage<MockAuthState>(LS_AUTH) ?? seedAuth();
  if (!auth || typeof auth.needsSetup !== 'boolean') auth = seedAuth();

  let engine: EngineInfo = healthyEngine();
  let scenario: DemoScenario = 'normal';
  let authorizedDirs: string[] = [...AUTHORIZED_DIRS];
  let failNextSnapshot = false;
  let accessToken: string | null = null;
  let refreshHandler: (() => Promise<boolean>) | null = null;
  let tokenSeq = 0;
  let tickTimer: ReturnType<typeof setInterval> | null = null;
  let restartTimer: ReturnType<typeof setTimeout> | null = null;
  let tickCount = 0;
  let lastTickAt = Date.now();
  const listeners = new Set<Listener>();
  const loginFailures: number[] = [];
  const startedAt = new Date().toISOString();
  let lastScenario: DemoScenario = 'normal';
  let mockLogs: DebugLogEntry[] = createSeedDebugLogs();
  let mockLogSeq = mockLogs.reduce((max, item) => Math.max(max, item.seq), 0);
  let mockLogDropped = 0;
  let mockLogTotal = mockLogs.reduce((sum, item) => sum + item.repeat_count, 0);

  function mockLogStats(): DebugLogStats {
    const counts: Record<string, number> = { error: 0, warn: 0, info: 0, debug: 0, trace: 0 };
    let approx = 0;
    for (const entry of mockLogs) {
      counts[entry.level] = (counts[entry.level] ?? 0) + 1;
      approx += entry.message.length + entry.target.length + 64;
    }
    return {
      capacity: 500, count: mockLogs.length, dropped: mockLogDropped, total_pushed: mockLogTotal,
      next_seq: mockLogSeq, approx_bytes: approx, counts_by_level: counts,
    };
  }

  function saveDb(): void { writeStorage(LS_DB, db); }
  function saveAuth(): void { writeStorage(LS_AUTH, auth); }
  function emit(event: HubEvent): void {
    for (const listener of [...listeners]) {
      try { listener(event); } catch (err) { console.error('[mock] listener error', err); }
    }
  }

  function makeSnapshot(): Snapshot {
    return { tasks: clone(db.tasks), engine: clone(engine), serverTime: new Date().toISOString() };
  }

  function signatures(): Map<string, string> {
    const map = new Map<string, string>();
    for (const t of db.tasks) map.set(t.gid, JSON.stringify(t));
    return map;
  }

  /** 执行一次变更，自动比较前后任务差异并发 delta。 */
  function withDelta<T>(fn: () => T, persist = true): T {
    const before = signatures();
    const result = fn();
    const after = signatures();
    const upsert: Task[] = [];
    const remove: string[] = [];
    for (const [gid, sig] of after) {
      if (before.get(gid) !== sig) {
        const t = db.tasks.find((x) => x.gid === gid);
        if (t) upsert.push(clone(t));
      }
    }
    for (const gid of before.keys()) if (!after.has(gid)) remove.push(gid);
    if (upsert.length || remove.length) {
      emit({ type: 'delta', upsert, ...(remove.length ? { remove } : {}) });
    }
    if (persist) saveDb();
    return result;
  }

  function findTask(gid: string): Task | undefined { return db.tasks.find((t) => t.gid === gid); }

  function nextQueuePosition(): number {
    const waiting = db.tasks.filter((t) => t.status === 'waiting');
    return waiting.reduce((max, t) => Math.max(max, t.queuePosition ?? 0), 0) + 1;
  }

  /** 按并发上限把 waiting 提升为 active，并重排 waiting 的队列序号（原地修改）。 */
  function reconcileQueue(): void {
    const max = Math.max(1, db.settings.max_concurrent);
    let activeCount = db.tasks.filter((t) => t.status === 'active').length;
    let guard = 0;
    while (activeCount < max && guard < 200) {
      guard += 1;
      const waiting = db.tasks
        .filter((t) => t.status === 'waiting')
        .sort((a, b) => (a.queuePosition ?? 9999) - (b.queuePosition ?? 9999));
      const next = waiting[0];
      if (!next) break;
      next.status = 'active';
      next.queuePosition = null;
      next.connections = 6;
      next.downloadSpeed = initialSpeed(next);
      next.etaSeconds = next.totalBytes > 0 ? Math.max(1, Math.round((next.totalBytes - next.completedBytes) / next.downloadSpeed)) : null;
      activeCount += 1;
    }
    const waitingLeft = db.tasks.filter((t) => t.status === 'waiting')
      .sort((a, b) => (a.queuePosition ?? 9999) - (b.queuePosition ?? 9999) || (a.addedAt ?? '').localeCompare(b.addedAt ?? ''));
    waitingLeft.forEach((t, i) => { t.queuePosition = i + 1; });
  }

  function tickInternal(now: number): void {
    const dt = Math.max(0.5, Math.min(3, (now - lastTickAt) / 1000));
    lastTickAt = now;
    tickCount += 1;
    for (const t of db.tasks) {
      if (t.status !== 'active') continue;
      if (t.metaPending) {
        if (t.metaReadyAt != null && now >= t.metaReadyAt) {
          const meta = magnetMeta(t.uris[0] ?? '');
          const name = meta.name || tr('磁力任务 {gid}', { gid: t.gid.slice(0, 6) });
          const total = meta.total || deterministicSize(`magnet:${t.gid}`);
          t.name = name;
          t.totalBytes = total;
          t.filesCount = /录屏|合集|全集/.test(name) ? 4 : 1;
          t.files = magnetFiles(t.dir, name, total);
          t.metaPending = false;
          delete t.metaReadyAt;
          // 磁链解析完成：先暂停并等待用户确认文件（对应 aria2 pause-metadata）。
          t.awaitingConfirmation = true;
          t.status = 'paused';
          t.connections = 0;
          t.downloadSpeed = 0;
          t.etaSeconds = null;
          t.queuePosition = null;
        }
        continue;
      }
      if (tickCount % 3 === 0) {
        const drift = 0.93 + Math.random() * 0.14;
        t.downloadSpeed = Math.max(200 * 1024, Math.round(t.downloadSpeed * drift));
      }
      t.completedBytes = Math.min(t.totalBytes, t.completedBytes + t.downloadSpeed * dt);
      if (t.totalBytes > 0 && t.completedBytes >= t.totalBytes) {
        t.completedBytes = t.totalBytes;
        t.status = 'complete';
        t.completedAt = new Date(now).toISOString();
        t.downloadSpeed = 0;
        t.etaSeconds = 0;
        t.connections = 0;
        t.queuePosition = null;
        for (const f of t.files) if (f.selected !== false) f.completedLength = f.length;
      } else {
        t.etaSeconds = t.downloadSpeed > 0 ? Math.max(1, Math.ceil((t.totalBytes - t.completedBytes) / t.downloadSpeed)) : null;
      }
    }
    reconcileQueue();
  }

  function startTimer(): void {
    if (tickTimer != null) return;
    lastTickAt = Date.now();
    tickTimer = setInterval(() => {
      if (scenario !== 'normal' && scenario !== 'no_dirs') return;
      try {
        withDelta(() => { tickInternal(Date.now()); }, tickCount % 3 === 0);
      } catch (err) { console.error('[mock] tick failed', err); }
    }, 1000);
  }

  function stopTimer(): void {
    if (tickTimer != null) { clearInterval(tickTimer); tickTimer = null; }
  }

  // ── 鉴权 ───────────────────────────────────────────────────────────────────
  function issueTokens(): AuthTokens {
    const now = Date.now();
    tokenSeq += 1;
    const access = `mock_at_${now.toString(36)}_${tokenSeq}_${randomBytesBase64Url(8)}`;
    const refresh = `mock_rt_${randomBytesBase64Url(24)}`;
    auth.refreshTokens = [...auth.refreshTokens.slice(-6), refresh];
    auth.seedAvailable = false;
    saveAuth();
    return {
      access_token: access,
      access_expires_at: new Date(now + 15 * MIN).toISOString(),
      refresh_token: refresh,
      refresh_expires_at: new Date(now + 30 * DAY).toISOString(),
    };
  }

  function validatePassword(password: string, min: number, max = 256): string | null {
    if (typeof password !== 'string' || password.length < min) return tr('密码至少需要 {min} 个字符。', { min });
    if (password.length > max) return tr('密码不能超过 {max} 个字符。', { max });
    return null;
  }

  const api: ModlApi & { dev: MockDevTools } = {
    kind: 'mock',

    setAccessToken(token) { accessToken = token; void refreshHandler; },
    setRefreshHandler(handler) { refreshHandler = handler; },

    async getSetupStatus(): Promise<SetupStatus> {
      await sleep(120);
      return { needsSetup: auth.needsSetup };
    },

    async setup(password: string): Promise<void> {
      await sleep(420);
      if (!auth.needsSetup) throw new ApiError(409, 'setup_already_completed', tr('管理员已初始化，请直接登录。'));
      const invalid = validatePassword(password, 8);
      if (invalid) throw new ApiError(422, 'validation_error', invalid, { password: invalid });
      auth = { needsSetup: false, password, refreshTokens: [], seedAvailable: false };
      saveAuth();
    },

    async login(password: string): Promise<AuthTokens> {
      await sleep(380);
      if (auth.needsSetup) throw new ApiError(409, 'setup_required', tr('请先完成管理员初始化。'));
      const now = Date.now();
      while (loginFailures.length && now - loginFailures[0] > 60_000) loginFailures.shift();
      if (loginFailures.length >= 5) {
        throw new ApiError(429, 'rate_limited', tr('尝试次数过多，请 1 分钟后再试。'));
      }
      const expected = auth.password;
      const ok = expected ? password === expected : password.length >= 4;
      if (!ok) {
        loginFailures.push(now);
        throw new ApiError(401, 'invalid_credentials', tr('密码不正确，请重新输入。'));
      }
      loginFailures.length = 0;
      return issueTokens();
    },

    async refresh(refreshToken: string): Promise<AuthTokens> {
      await sleep(80);
      if (refreshToken === SEED_RT && auth.seedAvailable && !auth.needsSetup) {
        return issueTokens();
      }
      if (!auth.refreshTokens.includes(refreshToken)) {
        throw new ApiError(401, 'invalid_token', tr('登录状态已失效，请重新登录。'));
      }
      auth.refreshTokens = auth.refreshTokens.filter((t) => t !== refreshToken);
      return issueTokens();
    },

    async logout(): Promise<void> {
      await sleep(120);
      auth.refreshTokens = [];
      auth.seedAvailable = false;
      saveAuth();
      accessToken = null;
      void refreshHandler;
    },

    async me(): Promise<AdminInfo> {
      await sleep(60);
      return {
        id: 1, username: 'admin', role: 'admin', auth_version: 1, session_id: 'mock-session-01',
        session_expires_at: new Date(Date.now() + 30 * DAY).toISOString(),
        created_at: new Date(Date.now() - 30 * DAY).toISOString(),
      };
    },

    // ── 系统与任务 ───────────────────────────────────────────────────────────
    async getSystem(): Promise<SystemInfo> {
      await sleep(90);
      return {
        version: '0.8.3',
        build: { sha: '9a3f1c2', date: '2026-12-30', profile: 'prototype', target: 'web-mock' },
        engine: clone(engine),
        started_at: startedAt,
        uptime_seconds: Math.floor((Date.now() - new Date(startedAt).getTime()) / 1000),
      };
    },

    // ── 诊断 ─────────────────────────────────────────────────────────────────
    async getDiagnosticsInfo(): Promise<DiagnosticsInfo> {
      await sleep(100);
      const system = await api.getSystem();
      return {
        system,
        logs: {
          stats: mockLogStats(),
          files: [
            { name: 'modl.log', size_bytes: 184_320, modified_at: new Date(Date.now() - 45_000).toISOString(), tail_bytes: 184_320, included: true },
            { name: 'aria2.log', size_bytes: 51_200, modified_at: new Date(Date.now() - 3 * MIN).toISOString(), tail_bytes: 51_200, included: true },
          ],
          total_bytes: 235_520,
          file_count: 2,
        },
        bundle: { format: 'zip', max_bytes: 8 * 1024 * 1024, per_file_tail_bytes: 512 * 1024, max_log_files: 6, max_ring_entries: 500 },
        data_dir: '/vol1/1000/modl/data',
        db_size_bytes: 106_496,
        process: { pid: 20481, listen_port: 16800 },
      };
    },
    async getDebugLogs(options?: { level?: DebugLogLevel | 'all'; limit?: number }): Promise<DiagnosticsLogsPayload> {
      await sleep(80);
      const level = options?.level && options.level !== 'all' ? options.level : undefined;
      const limit = Math.max(1, Math.min(options?.limit ?? 200, 500));
      return {
        entries: clone(mockLogs.filter((entry) => !level || entry.level === level).slice(0, limit)),
        stats: mockLogStats(),
      };
    },
    async clearDebugLogs(): Promise<ClearDiagnosticsLogsResult> {
      await sleep(80);
      const cleared = mockLogs.length;
      mockLogs = [];
      mockLogSeq = 0;
      mockLogDropped = 0;
      mockLogTotal = 0;
      return { cleared, stats: mockLogStats() };
    },
    async downloadDiagnosticsBundle(): Promise<DiagnosticsBundleDownload> {
      await sleep(260);
      const system = await api.getSystem();
      const payload = {
        generated_at: new Date().toISOString(),
        app: 'MoDL',
        mode: 'mock',
        note: tr('Mock 诊断包：真实后端会返回脱敏后的 ZIP 压缩包（含日志末尾与已脱敏设置）。'),
        version: system.version,
        build: system.build,
        engine: system.engine,
        runtime: { started_at: system.started_at, uptime_seconds: system.uptime_seconds, listen_port: 16800 },
        state: { log_ring: mockLogStats(), data_dir: '/vol1/1000/modl/data' },
        logs: clone(mockLogs),
        settings: {
          default_dir: db.settings.default_dir, max_concurrent: db.settings.max_concurrent,
          global_download_limit: db.settings.global_download_limit, split: db.settings.split,
          max_connection_per_server: db.settings.max_connection_per_server, file_allocation: db.settings.file_allocation,
          listen_port: db.settings.listen_port, allowed_origins: db.settings.allowed_origins,
        },
      };
      const blob = new Blob([JSON.stringify(payload, null, 2)], { type: 'application/json;charset=utf-8' });
      const d = new Date();
      const p2 = (n: number): string => String(n).padStart(2, '0');
      const stamp = `${d.getFullYear()}${p2(d.getMonth() + 1)}${p2(d.getDate())}-${p2(d.getHours())}${p2(d.getMinutes())}${p2(d.getSeconds())}`;
      return { blob, filename: `modl-diagnostics-mock-${stamp}.json`, contentType: 'application/json' };
    },

    async getSnapshot(): Promise<Snapshot> {
      await sleep(failNextSnapshot ? 500 : 320);
      if (failNextSnapshot) {
        failNextSnapshot = false;
        throw new ApiError(503, 'snapshot_unavailable', tr('无法读取任务列表：下载引擎没有响应，请稍后重试。'));
      }
      return makeSnapshot();
    },

    async getTask(gid: string): Promise<Task> {
      await sleep(80);
      const t = findTask(gid);
      if (!t) throw new ApiError(404, 'task_not_found', tr('任务不存在或已被移除。'));
      return clone(t);
    },

    async getTaskFileContext(gid: string): Promise<TaskFileContext> {
      await sleep(90);
      const task = findTask(gid);
      if (!task) throw new ApiError(404, 'task_not_found', tr('任务不存在或已被移除。'));
      const checkedAt = new Date().toISOString();
      const unavailable = (reason: TaskFileContextReason): TaskFileContext => ({
        gid, status: 'unavailable', reason, taskStatus: task.status, dir: task.dir, dirExists: false,
        files: [], existingFiles: [], missingFiles: [], openFilePath: null, fileManagerPath: null, detailPaths: [], checkedAt,
      });
      if (task.status !== 'complete') return unavailable('task_not_complete');
      // 单文件 HTTP 任务在原型种子数据里没有 files[]，按 dir/name 还原真实任务文件路径。
      const sourceFiles = task.files.length
        ? task.files.map((file) => ({ index: file.index, name: file.name, path: file.path, length: file.length }))
        : task.name
          ? [{ index: 1, name: task.name, path: `${task.dir.replace(/[\\/]+$/, '')}/${task.name}`, length: task.totalBytes }]
          : [];
      if (!sourceFiles.length) return unavailable('no_files');
      const authorized = authorizedDirs.some((root) => {
        const clean = root.replace(/[\\/]+$/, '');
        return task.dir === clean || task.dir.startsWith(`${clean}/`);
      });
      if (!authorized) return unavailable('path_unauthorized');
      // 原型演示：用稳定哈希模拟少数已完成任务的文件被移动 / 删除，便于查看 partial / missing 状态。
      const seed = hashString(task.gid);
      const allMissing = seed % 29 === 0;
      const someMissing = !allMissing && sourceFiles.length > 1 && seed % 13 === 5;
      const files: TaskFileContextFile[] = sourceFiles.map((file, index) => {
        const exists = !allMissing && !(someMissing && index === sourceFiles.length - 1);
        return { index: file.index, name: file.name, path: file.path, exists, sizeBytes: exists ? file.length : null };
      });
      const existingFiles = files.filter((file) => file.exists).map((file) => file.path);
      const missingFiles = files.filter((file) => !file.exists).map((file) => file.path);
      const status: TaskFileContextStatus = missingFiles.length === 0 ? 'available' : existingFiles.length === 0 ? 'missing' : 'partial';
      const singleExists = files.length === 1 && files[0].exists;
      const openFilePath = singleExists ? files[0].path : null;
      const fileManagerPath = singleExists ? files[0].path : task.dir;
      const detailPaths = singleExists ? [files[0].path] : [task.dir];
      return {
        gid, status, reason: null, taskStatus: task.status, dir: task.dir, dirExists: true, files,
        existingFiles, missingFiles, openFilePath, fileManagerPath, detailPaths, checkedAt,
      };
    },

    async scanLocalFiles(dir: string): Promise<LocalFilesResult> {
      await sleep(100);
      const root = dir.replace(/\/+$/, '') || '/';
      const prefix = root === '/' ? '/' : root + '/';
      const files = db.tasks
        .filter((task) => task.status === 'complete' && task.dir && (task.dir === root || task.dir.startsWith(prefix)))
        .map((task) => {
          const name = task.name || ('task-' + task.gid + '.mp4');
          return { name, path: task.dir.replace(/\/+$/, '') + '/' + name, size: task.totalBytes || 0 };
        });
      return {
        checkedAt: new Date().toISOString(),
        root,
        files,
        total: files.length,
        truncated: false,
        skipped: { hidden: 0, system: 0, symlink: 0, unreadable: 0, depth: 0 },
      };
    },
    async recheckTaskMeta(input: { from?: string; to?: string }): Promise<TaskMetaRecheckResult> {
      await sleep(120);
      const fromMs = input.from ? Date.parse(input.from) : NaN;
      const toMs = input.to ? Date.parse(input.to) : NaN;
      const inRange = (iso: string | null): boolean => {
        if (!Number.isFinite(fromMs) && !Number.isFinite(toMs)) return true;
        const ts = iso ? Date.parse(iso) : NaN;
        if (!Number.isFinite(ts)) return false;
        if (Number.isFinite(fromMs) && ts < fromMs) return false;
        if (Number.isFinite(toMs) && ts > toMs) return false;
        return true;
      };
      const records = db.tasks.filter((task) => inRange(task.addedAt));
      const missingEntries: TaskMetaRecheckMissingEntry[] = [];
      let present = 0;
      let unchecked = 0;
      const reasons = new Map<string, number>();
      const bump = (code: string): void => { unchecked += 1; reasons.set(code, (reasons.get(code) ?? 0) + 1); };
      for (const task of records) {
        if (!task.dir) { bump('no_dir'); continue; }
        if (!task.name) { bump('no_filename'); continue; }
        // 原型演示：失败任务视为文件已不在磁盘；真实实现由后端读取文件系统。
        if (task.status !== 'error') { present += 1; continue; }
        const path = `${task.dir.replace(/[\\/]+$/, '')}/${task.name}`;
        missingEntries.push({ gid: task.gid, addedAt: task.addedAt ?? '', source: task.kind, dir: task.dir, name: task.name, path });
      }
      missingEntries.sort((a, b) => a.addedAt.localeCompare(b.addedAt) || a.gid.localeCompare(b.gid));
      return {
        checkedAt: new Date().toISOString(),
        from: input.from ?? null,
        to: input.to ?? null,
        total: records.length,
        present,
        missing: missingEntries.length,
        unchecked,
        missingEntries,
        uncheckedReasons: [...reasons.entries()].map(([code, count]) => ({ code, count })).sort((a, b) => b.count - a.count || a.code.localeCompare(b.code)),
      };
    },

    async addUris(input: { urls: string[]; dir?: string; options?: AddTaskOptions }): Promise<AddUriOutcome[]> {
      await sleep(420);
      return withDelta(() => {
        const now = Date.now();
        const dir = input.dir || db.settings.default_dir;
        const outcomes: AddUriOutcome[] = [];
        for (const raw of input.urls) {
          const url = raw.trim();
          if (!isSupportedUrl(url)) {
            outcomes.push({ input: raw, ok: false, error: { code: 'unsupported_url', message: tr('不支持的链接：请使用 http(s)://、ftp:// 或 magnet: 链接。') } });
            continue;
          }
          if (/fail|404/i.test(url)) {
            outcomes.push({ input: raw, ok: false, error: { code: 'add_failed', message: tr('连接下载源超时，请检查链接后重试。') } });
            continue;
          }
          const gid = makeGid(`add:${url}:${now}:${Math.random()}`);
          const isMagnet = /^magnet:/i.test(url);
          const task: Task = {
            gid,
            name: isMagnet ? '' : deriveNameFromUrl(url),
            kind: isMagnet ? 'magnet' : /^ftp:/i.test(url) ? 'ftp' : 'http',
            status: 'waiting',
            totalBytes: isMagnet ? 0 : deterministicSize(url),
            completedBytes: 0, downloadSpeed: 0, uploadSpeed: 0, etaSeconds: null, connections: 0,
            dir, errorCode: null, error: null, filesCount: isMagnet ? 0 : 1, files: [],
            queuePosition: nextQueuePosition(), addedAt: new Date(now).toISOString(), uris: [url],
            ...(isMagnet ? { metaPending: true, metaReadyAt: now + 6500 + (hashString(url) % 5000) } : {}),
          };
          db.tasks.push(task);
          outcomes.push({ input: raw, ok: true, gid, task: clone(task) });
        }
        reconcileQueue();
        return outcomes;
      });
    },

    async addTorrent(input: { file: File; dir?: string; options?: AddTaskOptions }): Promise<AddTorrentOutcome> {
      await sleep(520);
      const fileName = input.file?.name ?? tr('未命名.torrent');
      if (!/\.torrent$/i.test(fileName)) {
        return { file_name: fileName, ok: false, error: { code: 'invalid_torrent', message: tr('只能上传 .torrent 文件。') } };
      }
      if (input.file.size > 2 * MB) {
        return { file_name: fileName, ok: false, error: { code: 'torrent_too_large', message: tr('种子文件超过 2 MB 上限。') } };
      }
      if (/fail/i.test(fileName) || input.file.size === 0) {
        return { file_name: fileName, ok: false, error: { code: 'invalid_torrent', message: tr('种子文件解析失败：不是有效的 bencoded 数据。') } };
      }
      return withDelta(() => {
        const now = Date.now();
        const dir = input.dir || db.settings.default_dir;
        const baseName = fileName.replace(/\.torrent$/i, '').replace(/[_]+/g, ' ').trim() || tr('未命名种子任务');
        const gid = makeGid(`torrent:${fileName}:${now}:${Math.random()}`);
        const total = deterministicSize(`torrent:${fileName}`);
        const count = 2 + (hashString(fileName) % 3);
        const files: TaskFile[] = [];
        for (let i = 0; i < count; i += 1) {
          const name = `${baseName}.part${String(i + 1).padStart(2, '0')}.mkv`;
          files.push({ index: i, path: `${dir}/${name}`, name, length: Math.floor(total / count), completedLength: 0 });
        }
        const task: Task = {
          gid, name: baseName, kind: 'torrent', status: 'waiting', totalBytes: total, completedBytes: 0,
          downloadSpeed: 0, uploadSpeed: 0, etaSeconds: null, connections: 0, dir, errorCode: null, error: null,
          filesCount: count, files, queuePosition: nextQueuePosition(), addedAt: new Date(now).toISOString(), uris: [],
        };
        db.tasks.push(task);
        reconcileQueue();
        return { file_name: fileName, ok: true, gid, task: clone(task) };
      });
    },

    async pauseTask(gid: string): Promise<void> { await sleep(160); applySingle('pause', gid); },
    async unpauseTask(gid: string): Promise<void> { await sleep(160); applySingle('unpause', gid); },
    async retryTask(gid: string): Promise<void> { await sleep(180); applySingle('retry', gid); },
    async confirmTask(gid: string, fileIndexes?: number[]): Promise<void> {
      await sleep(260);
      withDelta(() => {
        const task = findTask(gid);
        if (!task) throw new ApiError(404, 'task_not_found', tr('任务不存在或已被移除。'));
        if (!task.awaitingConfirmation) throw new ApiError(409, 'task_not_awaiting_confirmation', tr('该任务不需要确认文件（可能已经确认过）。'));
        const available = task.files.map((f) => f.index);
        if (!available.length) throw new ApiError(409, 'task_state_conflict', tr('磁链元数据尚未解析完成，请稍后再确认文件。'));
        let selected = available;
        if (fileIndexes !== undefined) {
          if (!fileIndexes.length) {
            throw new ApiError(422, 'validation_error', tr('请求校验失败'), { fileIndexes: tr('至少选择一个要下载的文件。') });
          }
          const wanted = new Set(fileIndexes);
          if ([...wanted].some((index) => !available.includes(index))) {
            throw new ApiError(422, 'validation_error', tr('请求校验失败'), { fileIndexes: tr('所选文件不存在，请刷新任务后重试。') });
          }
          selected = available.filter((index) => wanted.has(index));
        }
        const chosen = new Set(selected);
        for (const f of task.files) f.selected = chosen.has(f.index);
        task.awaitingConfirmation = false;
        task.totalBytes = task.files.filter((f) => chosen.has(f.index)).reduce((sum, f) => sum + f.length, 0);
        task.completedBytes = 0;
        task.status = 'active';
        task.connections = 6;
        task.downloadSpeed = initialSpeed(task);
        task.etaSeconds = task.totalBytes > 0 ? Math.max(1, Math.round(task.totalBytes / task.downloadSpeed)) : null;
        task.queuePosition = null;
        reconcileQueue();
      });
    },
    async removeTask(gid: string, deleteFiles: boolean): Promise<void> {
      await sleep(240);
      applySingle(deleteFiles ? 'delete' : 'remove', gid);
    },

    async bulk(action: BulkAction, gids: string[], deleteFiles = false): Promise<BulkOutcome[]> {
      await sleep(300 + Math.min(500, gids.length * 30));
      return withDelta(() => {
        const outcomes: BulkOutcome[] = [];
        for (const gid of gids) {
          if (action === 'delete') {
            if (findTask(gid)) {
              db.tasks = db.tasks.filter((t) => t.gid !== gid);
              outcomes.push({ gid, ok: true, message: tr('已删除任务和文件') });
            } else {
              outcomes.push({ gid, ok: false, message: tr('任务不存在或已被移除') });
            }
          } else {
            outcomes.push(bulkOne(action, gid));
          }
        }
        reconcileQueue();
        void deleteFiles;
        return outcomes;
      });
    },

    subscribe(listener: Listener): () => void {
      listeners.add(listener);
      startTimer();
      return () => {
        listeners.delete(listener);
        if (listeners.size === 0) stopTimer();
      };
    },

    // ── 设置 ────────────────────────────────────────────────────────────────
    async getSettings(): Promise<SettingsPayload> {
      await sleep(160);
      return settingsPayload();
    },

    async refreshAuthorizedDirs(): Promise<SettingsPayload> {
      await sleep(220);
      return settingsPayload();
    },

    async updateSettings(patch: Partial<AppSettings>): Promise<SettingsPayload> {
      await sleep(480);
      return withDelta(() => {
        const next: AppSettings = { ...db.settings, ...patch, allowed_origins: [...(patch.allowed_origins ?? db.settings.allowed_origins)] };
        const fields: Record<string, string> = {};
        if ('max_concurrent' in patch && (!Number.isInteger(next.max_concurrent) || next.max_concurrent < 1 || next.max_concurrent > 5)) {
          fields.max_concurrent = tr('并发下载数需为 1–5 的整数。');
        }
        if ('global_download_limit' in patch && (!Number.isFinite(next.global_download_limit) || next.global_download_limit < 0)) {
          fields.global_download_limit = tr('全局限速不能为负数。');
        }
        if ('split' in patch && (!Number.isInteger(next.split) || next.split < 1 || next.split > 16)) fields.split = tr('单任务连接数需为 1–16 的整数。');
        if ('max_connection_per_server' in patch && (!Number.isInteger(next.max_connection_per_server) || next.max_connection_per_server < 1 || next.max_connection_per_server > 16)) {
          fields.max_connection_per_server = tr('每服务器连接数需为 1–16 的整数。');
        }
        if ('listen_port' in patch) {
          if (!Number.isInteger(next.listen_port) || next.listen_port < 1024 || next.listen_port > 65535) {
            fields.listen_port = tr('监听端口需在 1024–65535 之间。');
          } else if (next.listen_port === 16801 && next.listen_port !== db.effective.listen_port) {
            throw new ApiError(409, 'port_in_use', tr('端口 16801 已被占用，请换一个端口。'), { listen_port: tr('端口 16801 已被占用，请换一个端口。') });
          }
        }
        if ('file_allocation' in patch && next.file_allocation !== 'falloc' && next.file_allocation !== 'none') {
          fields.file_allocation = tr('文件预分配方式仅支持 falloc（预占空间）或 none（边下边占）。');
        }
        if ('default_dir' in patch && next.default_dir !== '' && !authorizedDirs.includes(next.default_dir)) {
          fields.default_dir = tr('只能选择 fnOS 已授权的目录。');
        }
        if ('allowed_origins' in patch) {
          for (const origin of next.allowed_origins) {
            let ok = false;
            try {
              const u = new URL(origin);
              ok = (u.protocol === 'http:' || u.protocol === 'https:') && u.origin === origin.replace(/\/$/, '');
            } catch { ok = false; }
            if (!ok) { fields.allowed_origins = tr('来源格式不正确：{origin}。请填写完整的 http(s)://主机[:端口]。', { origin }); break; }
          }
        }
        if (Object.keys(fields).length) {
          throw new ApiError(422, 'validation_error', Object.values(fields)[0] ?? tr('设置校验失败。'), fields);
        }
        db.settings = next;
        const nextEffective: AppSettings = { ...db.effective };
        (Object.keys(patch) as (keyof AppSettings)[]).forEach((key) => {
          if (key === 'listen_port') return;
          if (key === 'allowed_origins') nextEffective.allowed_origins = [...next.allowed_origins];
          else (nextEffective as unknown as Record<string, unknown>)[key] = next[key];
        });
        if (next.listen_port === db.effective.listen_port) nextEffective.listen_port = next.listen_port;
        db.effective = nextEffective;
        reconcileQueue();
        return settingsPayload();
      });
    },

    // ── RPC 凭据 ────────────────────────────────────────────────────────────
    async listTokens(): Promise<TokensPayload> {
      await sleep(240);
      return { tokens: clone(db.tokens), activity: clone(db.activity) };
    },

    async createToken(input: TokenCreateInput): Promise<TokenSecretResult> {
      await sleep(460);
      const fields: Record<string, string> = {};
      const name = input.name.trim();
      if (!name) fields.name = tr('请输入凭据名称。');
      else if (name.length > 40) fields.name = tr('名称不能超过 40 个字符。');
      const validScopes: RpcScope[] = ['read', 'add', 'control', 'manage'];
      const scopes = validScopes.filter((s) => input.scopes.includes(s));
      if (!scopes.length) fields.scopes = tr('至少选择一个权限范围。');
      const dirs = input.allowed_dirs.filter((d) => authorizedDirs.includes(d));
      if (!dirs.length) fields.allowed_dirs = tr('至少选择一个允许的目录。');
      let expiresAt: string | null = null;
      if (input.expires_at) {
        const ts = new Date(input.expires_at).getTime();
        if (Number.isNaN(ts) || ts <= Date.now()) fields.expires_at = tr('有效期必须晚于当前时间。');
        else expiresAt = new Date(ts).toISOString();
      }
      if (Object.keys(fields).length) throw new ApiError(422, 'validation_error', Object.values(fields)[0] ?? tr('凭据校验失败。'), fields);
      return withDelta(() => {
        const now = Date.now();
        const secret = generateSecret();
        const token: ApiToken = {
          id: `tok_${makeGid(`token:${name}:${now}:${Math.random()}`).slice(0, 8)}`,
          name, token_prefix: secret.slice(0, 8), scopes, allowed_dirs: dirs, expires_at: expiresAt,
          last_used_at: null, last_used_ip: null, created_at: new Date(now).toISOString(), disabled: false,
        };
        db.tokens.unshift(token);
        addActivity({ kind: 'token', outcome: 'ok', method: 'token.create', token_name: name, ip: '192.168.1.37', note: tr('创建凭据「{name}」', { name }) });
        return { token: clone(token), secret };
      });
    },

    async rotateToken(id: string): Promise<TokenSecretResult> {
      await sleep(480);
      const token = db.tokens.find((t) => t.id === id);
      if (!token) throw new ApiError(404, 'token_not_found', tr('凭据不存在或已被删除。'));
      if (token.disabled) throw new ApiError(409, 'token_disabled', tr('该凭据已禁用，请先启用后再轮换。'));
      return withDelta(() => {
        const now = Date.now();
        const secret = generateSecret();
        token.token_prefix = secret.slice(0, 8);
        token.last_used_at = null;
        token.last_used_ip = null;
        if (token.expires_at && new Date(token.expires_at).getTime() <= now) {
          token.expires_at = new Date(now + 30 * DAY).toISOString();
        }
        addActivity({ kind: 'token', outcome: 'ok', method: 'token.rotate', token_name: token.name, ip: '192.168.1.37', note: tr('轮换凭据「{name}」，旧 token 已失效', { name: token.name }) });
        return { token: clone(token), secret };
      });
    },

    async setTokenDisabled(id: string, disabled: boolean): Promise<ApiToken> {
      await sleep(280);
      const token = db.tokens.find((t) => t.id === id);
      if (!token) throw new ApiError(404, 'token_not_found', tr('凭据不存在或已被删除。'));
      return withDelta(() => {
        token.disabled = disabled;
        addActivity({ kind: 'token', outcome: 'ok', method: disabled ? 'token.disable' : 'token.enable', token_name: token.name, ip: '192.168.1.37', note: tr('{action}凭据「{name}」', { action: disabled ? tr('禁用') : tr('启用'), name: token.name }) });
        return clone(token);
      });
    },

    async deleteToken(id: string): Promise<void> {
      await sleep(380);
      const idx = db.tokens.findIndex((t) => t.id === id);
      if (idx < 0) throw new ApiError(404, 'token_not_found', tr('凭据不存在或已被删除。'));
      withDelta(() => {
        const [removed] = db.tokens.splice(idx, 1);
        if (removed) addActivity({ kind: 'token', outcome: 'ok', method: 'token.delete', token_name: removed.name, ip: '192.168.1.37', note: tr('删除凭据「{name}」', { name: removed.name }) });
      });
    },

    dev: {
      getScenario(): DemoScenario { return scenario; },

      async setScenario(next: DemoScenario): Promise<void> {
        const prev = scenario;
        scenario = next;
        if (restartTimer != null) { clearTimeout(restartTimer); restartTimer = null; }
        if (next === 'normal') {
          authorizedDirs = [...AUTHORIZED_DIRS];
          engine = healthyEngine();
          if (prev === 'disconnected') emit({ type: 'connection', state: 'connected' });
          else emit({ type: 'delta', engine: clone(engine) });
        } else if (next === 'disconnected') {
          if (prev === 'engine_restarting' || prev === 'engine_failed') { engine = healthyEngine(); emit({ type: 'delta', engine: clone(engine) }); }
          emit({ type: 'connection', state: 'disconnected' });
        } else if (next === 'engine_restarting') {
          if (prev === 'disconnected') emit({ type: 'connection', state: 'connected' });
          authorizedDirs = [...AUTHORIZED_DIRS];
          engine = { ...healthyEngine(), available: false, restarting: true, restartCount: 2, status: 'restarting', lastError: null };
          emit({ type: 'delta', engine: clone(engine) });
          restartTimer = setTimeout(() => {
            restartTimer = null;
            if (scenario !== 'engine_restarting') return;
            scenario = 'normal';
            engine = healthyEngine();
            emit({ type: 'delta', engine: clone(engine) });
          }, 20_000);
        } else if (next === 'engine_failed') {
          if (prev === 'disconnected') emit({ type: 'connection', state: 'connected' });
          authorizedDirs = [...AUTHORIZED_DIRS];
          engine = { ...healthyEngine(), available: false, restarting: false, restartCount: 3, status: 'error', lastError: tr('下载引擎子进程意外退出（退出码 1）') };
          emit({ type: 'delta', engine: clone(engine) });
        } else if (next === 'no_dirs') {
          if (prev === 'disconnected') emit({ type: 'connection', state: 'connected' });
          if (!engine.available) { engine = healthyEngine(); emit({ type: 'delta', engine: clone(engine) }); }
          authorizedDirs = [];
        }
        lastScenario = scenario;
        void lastScenario;
      },

      simulateSnapshotFailure(): void { failNextSnapshot = true; },

      async clearTasks(): Promise<void> {
        withDelta(() => { db.tasks = []; });
      },

      async restoreSeed(): Promise<void> {
        if (restartTimer != null) { clearTimeout(restartTimer); restartTimer = null; }
        db = seedDb();
        scenario = 'normal';
        engine = healthyEngine();
        authorizedDirs = [...AUTHORIZED_DIRS];
        saveDb();
        emit({ type: 'snapshot', snapshot: makeSnapshot() });
      },

      async resetSetup(): Promise<void> {
        if (restartTimer != null) { clearTimeout(restartTimer); restartTimer = null; }
        db = seedDb();
        scenario = 'normal';
        engine = healthyEngine();
        authorizedDirs = [...AUTHORIZED_DIRS];
        auth = { needsSetup: true, password: null, refreshTokens: [], seedAvailable: false };
        saveDb();
        saveAuth();
      },

      getSeedRefreshToken(): string | null {
        if (auth.needsSetup) return null;
        return auth.seedAvailable ? SEED_RT : null;
      },
    },
  };

  function settingsPayload(): SettingsPayload {
    return {
      settings: clone(db.settings),
      effective: clone(db.effective),
      authorized_dirs: [...authorizedDirs],
      restart_required: db.settings.listen_port !== db.effective.listen_port,
    };
  }

  function addActivity(entry: Omit<AuditEntry, 'id' | 'at'> & { at?: string }): void {
    const at = entry.at ?? new Date().toISOString();
    db.activity.unshift({ ...entry, at, id: `aud_${Date.now().toString(36)}${Math.floor(Math.random() * 1e5)}` });
    db.activity = db.activity.slice(0, 100);
  }

  function bulkOne(action: Exclude<BulkAction, 'delete'>, gid: string): BulkOutcome {
    const task = findTask(gid);
    if (!task) return { gid, ok: false, message: tr('任务不存在或已被移除') };
    if (action === 'remove') {
      db.tasks = db.tasks.filter((t) => t.gid !== gid);
      return { gid, ok: true, message: tr('已移除，文件保留') };
    }
    if (action === 'pause') {
      if (task.status === 'active' || task.status === 'waiting') {
        task.status = 'paused'; task.downloadSpeed = 0; task.etaSeconds = null; task.connections = 0; task.queuePosition = null;
        return { gid, ok: true, message: tr('已暂停') };
      }
      if (task.status === 'paused') return { gid, ok: true, message: tr('已暂停') };
      return { gid, ok: false, message: tr('任务已结束，无法暂停') };
    }
    if (action === 'unpause') {
      if (task.awaitingConfirmation) return { gid, ok: false, message: tr('磁链文件尚待确认，请先选择要下载的文件并确认。') };
      if (task.status === 'paused') {
        task.status = 'waiting'; task.queuePosition = nextQueuePosition();
        return { gid, ok: true, message: tr('已继续') };
      }
      if (task.status === 'active') return { gid, ok: false, message: tr('任务正在下载中，无需继续') };
      if (task.status === 'waiting') return { gid, ok: false, message: tr('任务尚未暂停') };
      return { gid, ok: false, message: tr('任务已结束，无法继续') };
    }
    // retry
    if (task.status === 'error') {
      task.status = 'waiting'; task.completedBytes = 0; task.downloadSpeed = 0; task.errorCode = null; task.error = null;
      task.etaSeconds = null; task.queuePosition = nextQueuePosition(); task.connections = 0;
      return { gid, ok: true, message: tr('已重新加入队列') };
    }
    return { gid, ok: false, message: tr('只有失败的任务可以重试') };
  }

  function applySingle(action: 'pause' | 'unpause' | 'retry' | 'remove' | 'delete', gid: string): void {
    withDelta(() => {
      const task = findTask(gid);
      if (!task) throw new ApiError(404, 'task_not_found', tr('任务不存在或已被移除。'));
      if (action === 'delete') {
        db.tasks = db.tasks.filter((t) => t.gid !== gid);
        reconcileQueue();
        return;
      }
      const out = bulkOne(action, gid);
      reconcileQueue();
      if (!out.ok) {
        throw new ApiError(409, out.message?.includes(tr('无法')) || out.message?.includes(tr('尚未')) || out.message?.includes(tr('正在')) ? 'task_state_conflict' : 'task_action_failed', out.message ?? tr('操作失败'));
      }
    });
  }

  // 启动：如果已有订阅者（热更新场景）则保持计时器
  if (listeners.size > 0) startTimer();

  return api;
}

// 让 dev 变量不会因严格未使用检查而报错
void 0 as unknown as AuditEntry;

export type { TaskStatus } from '@/types/api';
export { tokenStatus as _tokenStatus };
