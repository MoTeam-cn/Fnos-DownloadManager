import { t as tr } from '@/i18n';
import { defineStore } from 'pinia';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import type { AdminInfo, AuthTokens } from '@/types/api';

const LS_REFRESH = 'modl.refresh';
const SS_REFRESH = 'modl.refresh.session';
const AUTH_CHANNEL = 'modl.auth.v1';
const REFRESH_LOCK = 'modl.refresh.v1';
/** 等另一个标签广播新 token 的最长时间；超时后回退为「用存储里的最新 token 串行刷新」。 */
const REMOTE_BROADCAST_WAIT_MS = 700;

function readStoredRefresh(): { token: string; remember: boolean } | null {
  try {
    const local = window.localStorage.getItem(LS_REFRESH);
    if (local) {
      const parsed = JSON.parse(local) as { token?: string };
      if (parsed.token) return { token: parsed.token, remember: true };
    }
    const sess = window.sessionStorage.getItem(SS_REFRESH);
    if (sess) {
      const parsed = JSON.parse(sess) as { token?: string };
      if (parsed.token) return { token: parsed.token, remember: false };
    }
  } catch { /* ignore */ }
  return null;
}

function persistRefresh(token: string, remember: boolean): void {
  try {
    window.localStorage.removeItem(LS_REFRESH);
    window.sessionStorage.removeItem(SS_REFRESH);
    const value = JSON.stringify({ token });
    if (remember) window.localStorage.setItem(LS_REFRESH, value);
    else window.sessionStorage.setItem(SS_REFRESH, value);
  } catch { /* ignore */ }
}

function clearStoredRefresh(): void {
  try { window.localStorage.removeItem(LS_REFRESH); window.sessionStorage.removeItem(SS_REFRESH); } catch { /* ignore */ }
}

// ── 多标签会话协调 ────────────────────────────────────────────────────────────
// 约束：access JWT 只放在内存（绝不允许写入 localStorage / sessionStorage）；跨标签只在
// BroadcastChannel 的内存消息里传递。所有用同一个 refresh token 的标签用 Web Locks 串行
// 刷新；拿到锁后先读存储里的最新 refresh token（绝不使用过期 state）。刷新成功后把新
// token 对广播给其他标签；登出 / 清 session 也广播 logout。
// 不支持 Web Locks / BroadcastChannel 的浏览器回退到单标签行为（仍然先读存储最新值）。

interface TokensBroadcast { type: 'tokens'; source: string; tokens: AuthTokens; remember: boolean; }
interface LogoutBroadcast { type: 'logout'; source: string; }
type AuthBroadcast = TokensBroadcast | LogoutBroadcast;
type AuthBroadcastPayload =
  | { type: 'tokens'; tokens: AuthTokens; remember: boolean }
  | { type: 'logout' };

interface AuthChannelTarget {
  hasSession(): boolean;
  applyRemoteTokens(tokens: AuthTokens, remember: boolean): void;
  handleRemoteLogout(): void;
}

interface LockManagerLike {
  request<T>(name: string, options: { mode: 'exclusive' }, callback: () => Promise<T>): Promise<T>;
}

/** 本标签的随机 id：用于忽略自己发出的广播。 */
const TAB_ID = (() => {
  try {
    if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') return crypto.randomUUID();
  } catch { /* ignore */ }
  return 'tab-' + Date.now().toString(36) + '-' + Math.random().toString(36).slice(2);
})();

let authChannel: BroadcastChannel | null = null;
let authChannelInit = false;
let broadcastWaiter: { resolve: (value: boolean) => void; timer: ReturnType<typeof setTimeout> } | null = null;
/** 会话代：本标签清 session 或收到 logout 广播时递增；在途刷新返回时若代已变，结果作废。 */
let sessionEpoch = 0;

function wakeBroadcastWaiter(value: boolean): void {
  const waiter = broadcastWaiter;
  if (!waiter) return;
  broadcastWaiter = null;
  clearTimeout(waiter.timer);
  waiter.resolve(value);
}

function waitForBroadcast(timeoutMs: number): Promise<boolean> {
  wakeBroadcastWaiter(false);
  return new Promise<boolean>((resolve) => {
    const timer = setTimeout(() => {
      if (broadcastWaiter && broadcastWaiter.timer === timer) broadcastWaiter = null;
      resolve(false);
    }, timeoutMs);
    broadcastWaiter = { resolve, timer };
  });
}

