import { t as tr } from '@/i18n';
import { defineStore } from 'pinia';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import type { ApiToken, AuditEntry } from '@/types/api';

export const useTokensStore = defineStore('tokens', {
  state: () => ({
    tokens: [] as ApiToken[],
    activity: [] as AuditEntry[],
    loading: false,
    loaded: false,
    error: null as string | null,
  }),
  actions: {
    async load(force = false): Promise<void> {
      if (this.loading) return;
      if (this.loaded && !force) return;
      this.loading = true;
      this.error = null;
      try {
        const payload = await getApi().listTokens();
        this.tokens = payload.tokens;
        this.activity = payload.activity;
        this.loaded = true;
      } catch (e) {
        this.error = errorMessage(e, tr('加载 RPC 凭据失败，请稍后重试。'));
      } finally {
        this.loading = false;
      }
    },
    reset(): void { this.$reset(); },
  },
});

