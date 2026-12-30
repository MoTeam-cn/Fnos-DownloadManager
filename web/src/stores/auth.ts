import { defineStore } from 'pinia';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import type { AdminInfo, AuthTokens } from '@/types/api';

const LS_REFRESH = 'modl.refresh';
const SS_REFRESH = 'modl.refresh.session';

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
    clearSession(): void {
      this.accessToken = null;
      this.refreshToken = null;
      this.accessExpiresAt = null;
      this.refreshExpiresAt = null;
      this.admin = null;
      getApi().setAccessToken(null);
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
        try {
          const tokens = await api.refresh(token);
          this.applyTokens(tokens, remember);
          this.admin = await api.me();
        } catch {
          clearStoredRefresh();
          this.clearSession();
        }
      } catch (e) {
        this.error = errorMessage(e, '无法连接到 NAS，请检查网络后刷新页面。');
      } finally {
        this.ready = true;
      }
    },
    async login(password: string, remember = true): Promise<boolean> {
      this.error = null;
      this.loading = true;
      try {
        const tokens = await getApi().login(password);
        this.applyTokens(tokens, remember);
        this.admin = await getApi().me();
        this.needsSetup = false;
        return true;
      } catch (e) {
        this.error = errorMessage(e, '登录失败，请稍后重试。');
        return false;
      } finally {
        this.loading = false;
      }
    },
    async setupAndLogin(password: string): Promise<boolean> {
      this.error = null;
      this.loading = true;
      try {
        await getApi().setup(password);
        this.needsSetup = false;
        const tokens = await getApi().login(password);
        this.applyTokens(tokens, true);
        this.admin = await getApi().me();
        return true;
      } catch (e) {
        this.error = errorMessage(e, '初始化失败，请稍后重试。');
        return false;
      } finally {
        this.loading = false;
      }
    },
    async refreshAccess(): Promise<boolean> {
      if (!this.refreshToken) return false;
      if (!refreshPromise) {
        const token = this.refreshToken;
        refreshPromise = (async () => {
          try {
            const tokens = await getApi().refresh(token);
            this.applyTokens(tokens, this.remember);
            return true;
          } catch {
            clearStoredRefresh();
            this.clearSession();
            return false;
          }
        })().finally(() => { refreshPromise = null; });
      }
      return refreshPromise;
    },
    async logout(): Promise<void> {
      try { await getApi().logout(); } catch { /* 本地状态仍然清理 */ }
      clearStoredRefresh();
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
      clearStoredRefresh();
      this.clearSession();
      this.needsSetup = true;
      this.ready = true;
      this.error = null;
    },
  },
});