function setupAuthChannel(store: AuthChannelTarget): void {
  if (authChannelInit) return;
  authChannelInit = true;
  if (typeof BroadcastChannel === 'undefined') return;
  try {
    const channel = new BroadcastChannel(AUTH_CHANNEL);
    authChannel = channel;
    channel.onmessage = (event: MessageEvent) => {
      const data = event.data as AuthBroadcast | null;
      if (!data || typeof data !== 'object' || data.source === TAB_ID) return;
      if (data.type === 'tokens') {
        // 已登出的标签不能因为迟到的广播拿回会话。
        if (store.hasSession()) store.applyRemoteTokens(data.tokens, data.remember);
        wakeBroadcastWaiter(store.hasSession());
      } else if (data.type === 'logout') {
        wakeBroadcastWaiter(false);
        store.handleRemoteLogout();
      }
    };
  } catch {
    authChannel = null;
  }
}

function broadcastAuth(payload: AuthBroadcastPayload): void {
  if (!authChannel) return;
  try {
    authChannel.postMessage({ ...payload, source: TAB_ID });
  } catch { /* ignore */ }
}

async function withRefreshLock<T>(fn: () => Promise<T>): Promise<T> {
  const locks = typeof navigator !== 'undefined'
    ? (navigator as unknown as { locks?: LockManagerLike }).locks
    : undefined;
  if (locks && typeof locks.request === 'function') {
    return await locks.request(REFRESH_LOCK, { mode: 'exclusive' }, fn);
  }
  return await fn();
}

let bootstrapPromise: Promise<void> | null = null;
let refreshPromise: Promise<boolean> | null = null;

