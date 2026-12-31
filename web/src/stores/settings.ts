import { t as tr } from '@/i18n';
import { defineStore } from 'pinia';
import { getApi } from '@/services';
import { isApiError } from '@/services/contract';
import { errorMessage } from '@/utils/errors';
import type { AppSettings } from '@/types/api';

export interface ApplyResult { ok: boolean; message?: string; fields?: Record<string, string>; }

export const useSettingsStore = defineStore('settings', {
  state: () => ({
    settings: null as AppSettings | null,
    effective: null as AppSettings | null,
    authorizedDirs: [] as string[],
    restartRequired: false,
    loading: false,
    loaded: false,
    saving: false,
    error: null as string | null,
    fieldErrors: {} as Record<string, string>,
  }),
  getters: {
    hasDirs: (state): boolean => state.authorizedDirs.length > 0,
    defaultDir: (state): string => state.settings?.default_dir ?? state.authorizedDirs[0] ?? '',
  },
  actions: {
    applyPayload(payload: { settings: AppSettings; effective: AppSettings; authorized_dirs: string[]; restart_required: boolean }): void {
      this.settings = payload.settings;
      this.effective = payload.effective;
      this.authorizedDirs = payload.authorized_dirs;
      this.restartRequired = payload.restart_required;
    },
    async load(force = false): Promise<void> {
      if (this.loaded && !force) return;
      this.loading = true;
      this.error = null;
      try {
        const payload = await getApi().getSettings();
        this.applyPayload(payload);
        this.loaded = true;
      } catch (e) {
        this.error = errorMessage(e, tr('加载设置失败，请稍后重试。'));
      } finally {
        this.loading = false;
      }
    },
    async refreshAuthorizedDirs(): Promise<void> {
      this.loading = true;
      this.error = null;
      try {
        const payload = await getApi().refreshAuthorizedDirs();
        this.applyPayload(payload);
        this.loaded = true;
      } finally {
        this.loading = false;
      }
    },
    async apply(patch: Partial<AppSettings>): Promise<ApplyResult> {
      this.saving = true;
      this.fieldErrors = {};
      this.error = null;
      try {
        const payload = await getApi().updateSettings(patch);
        this.applyPayload(payload);
        return { ok: true };
      } catch (e) {
        const fields = isApiError(e) && e.fields ? { ...e.fields } : {};
        this.fieldErrors = fields;
        const message = errorMessage(e, tr('保存设置失败，请稍后重试。'));
        this.error = message;
        return { ok: false, message, fields };
      } finally {
        this.saving = false;
      }
    },
    clearFieldError(key: string): void {
      if (this.fieldErrors[key]) { const next = { ...this.fieldErrors }; delete next[key]; this.fieldErrors = next; }
    },
    reset(): void { this.$reset(); },
  },
});
