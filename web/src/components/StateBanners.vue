<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed } from 'vue';
import { mdiAlertOutline, mdiRefresh, mdiRestart, mdiWifiOff } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';

const tasks = useTasksStore();

const disconnected = computed(() => tasks.connection === 'disconnected' || tasks.connection === 'reconnecting');
const engineRestarting = computed(() => !disconnected.value && tasks.engine?.available === false && tasks.engine?.restarting === true);
const engineFailed = computed(() => !disconnected.value && tasks.engine?.available === false && tasks.engine?.restarting !== true);

const engineFailureText = computed(() => {
  const e = tasks.engine;
  if (e?.lastError) return e.lastError;
  if (e?.status === 'not_configured') return tr('尚未配置下载引擎');
  return tr('下载引擎没有响应');
});

async function onReconnect(): Promise<void> { await tasks.reconnect(); }
async function onRetryEngine(): Promise<void> { await tasks.retryEngine(); }
</script>

<template>
  <div class="state-banners">
    <div v-if="disconnected" class="slim-banner banner-warn" role="status" aria-live="polite">
      <AppIcon :path="mdiWifiOff" :size="17" />
      <span class="banner-text">{{ $t('与 NAS 的连接已断开，正在重连…') }}<span class="banner-sub">{{ $t('列表停留在最后一次快照，恢复后会自动刷新。') }}</span></span>
      <button type="button" class="banner-btn" :disabled="tasks.refreshing" @click="onReconnect">
        <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': tasks.refreshing }" />
        {{ tasks.refreshing ? $t('正在重连…') : $t('立即重连') }}
      </button>
    </div>
    <div v-else-if="engineRestarting" class="slim-banner banner-warn" role="status" aria-live="polite">
      <AppIcon :path="mdiRestart" :size="17" />
      <span class="banner-text">{{ $t('下载引擎正在重启（第 {n} 次）', { n: Math.max(1, tasks.engine?.restartCount ?? 1) }) }}<span class="banner-sub">{{ $t('任务列表保留；新建与操作按钮已暂时禁用，恢复后自动消失。') }}</span></span>
      <button type="button" class="banner-btn" :disabled="tasks.refreshing" @click="onRetryEngine">
        <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': tasks.refreshing }" /> {{ tasks.refreshing ? $t('正在重试…') : $t('立即重试') }}
      </button>
    </div>
    <div v-else-if="engineFailed" class="slim-banner banner-danger" role="alert">
      <AppIcon :path="mdiAlertOutline" :size="17" />
      <span class="banner-text">{{ $t('下载引擎未就绪：{reason}', { reason: engineFailureText }) }}<span class="banner-sub">{{ $t('已重试 {n} 次；任务列表保留，操作暂不可用。', { n: tasks.engine?.restartCount ?? 0 }) }}</span></span>
      <button type="button" class="banner-btn" :disabled="tasks.refreshing" @click="onRetryEngine">
        <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': tasks.refreshing }" /> {{ tasks.refreshing ? $t('正在重试…') : $t('重试启动') }}
      </button>
    </div>
  </div>
</template>

<style scoped lang="scss">
.state-banners { flex: none; }
.slim-banner {
  display: flex; align-items: center; gap: 9px; padding: 8px 22px; font-size: 12.5px; line-height: 1.45;
  border-bottom: 1px solid transparent;
}
.banner-warn { background: var(--warn-bg); color: var(--warn-text); border-bottom-color: var(--warn-border); }
.banner-danger { background: var(--danger-bg); color: var(--danger-text); border-bottom-color: var(--danger-border); }
.banner-text { flex: 1; min-width: 0; font-weight: 550; }
.banner-sub { font-weight: 400; opacity: 0.82; margin-left: 8px; }
.banner-btn {
  flex: none; display: inline-flex; align-items: center; gap: 5px; height: 28px; padding: 0 9px;
  border: 1px solid currentColor; border-radius: 5px; background: transparent; color: inherit;
  font-size: 12px; font-weight: 550; cursor: pointer; font-family: inherit; opacity: 0.9;
}
.banner-btn:hover { opacity: 1; background: color-mix(in srgb, currentColor 8%, transparent); }
.banner-btn:disabled { opacity: 0.55; cursor: default; }
.banner-btn:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
@media (max-width: 720px) {
  .slim-banner { padding: 8px 14px; flex-wrap: wrap; }
  .banner-sub { display: block; margin-left: 0; }
  .banner-btn { margin-left: 25px; }
}
</style>