export const useAuthStore = defineStore('auth', {
  state: () => ({
    /** access JWT 只放在内存，不落 localStorage。 */
    accessToken: null as string | null,
    refreshToken: null as string | null,
    accessExpiresAt: null as string | null,
    refreshExpiresAt: null as string | null,
    admin: null as AdminInfo | null,
    needsSetup: false,
    ready: false,
    loading: false,
    error: null as string | null,
    remember: true,
  }),
  getters: {
    isAuthed: (state): boolean => !!state.admin && !!state.accessToken,
  },
  actions: {
    applyTokens(tokens: AuthTokens, remember: boolean): void {
      this.accessToken = tokens.access_token;
      this.refreshToken = tokens.refresh_token;
      this.accessExpiresAt = tokens.access_expires_at;
      this.refreshExpiresAt = tokens.refresh_expires_at;
      this.remember = remember;
      getApi().setAccessToken(tokens.access_token);
      persistRefresh(tokens.refresh_token, remember);
    },
    hasSession(): boolean {
      return this.refreshToken !== null || this.admin !== null;
    },
    applyRemoteTokens(tokens: AuthTokens, remember: boolean): void {
      this.applyTokens(tokens, remember);
    },
    /** 收到其他标签的 logout 广播：清本地（不再广播，避免回环）。 */
    handleRemoteLogout(): void {
      sessionEpoch += 1;
      clearStoredRefresh();
      this.clearSessionState();
      this.error = null;
    },
    clearSessionState(): void {
      this.accessToken = null;
      this.refreshToken = null;
      this.accessExpiresAt = null;
      this.refreshExpiresAt = null;
      this.admin = null;
      getApi().setAccessToken(null);
    },
    /** 清本地会话 + 存储，并广播给其他标签；在途刷新结果因会话代变化而作废。 */
    clearSession(): void {
      if (!authChannelInit) setupAuthChannel(this);
      sessionEpoch += 1;
      clearStoredRefresh();
      this.clearSessionState();
      broadcastAuth({ type: 'logout' });
    },
    async bootstrap(): Promise<void> {
      if (this.ready) return;
      if (!bootstrapPromise) {
        bootstrapPromise = this._bootstrap().finally(() => { bootstrapPromise = null; });
      }
      await bootstrapPromise;
    },
    async _bootstrap(): Promise<void> {
      const api = getApi();
      api.setRefreshHandler(() => this.refreshAccess());
      setupAuthChannel(this);
      try {
        const status = await api.getSetupStatus();
        this.needsSetup = status.needsSetup;
        if (status.needsSetup) { this.ready = true; return; }
        const stored = readStoredRefresh();
        let token = stored?.token ?? null;
        let remember = stored?.remember ?? true;
        // 原型 mock：首次打开时用种子会话自动登录，方便直接看到主界面；退出登录后不会再自动登录。
        if (!token) {
          const seed = api.dev?.getSeedRefreshToken() ?? null;
          if (seed) { token = seed; remember = true; }
        }
        if (!token) { this.ready = true; return; }
        // 首次刷新也走同一把跨标签锁：两个标签同时打开时不会重复消费同一个 refresh token。
        this.refreshToken = token;
        this.remember = remember;
        const ok = await this.refreshAccess();
        if (ok && this.accessToken) {
          try {
            this.admin = await api.me();
          } catch {
            this.clearSession();
          }
        }
      } catch (e) {
        this.error = errorMessage(e, tr('无法连接到 NAS，请检查网络后刷新页面。'));
      } finally {
        this.ready = true;
      }
    },
    async login(password: string, remember = true): Promise<boolean> {
      this.error = null;
      this.loading = true;
      setupAuthChannel(this);
      try {
        const tokens = await getApi().login(password);
        this.applyTokens(tokens, remember);
        this.admin = await getApi().me();
        this.needsSetup = false;
        return true;
      } catch (e) {
        this.error = errorMessage(e, tr('登录失败，请稍后重试。'));
        return false;
      } finally {
        this.loading = false;
      }
    },
    async setupAndLogin(password: string): Promise<boolean> {
      this.error = null;
      this.loading = true;
      setupAuthChannel(this);
      try {
        await getApi().setup(password);
        this.needsSetup = false;
        const tokens = await getApi().login(password);
        this.applyTokens(tokens, true);
        this.admin = await getApi().me();
        return true;
      } catch (e) {
        this.error = errorMessage(e, tr('初始化失败，请稍后重试。'));
        return false;
      } finally {
        this.loading = false;
      }
    },
    /**
     * 跨标签单飞刷新：
     *  1. 同一时刻只有拿到 Web Lock 的标签会请求 /api/auth/refresh；
     *  2. 拿到锁后读存储里的最新 refresh token（等锁期间其他标签可能已轮换）；
     *  3. 如果其他标签刚刷新并广播，直接采纳新 token 对，不再重复轮换；
     *  4. 本标签刷新成功 → applyTokens + 广播 tokens；失败 → 清 session（并广播 logout）。
     */
    async refreshAccess(): Promise<boolean> {
      setupAuthChannel(this);
      if (refreshPromise) return refreshPromise;
      if (!this.refreshToken && !this.admin) return false;
      const seenAtEntry = this.refreshToken;
      const run = (async (): Promise<boolean> => {
        try {
          return await withRefreshLock(() => this.refreshUnderLock(seenAtEntry));
        } catch {
          return false;
        } finally {
          refreshPromise = null;
        }
      })();
      refreshPromise = run;
      return run;
    },
    async refreshUnderLock(seenAtEntry: string | null): Promise<boolean> {
      // 等锁期间另一个标签已经刷新并广播：state 已更新（access + refresh 都在内存里），直接重试即可。
      if (seenAtEntry && this.refreshToken && this.refreshToken !== seenAtEntry) return true;
      if (!this.refreshToken && !this.admin) return false; // 等锁期间已登出

      const stored = readStoredRefresh();
      const latest = stored?.token ?? this.refreshToken;
      if (!latest) return false;
      if (latest !== this.refreshToken) {
        // 存储里已有更新的 token（另一标签已轮换），但广播还没到本标签：先等广播带来 access token。
        if (authChannel) {
          const adopted = await waitForBroadcast(REMOTE_BROADCAST_WAIT_MS);
          if (adopted) return true;
        }
        if (!this.refreshToken && !this.admin) return false; // 等待期间已登出
        // 没等到广播（例如只有 Web Locks、没有 BroadcastChannel）：用存储里的最新 token 串行刷新。
        // 旧 token 已经被其他标签用过，这里绝不能再用 state 里的旧值，否则服务端会按 replay 撤销会话。
      }

      // 请求前再读一次存储：即使没有 BroadcastChannel，也始终使用当前最新的 refresh token。
      const fresh = readStoredRefresh();
      const tokenToUse = fresh?.token ?? this.refreshToken;
      if (!tokenToUse) return false;
      const remember = fresh?.remember ?? this.remember;
      const epoch = sessionEpoch;
      try {
        const tokens = await getApi().refresh(tokenToUse);
        if (epoch !== sessionEpoch) return false; // 刷新期间本标签或其他标签已登出，丢弃结果
        this.applyTokens(tokens, remember);
        broadcastAuth({ type: 'tokens', tokens, remember });
        return true;
      } catch {
        if (epoch !== sessionEpoch) return false;
        this.clearSession(); // 刷新失败：清 session 并广播 logout，避免其他标签继续用旧 token
        return false;
      }
    },
    async logout(): Promise<void> {
      setupAuthChannel(this);
      try { await getApi().logout(); } catch { /* 本地状态仍然清理 */ }
      this.clearSession();
      this.error = null;
      this.remember = true;
      this.ready = true;
    },
    clearError(): void { this.error = null; },
    /** 原型演示：清空 mock 数据并回到首次安装的初始化向导。 */
    async resetPrototype(): Promise<void> {
      const api = getApi();
      if (!api.dev) return;
      await api.dev.resetSetup();
      this.clearSession();
      this.needsSetup = true;
      this.ready = true;
      this.error = null;
    },
  },
});
