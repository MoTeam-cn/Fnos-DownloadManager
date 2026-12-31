<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import {
  mdiAlertOutline, mdiClose, mdiDownloadOutline, mdiFileDocumentOutline, mdiLoading, mdiRefresh,
  mdiStethoscope, mdiTextBoxOutline, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { getApi } from '@/services';
import { useUiStore } from '@/stores/ui';
import type { DebugLogEntry, DebugLogLevel, DebugLogStats, DiagnosticsInfo } from '@/types/api';
import { errorMessage } from '@/utils/errors';
import { formatBytes, formatClock, formatSmartDateTime, formatUptime } from '@/utils/format';

const props = defineProps<{ modelValue: boolean }>();
const emit = defineEmits<{ (e: 'update:modelValue', value: boolean): void }>();

const ui = useUiStore();
const api = getApi();

const open = computed({
  get: () => props.modelValue,
  set: (value: boolean) => emit('update:modelValue', value),
});

type LevelFilter = 'all' | DebugLogLevel;
const LEVEL_OPTIONS = computed<{ value: LevelFilter; label: string }[]>(() => [
  { value: 'all', label: tr('全部级别') },
  { value: 'error', label: tr('错误') },
  { value: 'warn', label: tr('警告') },
  { value: 'info', label: tr('信息') },
  { value: 'debug', label: tr('调试') },
  { value: 'trace', label: tr('跟踪') },
]);
const LEVEL_LABEL: Record<string, string> = { get error() { return tr('错误'); }, get warn() { return tr('警告'); }, get info() { return tr('信息'); }, get debug() { return tr('调试'); }, get trace() { return tr('跟踪'); } };

const info = ref<DiagnosticsInfo | null>(null);
const entries = ref<DebugLogEntry[]>([]);
const stats = ref<DebugLogStats | null>(null);
const level = ref<LevelFilter>('all');
const infoLoading = ref(false);
const logsLoading = ref(false);
const loadError = ref('');
const logsError = ref('');
const lastLoadedAt = ref<number | null>(null);
const clearing = ref(false);
const confirmClear = ref(false);
const downloading = ref(false);
const downloadError = ref('');

const buildShort = computed(() => {
  const sha = info.value?.system.build.sha ?? '';
  return sha ? sha.slice(0, 12) : '—';
});
const engineOk = computed(() => !!info.value?.system.engine.available);
const engineLabel = computed(() => {
  const engine = info.value?.system.engine;
  if (!engine) return '—';
  return engine.name + (engine.version ? ' ' + engine.version : '');
});
const engineStateLabel = computed(() => {
  const engine = info.value?.system.engine;
  if (!engine) return tr('未知');
  if (engine.available) return tr('运行中');
  if (engine.status === 'restarting' || engine.restarting) return tr('重启中');
  if (engine.status === 'not_configured') return tr('未配置');
  return tr('不可用');
});
const versionLabel = computed(() => (info.value ? 'v' + info.value.system.version : '—'));
const startedLabel = computed(() => (info.value ? formatSmartDateTime(info.value.system.started_at) : '—'));
const logCount = computed(() => stats.value?.count ?? info.value?.logs.stats.count ?? 0);
const capacity = computed(() => stats.value?.capacity ?? info.value?.logs.stats.capacity ?? 500);
const counts = computed(() => stats.value?.counts_by_level ?? info.value?.logs.stats.counts_by_level ?? {});
const fileTotal = computed(() => info.value?.logs.total_bytes ?? 0);
const fileCount = computed(() => info.value?.logs.file_count ?? 0);

function levelLabel(value: string): string {
  return LEVEL_LABEL[value] ?? value;
}

function shortTime(iso: string): string {
  const date = new Date(iso);
  if (Number.isNaN(date.getTime())) return iso;
  const pad = (n: number, width = 2): string => String(n).padStart(width, '0');
  return pad(date.getHours()) + ':' + pad(date.getMinutes()) + ':' + pad(date.getSeconds()) + '.' + pad(date.getMilliseconds(), 3);
}

async function loadInfo(): Promise<void> {
  infoLoading.value = true;
  loadError.value = '';
  try {
    info.value = await api.getDiagnosticsInfo();
  } catch (e) {
    loadError.value = errorMessage(e, tr('无法读取诊断信息，请稍后重试。'));
  } finally {
    infoLoading.value = false;
  }
}

async function loadLogs(): Promise<void> {
  logsLoading.value = true;
  logsError.value = '';
  try {
    const payload = await api.getDebugLogs({ level: level.value, limit: 500 });
    entries.value = payload.entries;
    stats.value = payload.stats;
    lastLoadedAt.value = Date.now();
  } catch (e) {
    logsError.value = errorMessage(e, tr('无法读取调试日志，请稍后重试。'));
  } finally {
    logsLoading.value = false;
  }
}

async function refreshAll(): Promise<void> {
  confirmClear.value = false;
  await Promise.all([loadInfo(), loadLogs()]);
}

async function clearLogs(): Promise<void> {
  if (clearing.value) return;
  clearing.value = true;
  logsError.value = '';
  try {
    await api.clearDebugLogs();
    confirmClear.value = false;
    await Promise.all([loadLogs(), loadInfo()]);
    ui.pushToast(tr('已清空内存调试日志（磁盘上的 modl.log 不受影响）'), { tone: 'success' });
  } catch (e) {
    logsError.value = errorMessage(e, tr('清空调试日志失败，请稍后重试。'));
  } finally {
    clearing.value = false;
  }
}

function triggerDownload(blob: Blob, filename: string): void {
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = filename;
  link.style.display = 'none';
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
}

async function downloadBundle(): Promise<void> {
  if (downloading.value) return;
  downloading.value = true;
  downloadError.value = '';
  try {
    const result = await api.downloadDiagnosticsBundle();
    triggerDownload(result.blob, result.filename);
    ui.pushToast(tr('诊断包已开始下载：') + result.filename, { tone: 'success' });
  } catch (e) {
    downloadError.value = errorMessage(e, tr('下载诊断包失败，请稍后重试。'));
  } finally {
    downloading.value = false;
  }
}

watch(
  () => props.modelValue,
  (opened) => {
    if (opened) {
      confirmClear.value = false;
      downloadError.value = '';
      void refreshAll();
    }
  },
);

watch(level, () => {
  if (props.modelValue) void loadLogs();
});
</script>

<template>
  <VDialog
    v-model="open" width="920" max-width="calc(100vw - 24px)"
    content-class="app-dialog-overlay" :aria-label="$t('诊断')"
  >
    <div class="dialog-card diag-card" data-testid="diagnostics-dialog" role="document">
      <header class="diag-head">
        <span class="diag-symbol" aria-hidden="true"><AppIcon :path="mdiStethoscope" :size="22" /></span>
        <div class="diag-head-text">
          <h2 class="diag-title">{{ $t('诊断') }}</h2>
          <p class="diag-sub">{{ $t('运行状态、内存调试日志与脱敏诊断包') }}</p>
        </div>
        <button type="button" class="icon-btn diag-close" :aria-label="$t('关闭诊断')" :disabled="clearing" @click="open = false">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="diag-body">
        <div v-if="loadError" class="inline-alert" role="alert">
          <AppIcon :path="mdiAlertOutline" :size="16" />
          <span>{{ loadError }}</span>
          <button type="button" class="link-btn" @click="refreshAll">{{ $t('重试') }}</button>
        </div>

        <section class="diag-summary" :aria-label="$t('运行状态')">
          <div class="stat-tile">
            <span class="stat-label">{{ $t('版本 / 构建') }}</span>
            <span class="stat-value">{{ versionLabel }}</span>
            <span class="stat-sub">{{ buildShort }} · {{ info?.system.build.profile ?? '—' }}</span>
          </div>
          <div class="stat-tile">
            <span class="stat-label">{{ $t('下载引擎') }}</span>
            <span class="stat-value"><span class="engine-dot" :class="engineOk ? 'is-ok' : 'is-bad'" aria-hidden="true"></span>{{ engineLabel }}</span>
            <span class="stat-sub">
              {{ engineStateLabel }}<template v-if="info?.system.engine.lastError"> · {{ info.system.engine.lastError }}</template>
            </span>
          </div>
          <div class="stat-tile">
            <span class="stat-label">{{ $t('运行时长') }}</span>
            <span class="stat-value">{{ info ? formatUptime(info.system.uptime_seconds) : '—' }}</span>
            <span class="stat-sub">{{ $t('启动于 {time}', { time: startedLabel }) }}</span>
          </div>
          <div class="stat-tile">
            <span class="stat-label">{{ $t('内存日志') }}</span>
            <span class="stat-value">{{ logCount }} <span class="stat-unit">/ {{ capacity }}</span></span>
            <span class="stat-sub">{{ $t('错误 {error} · 警告 {warn} · 已丢弃 {dropped}', { error: counts.error ?? 0, warn: counts.warn ?? 0, dropped: stats?.dropped ?? 0 }) }}</span>
          </div>
          <div class="stat-tile">
            <span class="stat-label">{{ $t('日志文件') }}</span>
            <span class="stat-value">{{ fileCount }} <span class="stat-unit">{{ $t('个') }}</span></span>
            <span class="stat-sub">{{ formatBytes(fileTotal) }} · {{ $t('数据库 {size}', { size: formatBytes(info?.db_size_bytes ?? 0) }) }}</span>
          </div>
        </section>

        <section class="diag-section">
          <div class="sec-head">
            <div>
              <h3 class="sec-title">{{ $t('调试日志') }}</h3>
              <p class="sec-desc">{{ $t('最近的内存调试日志（环形缓冲 {capacity} 条，进程重启后清空，写入前已自动脱敏）。连续重复的日志会合并并标注次数。', { capacity }) }}</p>
            </div>
            <div class="sec-actions">
              <label class="level-field">
                <span class="visually-hidden">{{ $t('日志级别') }}</span>
                <select v-model="level" class="select level-select" :aria-label="$t('日志级别')" data-testid="diag-level">
                  <option v-for="option in LEVEL_OPTIONS" :key="option.value" :value="option.value">{{ option.label }}</option>
                </select>
              </label>
              <button type="button" class="btn btn--sm" :disabled="logsLoading" data-testid="diag-refresh-logs" @click="loadLogs">
                <AppIcon :path="logsLoading ? mdiLoading : mdiRefresh" :size="15" :class="{ 'icon-spin': logsLoading }" /> {{ $t('刷新日志') }}
              </button>
            </div>
          </div>

          <div v-if="logsError" class="inline-alert" role="alert">
            <AppIcon :path="mdiAlertOutline" :size="16" />
            <span>{{ logsError }}</span>
            <button type="button" class="link-btn" @click="loadLogs">{{ $t('重试') }}</button>
          </div>

          <div class="log-panel">
            <div v-if="logsLoading && !entries.length" class="log-empty">
              <AppIcon :path="mdiLoading" :size="18" class="icon-spin" /> {{ $t('正在加载调试日志…') }}
            </div>
            <div v-else-if="!entries.length" class="log-empty">
              <AppIcon :path="mdiTextBoxOutline" :size="22" />
              <span>{{ level === 'all' ? $t('暂无内存调试日志。') : $t('当前级别下没有日志，试试切换到「全部级别」。') }}</span>
            </div>
            <ol v-else class="log-list" :aria-label="$t('内存调试日志')">
              <li v-for="entry in entries" :key="entry.seq" class="log-row" :class="'is-' + entry.level">
                <span class="log-time" :title="entry.at">{{ shortTime(entry.at) }}</span>
                <span class="log-level">{{ levelLabel(entry.level) }}</span>
                <span class="log-target" :title="entry.target">{{ entry.target }}</span>
                <span class="log-message">{{ entry.message }}</span>
                <span v-if="entry.repeat_count > 1" class="log-repeat" :title="tr('首次出现：') + entry.first_at">×{{ entry.repeat_count }}</span>
              </li>
            </ol>
          </div>
          <div class="log-foot">
            <span>{{ $t('共 {count} 条 · 已合并重复 · 已丢弃 {dropped} 条 · 约 {size}', { count: stats?.count ?? 0, dropped: stats?.dropped ?? 0, size: formatBytes(stats?.approx_bytes ?? 0) }) }}</span>
            <span v-if="lastLoadedAt">{{ $t('更新于 {time}', { time: formatClock(lastLoadedAt) }) }}</span>
          </div>

          <div class="clear-row">
            <template v-if="!confirmClear">
              <span class="clear-hint">{{ $t('清空只影响内存中的调试日志，不会删除磁盘上的 modl.log。') }}</span>
              <button type="button" class="btn btn--sm btn--danger-outline" :disabled="clearing || !logCount" data-testid="diag-clear-logs" @click="confirmClear = true">
                <AppIcon :path="mdiTrashCanOutline" :size="15" /> {{ $t('清空内存日志') }}
              </button>
            </template>
            <template v-else>
              <span class="clear-hint">{{ $t('确认清空内存中的 {n} 条调试日志？磁盘上的 modl.log 不受影响。', { n: logCount }) }}</span>
              <button type="button" class="btn btn--sm" :disabled="clearing" @click="confirmClear = false">{{ $t('取消') }}</button>
              <button type="button" class="btn btn--sm btn--danger" :disabled="clearing" data-testid="diag-clear-confirm" @click="clearLogs">
                <AppIcon v-if="clearing" :path="mdiLoading" :size="15" class="icon-spin" />
                {{ clearing ? $t('清空中…') : $t('确认清空') }}
              </button>
            </template>
          </div>
        </section>

        <section class="diag-section">
          <div class="sec-head">
            <div>
              <h3 class="sec-title">{{ $t('诊断包') }}</h3>
              <p class="sec-desc">{{ $t('打包版本、构建、引擎、运行状态、最近的内存调试日志、服务端 / 应用日志末尾与已脱敏设置。不会包含密码、JWT 签名密钥、refresh token 或 RPC 凭据。') }}</p>
            </div>
            <button type="button" class="btn btn--primary" :disabled="downloading" data-testid="diag-download" @click="downloadBundle">
              <AppIcon :path="downloading ? mdiLoading : mdiDownloadOutline" :size="16" :class="{ 'icon-spin': downloading }" />
              {{ downloading ? $t('正在生成…') : $t('下载诊断包') }}
            </button>
          </div>
          <div v-if="downloadError" class="inline-alert" role="alert">
            <AppIcon :path="mdiAlertOutline" :size="16" />
            <span>{{ downloadError }}</span>
          </div>
          <div class="bundle-meta">
            <span class="meta-chip">{{ $t('格式：{value}', { value: (info?.bundle.format ?? 'zip').toUpperCase() }) }}</span>
            <span class="meta-chip">{{ $t('上限：{value}', { value: formatBytes(info?.bundle.max_bytes ?? 8 * 1024 * 1024) }) }}</span>
            <span class="meta-chip">{{ $t('单文件末尾：{value}', { value: formatBytes(info?.bundle.per_file_tail_bytes ?? 512 * 1024) }) }}</span>
            <span class="meta-chip">{{ $t('最多 {n} 个日志文件', { n: info?.bundle.max_log_files ?? 6 }) }}</span>
          </div>
          <div v-if="info?.logs.files.length" class="file-list">
            <div class="file-list-title">{{ $t('将尝试包含的日志文件') }}</div>
            <div v-for="file in info.logs.files" :key="file.name" class="file-row" :class="{ 'is-skipped': !file.included }">
              <AppIcon :path="mdiFileDocumentOutline" :size="15" />
              <span class="file-name" :title="file.name">{{ file.name }}</span>
              <span class="file-size">{{ formatBytes(file.size_bytes) }}</span>
              <span class="file-note">{{ file.included ? $t('保留末尾 {size}', { size: formatBytes(file.tail_bytes) }) : $t('超出数量上限，不包含') }}</span>
            </div>
          </div>
          <p v-else class="bundle-none">{{ $t('数据目录中暂未发现日志文件；诊断包仍会包含内存日志与运行状态。') }}</p>
          <p class="bundle-hint">{{ $t('下载通过当前登录的 Bearer 令牌完成（不会把令牌放进 URL）。压缩包中的文本会再次脱敏：Authorization / Cookie 等请求头、Bearer / JWT / RPC 令牌、password / token / secret 等键值，以及 URL 中 userinfo 与敏感查询参数都会替换为 [REDACTED]。') }}</p>
        </section>
      </div>

      <footer class="diag-foot">
        <span class="foot-meta">
          <template v-if="info">v{{ info.system.version }} · {{ buildShort }} · PID {{ info.process.pid }} · {{ $t('端口 {port}', { port: info.process.listen_port }) }} · {{ info.data_dir }}</template>
          <template v-else>{{ $t('MoDL 诊断') }}</template>
        </span>
        <div class="foot-actions">
          <button type="button" class="btn btn--sm" :disabled="infoLoading || logsLoading" @click="refreshAll">
            <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': infoLoading || logsLoading }" /> {{ $t('全部刷新') }}
          </button>
          <button type="button" class="btn btn--sm" @click="open = false">{{ $t('关闭') }}</button>
        </div>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.diag-card {
  width: 100%; max-height: min(90vh, 880px); display: flex; flex-direction: column; overflow: hidden;
}
.diag-head {
  display: flex; align-items: flex-start; gap: 10px; padding: 17px 12px 12px 20px;
  border-bottom: 1px solid var(--border-subtle); flex: none;
}
.diag-symbol {
  width: 36px; height: 36px; border-radius: 9px; display: inline-flex; align-items: center; justify-content: center;
  background: var(--primary-tint); border: 1px solid var(--primary-border); color: var(--primary-strong); flex: none; margin-top: 1px;
}
.diag-head-text { flex: 1; min-width: 0; }
.diag-title { margin: 0; font-size: 17px; line-height: 24px; font-weight: 650; letter-spacing: -0.01em; }
.diag-sub { margin: 3px 0 0; font-size: 11.5px; color: var(--text-3); }
.diag-close { width: 32px; height: 32px; color: var(--text-3); }
.diag-body {
  flex: 1; min-height: 0; overflow-y: auto; padding: 14px 20px 6px;
  display: flex; flex-direction: column; gap: 12px;
}
.diag-summary { display: grid; grid-template-columns: repeat(auto-fit, minmax(150px, 1fr)); gap: 8px; }
.stat-tile {
  display: flex; flex-direction: column; gap: 3px; min-width: 0; padding: 10px 12px;
  background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 8px;
}
.stat-label { font-size: 11px; color: var(--text-3); letter-spacing: 0.02em; }
.stat-value {
  display: inline-flex; align-items: center; gap: 6px; font-size: 14px; font-weight: 640; color: var(--text-1);
  line-height: 20px; font-variant-numeric: tabular-nums; overflow-wrap: anywhere;
}
.stat-unit { font-size: 11.5px; font-weight: 500; color: var(--text-3); }
.stat-sub { font-size: 11px; line-height: 1.5; color: var(--text-3); overflow-wrap: anywhere; }
.engine-dot { width: 7px; height: 7px; border-radius: 50%; flex: none; background: var(--text-3); }
.engine-dot.is-ok { background: var(--success); }
.engine-dot.is-bad { background: var(--danger); }
.diag-section {
  border: 1px solid var(--border-subtle); border-radius: 9px; padding: 12px 14px; background: var(--surface);
}
.sec-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 10px; flex-wrap: wrap; margin-bottom: 8px; }
.sec-title { margin: 0; font-size: 13px; font-weight: 620; color: var(--text-1); }
.sec-desc { margin: 3px 0 0; font-size: 11.5px; line-height: 1.6; color: var(--text-3); max-width: 560px; }
.sec-actions { display: flex; align-items: center; gap: 6px; flex: none; }
.level-select { width: 118px; height: 30px; font-size: 12px; padding: 0 28px 0 8px; }
.inline-alert {
  display: flex; align-items: center; gap: 6px; flex-wrap: wrap; padding: 8px 11px; margin-bottom: 8px;
  border: 1px solid var(--danger-border); background: var(--danger-bg); border-radius: 7px;
  color: var(--danger-text); font-size: 12px; line-height: 1.5;
}
.inline-alert .app-icon { flex: none; }
.log-panel { border: 1px solid var(--border-subtle); border-radius: 7px; background: var(--surface-subtle); overflow: hidden; }
.log-list {
  list-style: none; margin: 0; padding: 5px 0; max-height: 270px; overflow-y: auto;
  font-family: var(--font-mono); font-size: 11.5px; line-height: 1.55;
}
.log-row {
  display: grid; grid-template-columns: 82px 42px minmax(96px, 150px) minmax(0, 1fr) auto;
  gap: 8px; align-items: baseline; padding: 3px 10px;
}
.log-row:hover { background: var(--hover); }
.log-time { color: var(--text-3); font-variant-numeric: tabular-nums; white-space: nowrap; }
.log-level { font-weight: 600; font-size: 10.5px; color: var(--text-2); white-space: nowrap; }
.log-row.is-error .log-level { color: var(--danger); }
.log-row.is-warn .log-level { color: var(--warning); }
.log-row.is-debug .log-level, .log-row.is-trace .log-level { color: var(--text-3); }
.log-target { color: var(--primary-strong); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.log-message { color: var(--text-1); overflow-wrap: anywhere; white-space: pre-wrap; word-break: break-word; }
.log-repeat {
  font-size: 10.5px; font-weight: 600; color: var(--primary-strong); background: var(--primary-tint);
  border: 1px solid var(--primary-border); border-radius: 99px; padding: 0 5px; white-space: nowrap;
}
.log-empty {
  display: flex; align-items: center; justify-content: center; gap: 7px; min-height: 110px; padding: 18px;
  font-size: 12px; color: var(--text-3); text-align: center; flex-wrap: wrap;
}
.log-foot {
  display: flex; justify-content: space-between; gap: 10px; flex-wrap: wrap; margin-top: 6px;
  font-size: 11px; color: var(--text-3); font-variant-numeric: tabular-nums;
}
.clear-row {
  display: flex; align-items: center; justify-content: flex-end; gap: 7px; flex-wrap: wrap;
  margin-top: 8px; padding-top: 8px; border-top: 1px solid var(--border-subtle);
}
.clear-hint { flex: 1; min-width: 180px; font-size: 11.5px; line-height: 1.5; color: var(--text-2); }
.btn--danger-outline { color: var(--danger); border-color: var(--danger-border); }
.btn--danger-outline:hover:not(:disabled) { background: var(--danger-bg); border-color: var(--danger-border); }
.bundle-meta { display: flex; flex-wrap: wrap; gap: 5px; margin: 8px 0; }
.meta-chip {
  font-size: 11px; color: var(--text-2); background: var(--surface-subtle); border: 1px solid var(--border-subtle);
  border-radius: 99px; padding: 1px 8px; white-space: nowrap;
}
.file-list { border: 1px solid var(--border-subtle); border-radius: 7px; overflow: hidden; }
.file-list-title {
  padding: 6px 10px; font-size: 11px; font-weight: 600; color: var(--text-2);
  background: var(--surface-subtle); border-bottom: 1px solid var(--border-subtle);
}
.file-row {
  display: flex; align-items: center; gap: 7px; padding: 5px 10px; font-size: 11.5px; color: var(--text-2);
  border-top: 1px solid var(--border-subtle);
}
.file-list-title + .file-row { border-top: 0; }
.file-row .app-icon { color: var(--text-3); flex: none; }
.file-row.is-skipped { opacity: 0.6; }
.file-name {
  font-family: var(--font-mono); font-size: 11px; color: var(--text-1);
  overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; min-width: 0;
}
.file-size { font-variant-numeric: tabular-nums; white-space: nowrap; color: var(--text-2); }
.file-note { font-size: 11px; color: var(--text-3); white-space: nowrap; }
.bundle-none { margin: 0 0 8px; font-size: 11.5px; color: var(--text-3); }
.bundle-hint { margin: 8px 0 0; font-size: 11px; line-height: 1.6; color: var(--text-3); }
.diag-foot {
  flex: none; display: flex; align-items: center; justify-content: space-between; gap: 10px; flex-wrap: wrap;
  padding: 10px 20px 12px; border-top: 1px solid var(--border-subtle); background: var(--surface);
}
.foot-meta { font-size: 11px; color: var(--text-3); overflow-wrap: anywhere; min-width: 0; }
.foot-actions { display: flex; gap: 6px; flex: none; }
@media (max-width: 700px) {
  .diag-head { padding: 14px 8px 10px 14px; }
  .diag-body { padding: 12px 12px 4px; }
  .diag-section { padding: 10px 10px 11px; }
  .diag-foot { padding: 10px 12px 12px; }
  .log-row { grid-template-columns: 72px 38px minmax(0, 1fr) auto; gap: 6px; padding: 3px 8px; }
  .log-target { display: none; }
  .log-list { max-height: 220px; }
  .file-note { display: none; }
  .sec-actions { width: 100%; }
  .level-select { flex: 1; }
}
</style>
