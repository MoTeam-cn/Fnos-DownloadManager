<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import {
  mdiAlertCircleOutline, mdiAlertOutline, mdiCheckCircleOutline, mdiChevronRight, mdiClose, mdiContentCopy, mdiDeleteOutline,
  mdiFileCheckOutline, mdiFileDocumentOutline, mdiFolderOpenOutline, mdiFolderOutline, mdiInformationOutline,
  mdiLinkVariant, mdiLoading, mdiPause, mdiPlay, mdiRefresh, mdiRestart, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { useTaskActions } from '@/composables/useTaskActions';
import { fnosHostOnlyMessage, useFnosHost } from '@/composables/useFnosHost';
import { describeTaskError } from '@/utils/errors';
import { fileContextLabel, fileContextNote, fileContextPathList, fileContextTone } from '@/utils/fileContext';
import { formatBytes, formatEta, formatFullDateTime, formatSmartDateTime, formatSpeed, percentOf } from '@/utils/format';
import { categoryForTask, fileCategory, iconForCategory, iconForTask, kindLabel } from '@/utils/icons';
import { taskDisplayName } from '@/utils/task';
import { copyText } from '@/utils/clipboard';
import type { Task } from '@/types/api';

const route = useRoute();
const router = useRouter();
const tasks = useTasksStore();
const settings = useSettingsStore();
const ui = useUiStore();
const actions = useTaskActions();
const host = useFnosHost();

const panelRef = ref<HTMLElement | null>(null);
const bodyRef = ref<HTMLElement | null>(null);
const closeBtnRef = ref<HTMLButtonElement | null>(null);

const routeGid = computed(() => (typeof route.query.task === 'string' && route.query.task ? route.query.task : null));
const open = computed(() => routeGid.value !== null);
const task = computed(() => {
  const id = routeGid.value;
  if (!id) return undefined;
  // A magnet opened while its metadata was still fetching keeps the old metadata GID in the
  // URL; resolve it to the followed download (the real task) via metadataGid.
  return tasks.getTask(id) ?? tasks.tasks.find((t) => t.metadataGid === id);
});
/** Actual task GID (the followed download) — not a stale metadata GID in the URL. */
const gid = computed(() => task.value?.gid ?? routeGid.value);
const loading = computed(() => open.value && !task.value && (tasks.status === 'loading' || tasks.status === 'idle'));
const failedLoad = computed(() => open.value && !task.value && tasks.status === 'error');

const name = computed(() => (task.value ? taskDisplayName(task.value) : ''));
const isMeta = computed(() => !!task.value && task.value.metaPending === true && task.value.status === 'active');
const isConfirm = computed(() => !!task.value && task.value.awaitingConfirmation === true);
const percent = computed(() => {
  const t = task.value;
  if (!t) return 0;
  if (t.status === 'complete') return 100;
  return Math.min(99, Math.floor(percentOf(t.completedBytes, t.totalBytes)));
});
const percentFraction = computed(() => {
  const t = task.value;
  if (!t) return 0;
  if (t.status === 'complete') return 100;
  return Math.min(100, Math.max(0, percentOf(t.completedBytes, t.totalBytes)));
});
const pending = computed(() => (gid.value ? tasks.pendingGids[gid.value] === true : false));
const blocked = computed(() => !tasks.canMutate);
const errorText = computed(() => (task.value ? describeTaskError(task.value) : ''));

// 已完成任务：本地文件存在性（按需重新检查，不轮询）。
const fileContext = computed(() => (gid.value ? tasks.fileContexts[gid.value] ?? null : null));
const fileContextLoading = computed(() => (gid.value ? tasks.fileContextLoading[gid.value] === true : false));
const fileContextError = computed(() => (gid.value ? tasks.fileContextErrors[gid.value] ?? '' : ''));
const hostSupported = computed(() => host.hostSupported.value);
const hostChecked = computed(() => host.hostKind.value !== null);
const fileState = computed(() => {
  const tone = fileContextTone(fileContext.value, fileContextLoading.value, fileContextError.value);
  const label = fileContextLabel(fileContext.value, fileContextLoading.value, fileContextError.value);
  const note = fileContextNote(fileContext.value, fileContextLoading.value, fileContextError.value);
  const icon = tone === 'ok' ? mdiCheckCircleOutline
    : tone === 'danger' ? mdiAlertCircleOutline
      : tone === 'warn' ? mdiAlertOutline
        : tone === 'loading' ? mdiLoading : mdiInformationOutline;
  return { tone, label, note, icon };
});
const missingNames = computed(() => (fileContext.value && fileContext.value.status === 'partial' ? fileContextPathList(fileContext.value) : ''));
const fileExistsMap = computed(() => new Map((fileContext.value?.files ?? []).map((file) => [file.path, file.exists])));

function fileExistsInContext(file: { path: string }): boolean | null {
  const exists = fileExistsMap.value.get(file.path);
  return exists === undefined ? null : exists;
}

function fileActionTitle(kind: 'file' | 'manager' | 'details'): string {
  if (!hostChecked.value) return tr('正在检测 fnOS 宿主环境…');
  if (!hostSupported.value) return fnosHostOnlyMessage();
  if (fileContextLoading.value) return tr('正在检查任务文件…');
  const ctx = fileContext.value;
  if (!ctx) return fileContextError.value || tr('文件状态未知');
  if (kind === 'manager' && !ctx.fileManagerPath) return fileContextLabel(ctx);
  if (kind === 'file' && !ctx.openFilePath) return tr('仅单文件任务且文件存在时可用');
  if (kind === 'details' && !ctx.detailPaths.length) return fileContextLabel(ctx);
  return '';
}

function recheckFileContext(): void {
  if (gid.value) void tasks.loadFileContext(gid.value, true);
}

const statusInfo = computed<{ label: string; tone: string }>(() => {
  const t = task.value;
  if (!t) return { label: '', tone: 'muted' };
  if (isMeta.value) return { label: tr('获取元数据中'), tone: 'active' };
  if (isConfirm.value) return { label: tr('待确认文件'), tone: 'confirm' };
  switch (t.status) {
    case 'active': return { label: tr('下载中'), tone: 'active' };
    case 'waiting': return { label: tr('等待中'), tone: 'waiting' };
    case 'paused': return { label: tr('已暂停'), tone: 'paused' };
    case 'complete': return { label: tr('已完成'), tone: 'complete' };
    case 'error': return { label: tr('下载失败'), tone: 'error' };
    case 'removing': return { label: tr('正在移除'), tone: 'muted' };
    default: return { label: tr('未知状态'), tone: 'muted' };
  }
});

const canToggle = computed(() => {
  if (isConfirm.value) return false;
  const s = task.value?.status;
  return s === 'active' || s === 'waiting' || s === 'paused';
});
const toggleLabel = computed(() => (task.value?.status === 'paused' ? tr('继续') : tr('暂停')));

const showProgress = computed(() => !!task.value && !isMeta.value && !isConfirm.value && (task.value.status === 'active' || task.value.status === 'paused' || task.value.status === 'complete'));

const heroStats = computed<{ label: string; value: string }[]>(() => {
  const t = task.value;
  if (!t) return [];
  if (isMeta.value) return [];
  if (isConfirm.value) {
    return [
      { label: tr('文件数'), value: tr('{n} 个', { n: t.filesCount }) },
      { label: tr('总大小'), value: formatBytes(t.totalBytes) },
      { label: tr('来源类型'), value: kindLabel(t.kind) },
    ];
  }
  if (t.status === 'active') {
    return [
      { label: tr('下载速度'), value: formatSpeed(t.downloadSpeed) },
      { label: tr('剩余时间'), value: formatEta(t.etaSeconds).replace(/^剩余\s*/, '') },
      { label: tr('连接数'), value: `${t.connections}` },
    ];
  }
  if (t.status === 'paused') {
    return [
      { label: tr('已下载'), value: formatBytes(t.completedBytes) },
      { label: tr('剩余大小'), value: formatBytes(Math.max(0, t.totalBytes - t.completedBytes)) },
      { label: tr('总大小'), value: formatBytes(t.totalBytes) },
    ];
  }
  if (t.status === 'complete') {
    return [
      { label: tr('文件大小'), value: formatBytes(t.totalBytes) },
      { label: tr('完成时间'), value: formatSmartDateTime(t.completedAt) },
      { label: tr('文件数'), value: tr('{n} 个', { n: t.filesCount }) },
    ];
  }
  if (t.status === 'waiting') {
    return [
      { label: tr('队列位置'), value: tr('第 {n} 位', { n: t.queuePosition ?? '—' }) },
      { label: tr('并发上限'), value: settings.effective ? tr('{n} 个', { n: settings.effective.max_concurrent }) : '—' },
      { label: tr('总大小'), value: formatBytes(t.totalBytes) },
    ];
  }
  if (t.status === 'error') {
    return [
      { label: tr('已下载'), value: formatBytes(t.completedBytes) },
      { label: tr('文件大小'), value: formatBytes(t.totalBytes) },
      { label: tr('来源类型'), value: kindLabel(t.kind) },
    ];
  }
  return [];
});

const savePath = computed(() => {
  const t = task.value;
  if (!t) return '';
  const single = t.files.length <= 1 && t.kind !== 'torrent' && t.kind !== 'magnet';
  return single && t.name ? `${t.dir}/${t.name}` : t.dir;
});
const uris = computed(() => (task.value?.uris ?? []).filter((u) => !!u));
const files = computed(() => task.value?.files ?? []);
const removeLabel = computed(() => (isConfirm.value ? tr('取消并移除任务') : task.value?.status === 'complete' ? tr('移除记录') : tr('移除任务')));
const removeHint = computed(() => {
  if (isConfirm.value) return tr('不开始下载，并把这个待确认的磁链任务从列表移除');
  return task.value?.status === 'complete' ? tr('清除列表中的记录，保留已下载的文件') : tr('停止任务并从列表移除，保留已下载的文件');
});

function filePercent(file: { length: number; completedLength: number }): number {
  if (!file.length) return 0;
  return Math.min(100, Math.floor((file.completedLength / file.length) * 100));
}

async function copyValue(text: string | undefined, okMessage: string): Promise<void> {
  if (!text) return;
  const ok = await copyText(text);
  ui.pushToast(ok ? okMessage : tr('复制失败，请手动选择文本复制。'), { tone: ok ? 'success' : 'error', duration: 2400 });
}

// 记录关闭后应把焦点还给哪一行
let returnFocusGid: string | null = null;

// A magnet opened during metadata fetch used to show its metadata GID. Once resolved, the
// snapshot swaps to the followed download; rewrite the URL so refresh/close keep working.
watch(
  () => task.value?.gid,
  (realGid) => {
    if (realGid && routeGid.value && realGid !== routeGid.value) {
      returnFocusGid = realGid;
      void router.replace({ path: route.path, query: { ...route.query, task: realGid } });
    }
  },
  { immediate: true },
);

function closeDrawer(): void {
  if (!open.value) return;
  if (ui.drawerPushed) {
    ui.setDrawerPushed(false);
    router.back();
  } else {
    const q = { ...route.query };
    delete q.task;
    void router.replace({ query: q });
  }
}

watch(open, async (isOpen, wasOpen) => {
  if (isOpen) {
    returnFocusGid = tasks.lastFocusedGid ?? gid.value;
    await nextTick();
    if (bodyRef.value) bodyRef.value.scrollTop = 0;
    panelRef.value?.focus({ preventScroll: true });
  } else if (wasOpen) {
    if (ui.drawerPushed) ui.setDrawerPushed(false);
    const target = returnFocusGid;
    returnFocusGid = null;
    await nextTick();
    if (target) {
      const row = document.querySelector<HTMLElement>(`[data-task-gid="${target}"]`);
      row?.focus({ preventScroll: false });
    }
  }
});

watch(gid, async (value) => {
  if (value) {
    await nextTick();
    if (bodyRef.value) bodyRef.value.scrollTop = 0;
    panelRef.value?.focus({ preventScroll: true });
  }
});

// 打开抽屉 / 任务完成时强制重查文件状态；打开动作前还会再取一次，绝不使用渲染时的旧路径。
watch(
  () => [gid.value, task.value?.status] as const,
  ([currentGid, status]) => {
    if (currentGid && status === 'complete') void tasks.loadFileContext(currentGid, true);
  },
  { immediate: true },
);

function overlayActive(): boolean {
  return !!document.querySelector('.v-overlay-container .v-overlay--active');
}

function onWindowKeydown(event: KeyboardEvent): void {
  if (!open.value) return;
  if (overlayActive()) return;
  if (event.key === 'Escape') {
    event.preventDefault();
    event.stopPropagation();
    closeDrawer();
    return;
  }
  if (event.key !== 'Tab') return;
  const panel = panelRef.value;
  if (!panel) return;
  const nodes = Array.from(panel.querySelectorAll<HTMLElement>('button:not([disabled]), [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'))
    .filter((el) => el.offsetParent !== null);
  if (!nodes.length) { event.preventDefault(); panel.focus(); return; }
  const first = nodes[0];
  const last = nodes[nodes.length - 1];
  const active = document.activeElement as HTMLElement | null;
  if (event.shiftKey) {
    if (active === first || active === panel || !panel.contains(active)) { event.preventDefault(); last.focus(); }
  } else if (active === last) {
    event.preventDefault(); first.focus();
  }
}

onMounted(() => { document.addEventListener('keydown', onWindowKeydown, true); void host.detect(); });
onBeforeUnmount(() => { document.removeEventListener('keydown', onWindowKeydown, true); });

void iconForTask;
void categoryForTask;
</script>

<template>
  <Teleport to="body">
    <Transition name="sheet-backdrop">
      <div v-if="open" class="sheet-backdrop" aria-hidden="true" @click="closeDrawer" />
    </Transition>
    <Transition name="sheet-slide">
      <aside
        v-if="open" ref="panelRef" class="task-sheet" tabindex="-1" role="dialog" aria-modal="true"
        aria-labelledby="task-sheet-title"
      >
        <div class="sheet-topbar">
          <span class="sheet-grip" aria-hidden="true" />
          <span v-if="task" class="status-badge" :class="`tone-${statusInfo.tone}`">
            <span class="status-dot" aria-hidden="true" />{{ statusInfo.label }}
          </span>
          <span v-else class="sheet-topbar-label">{{ $t('任务详情') }}</span>
          <span class="sheet-topbar-spacer" />
          <button ref="closeBtnRef" type="button" class="icon-btn sheet-close" :aria-label="$t('关闭任务详情')" :title="$t('关闭（Esc）')" @click="closeDrawer">
            <AppIcon :path="mdiClose" :size="20" />
          </button>
        </div>

        <div ref="bodyRef" class="sheet-body">
          <!-- 加载 / 找不到 -->
          <div v-if="!task" class="sheet-missing">
            <template v-if="loading">
              <AppIcon :path="mdiLoading" :size="24" class="icon-spin" />
              <h2 id="task-sheet-title">{{ $t('正在读取任务…') }}</h2>
            </template>
            <template v-else>
              <span class="missing-icon"><AppIcon :path="mdiAlertOutline" :size="24" /></span>
              <h2 id="task-sheet-title">{{ failedLoad ? $t('暂时无法读取任务') : $t('任务不存在或已被移除') }}</h2>
              <p>{{ failedLoad ? (tasks.loadError || $t('与 NAS 的连接可能已断开，请稍后重试。')) : $t('它可能已经被删除，或者这个链接已经过期。') }}</p>
              <div class="missing-actions">
                <button v-if="failedLoad" type="button" class="btn btn--primary" @click="tasks.refresh()">{{ $t('重试') }}</button>
                <button type="button" class="btn" @click="closeDrawer">{{ $t('关闭') }}</button>
              </div>
            </template>
          </div>

          <template v-else>
            <!-- 标题 -->
            <header class="sheet-title-block">
              <div class="sheet-title-row">
                <span class="sheet-file-icon" :class="`cat-${categoryForTask(task)}`" aria-hidden="true">
                  <AppIcon :path="iconForTask(task)" :size="22" />
                </span>
                <div class="sheet-title-text">
                  <h2 id="task-sheet-title" class="sheet-title">{{ name }}</h2>
                  <p class="sheet-sub">{{ kindLabel(task.kind) }}<template v-if="task.filesCount > 1"> · {{ $t('{n} 个文件', { n: task.filesCount }) }}</template></p>
                </div>
              </div>
            </header>

            <!-- 主进度区 -->
            <section v-if="task.status === 'error'" class="hero hero-error" :aria-label="$t('失败原因')">
              <div class="error-head">
                <span class="error-badge"><AppIcon :path="mdiAlertOutline" :size="18" /></span>
                <div>
                  <div class="error-title">{{ $t('下载失败') }}</div>
                  <p class="error-detail">{{ errorText }}</p>
                </div>
              </div>
              <p class="hero-note">{{ $t('修复下载源或磁盘空间后可以重试；重试会把任务重新加入队列，不会删除已下载的部分。') }}</p>
            </section>

            <section v-else-if="isMeta" class="hero hero-meta" :aria-label="$t('正在获取元数据')">
              <div class="meta-line"><AppIcon :path="mdiLoading" :size="20" class="icon-spin" /> <span>{{ $t('正在获取元数据…') }}</span></div>
              <p class="hero-note">{{ $t('磁力链接需要先从 DHT / Tracker 取回种子元数据，之后才会显示真实文件名、大小与进度。') }}</p>
            </section>

            <section v-else-if="isConfirm" class="hero hero-confirm" :aria-label="$t('等待确认文件')">
              <div class="meta-line"><AppIcon :path="mdiFileCheckOutline" :size="20" /> <span>{{ $t('文件列表已就绪，确认后开始下载') }}</span></div>
              <p class="hero-note">{{ $t('磁链元数据已解析完成，共 {files} 个文件、{size}。请选择要下载的文件；', { files: task.filesCount, size: formatBytes(task.totalBytes) }) }}<strong>{{ $t('确认前不会下载任何内容') }}</strong>{{ $t('。') }}</p>
              <div class="confirm-actions">
                <button type="button" class="btn btn--primary sheet-primary" :disabled="blocked || pending" @click="actions.openMagnetConfirm(task)">
                  <AppIcon :path="mdiFileCheckOutline" :size="16" /> {{ $t('选择文件并确认') }}
                </button>
                <button type="button" class="btn" :disabled="blocked || pending" @click="actions.askDelete('remove', [task.gid], 'drawer')">
                  {{ $t('取消并移除') }}
                </button>
              </div>
            </section>

            <section v-else-if="task.status === 'waiting'" class="hero" :aria-label="$t('排队信息')">
              <div class="hero-line">
                <span class="hero-state">{{ $t('排队中') }}</span>
                <span class="hero-size">{{ formatBytes(task.totalBytes) }}</span>
              </div>
              <p class="hero-note">{{ $t('当前排在第 {n} 位。有任务完成、暂停，或并发上限调整后会自动开始。', { n: task.queuePosition ?? '—' }) }}</p>
            </section>

            <section v-else-if="showProgress" class="hero" :aria-label="$t('下载进度')">
              <div class="hero-line">
                <span class="hero-pct">{{ task.status === 'complete' ? '100' : percent }}<span class="hero-unit">%</span></span>
                <span class="hero-size">{{ formatBytes(task.completedBytes) }} / {{ formatBytes(task.totalBytes) }}</span>
              </div>
              <div
                class="hero-bar" role="progressbar" :aria-valuenow="percentFraction" aria-valuemin="0" aria-valuemax="100"
                :aria-label="$t('{name} 下载进度', { name })"
              >
                <div class="hero-fill" :class="{ 'is-complete': task.status === 'complete', 'is-paused': task.status === 'paused' }" :style="{ width: `${percentFraction}%` }" />
              </div>
            </section>

            <div v-if="heroStats.length" class="hero-stats">
              <div v-for="stat in heroStats" :key="stat.label" class="hstat">
                <span class="hstat-label">{{ stat.label }}</span>
                <span class="hstat-value">{{ stat.value }}</span>
              </div>
            </div>

            <!-- 操作 -->
            <div class="sheet-actions">
              <button
                v-if="canToggle" type="button" class="btn btn--primary sheet-primary"
                :disabled="blocked || pending" :title="blocked ? tr('下载引擎暂不可用，无法操作') : undefined"
                @click="actions.togglePause(task)"
              >
                <AppIcon :path="pending ? mdiLoading : task.status === 'paused' ? mdiPlay : mdiPause" :size="17" :class="{ 'icon-spin': pending }" />
                {{ pending ? $t('处理中…') : toggleLabel }}
              </button>
              <button
                v-if="task.status === 'error'" type="button" class="btn btn--primary sheet-primary"
                :disabled="blocked || pending" @click="actions.retry(task)"
              >
                <AppIcon :path="pending ? mdiLoading : mdiRestart" :size="17" :class="{ 'icon-spin': pending }" />
                {{ pending ? $t('重试中…') : $t('重试') }}
              </button>
              <button
                type="button" class="btn" :disabled="!uris.length" @click="actions.copySource(task)"
                :title="uris.length ? tr('复制源链接') : tr('这个任务没有可复制的源链接')"
              >
                <AppIcon :path="mdiLinkVariant" :size="16" /> {{ $t('复制源链接') }}
              </button>
              <button type="button" class="btn" @click="actions.copyPath(task)">
                <AppIcon :path="mdiFolderOutline" :size="16" /> {{ $t('复制保存路径') }}
              </button>
            </div>

            <!-- 本地文件（已完成任务） -->
            <section v-if="task.status === 'complete'" class="sheet-section" aria-labelledby="sheet-local-files-title">
              <h3 id="sheet-local-files-title" class="section-title">{{ $t('本地文件') }}</h3>
              <div class="file-context" :class="'tone-' + fileState.tone">
                <div class="file-context-head">
                  <AppIcon :path="fileState.icon" :size="16" :class="{ 'icon-spin': fileState.tone === 'loading' }" />
                  <span class="file-context-label">{{ fileState.label }}</span>
                  <button
                    type="button" class="icon-btn file-context-recheck" :aria-label="$t('重新检查本地文件')" :title="$t('重新检查本地文件')"
                    :disabled="fileContextLoading" @click="recheckFileContext"
                  >
                    <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': fileContextLoading }" />
                  </button>
                </div>
                <p v-if="fileState.note" class="file-context-note">{{ fileState.note }}</p>
                <p v-if="missingNames" class="file-context-missing" :title="fileContext?.missingFiles.join('\n')">{{ $t('缺失：') }}{{ missingNames }}</p>
                <div class="file-context-actions">
                  <button
                    v-if="fileContext?.openFilePath" type="button" class="btn btn--sm file-action-btn"
                    :disabled="!hostSupported || fileContextLoading" :title="fileActionTitle('file')"
                    @click="actions.openTaskFile(task)"
                  >
                    <AppIcon :path="mdiFileDocumentOutline" :size="15" /> {{ $t('打开文件') }}
                  </button>
                  <button
                    type="button" class="btn btn--sm file-action-btn"
                    :disabled="!hostSupported || fileContextLoading || !fileContext?.fileManagerPath" :title="fileActionTitle('manager')"
                    @click="actions.openTaskFileManager(task)"
                  >
                    <AppIcon :path="mdiFolderOpenOutline" :size="15" /> {{ $t('在文件管理器中打开') }}
                  </button>
                  <button
                    v-if="fileContext?.detailPaths.length" type="button" class="btn btn--sm file-action-btn"
                    :disabled="!hostSupported || fileContextLoading" :title="fileActionTitle('details')"
                    @click="actions.showTaskFileDetails(task)"
                  >
                    <AppIcon :path="mdiInformationOutline" :size="15" /> {{ $t('文件详情') }}
                  </button>
                </div>
                <p v-if="hostChecked && !hostSupported" class="file-context-host">{{ $t('打开文件需要在 fnOS 桌面端或手机 App 内使用；当前为独立浏览器页面。') }}</p>
              </div>
            </section>

            <!-- 信息 -->
            <section class="sheet-section" aria-labelledby="sheet-info-title">
              <h3 id="sheet-info-title" class="section-title">{{ $t('任务信息') }}</h3>
              <dl class="info-list">
                <div class="info-row">
                  <dt>{{ $t('保存目录') }}</dt>
                  <dd class="mono-wrap">{{ task.dir }}</dd>
                  <button type="button" class="icon-btn info-copy" :aria-label="$t('复制保存目录')" :title="$t('复制保存目录')" @click="copyValue(task.dir, tr('已复制路径'))">
                    <AppIcon :path="mdiContentCopy" :size="15" />
                  </button>
                </div>
                <div class="info-row">
                  <dt>{{ $t('保存路径') }}</dt>
                  <dd class="mono-wrap">{{ savePath }}</dd>
                  <button type="button" class="icon-btn info-copy" :aria-label="$t('复制保存路径')" :title="$t('复制保存路径')" @click="copyValue(savePath, tr('已复制路径'))">
                    <AppIcon :path="mdiContentCopy" :size="15" />
                  </button>
                </div>
                <div class="info-row">
                  <dt>{{ $t('大小') }}</dt>
                  <dd>{{ task.totalBytes > 0 ? formatBytes(task.totalBytes) : '—' }}</dd>
                  <span />
                </div>
                <div class="info-row">
                  <dt>{{ $t('已下载') }}</dt>
                  <dd>{{ formatBytes(task.completedBytes) }}<span class="info-sub"> · {{ task.status === 'complete' ? 100 : percent }}%</span></dd>
                  <span />
                </div>
                <div class="info-row">
                  <dt>{{ $t('连接数') }}</dt>
                  <dd>{{ task.connections > 0 ? $t('{n} 个连接', { n: task.connections }) : '—' }}</dd>
                  <span />
                </div>
                <div class="info-row">
                  <dt>GID</dt>
                  <dd><code class="gid-code">{{ task.gid }}</code></dd>
                  <button type="button" class="icon-btn info-copy" :aria-label="$t('复制 GID')" :title="$t('复制 GID')" @click="actions.copyGid(task)">
                    <AppIcon :path="mdiContentCopy" :size="15" />
                  </button>
                </div>
                <div class="info-row">
                  <dt>{{ $t('加入时间') }}</dt>
                  <dd :title="formatFullDateTime(task.addedAt)">{{ formatFullDateTime(task.addedAt) }}</dd>
                  <span />
                </div>
                <div v-if="task.completedAt" class="info-row">
                  <dt>{{ $t('完成时间') }}</dt>
                  <dd :title="formatFullDateTime(task.completedAt)">{{ formatFullDateTime(task.completedAt) }}</dd>
                  <span />
                </div>
                <div class="info-row">
                  <dt>{{ $t('来源') }}</dt>
                  <dd>{{ kindLabel(task.kind) }}</dd>
                  <span />
                </div>
              </dl>
            </section>

            <!-- 源链接 -->
            <section v-if="uris.length" class="sheet-section" aria-labelledby="sheet-uri-title">
              <h3 id="sheet-uri-title" class="section-title">{{ $t('源链接') }}</h3>
              <div v-for="(uri, idx) in uris.slice(0, 3)" :key="idx" class="uri-row">
                <code class="uri-text">{{ uri }}</code>
                <button type="button" class="icon-btn info-copy" :aria-label="$t('复制源链接')" :title="$t('复制源链接')" @click="copyValue(uri, tr('已复制源链接'))">
                  <AppIcon :path="mdiContentCopy" :size="15" />
                </button>
              </div>
              <p v-if="uris.length > 3" class="section-note">{{ $t('另有 {n} 条源链接未显示。', { n: uris.length - 3 }) }}</p>
            </section>

            <!-- 文件列表 -->
            <section v-if="files.length" class="sheet-section" aria-labelledby="sheet-files-title">
              <h3 id="sheet-files-title" class="section-title">{{ $t('文件') }} <span class="section-count">{{ files.length }}</span></h3>
              <div class="files-list">
                <div v-for="file in files" :key="file.index" class="file-row" :class="{ 'is-skipped': file.selected === false }" :title="file.path">
                  <AppIcon :path="iconForCategory(fileCategory(file.name))" :size="16" class="file-row-icon" />
                  <span class="file-row-name">{{ file.name }}</span>
                  <AppIcon
                    v-if="fileExistsInContext(file) !== null" :path="fileExistsInContext(file) ? mdiCheckCircleOutline : mdiAlertCircleOutline"
                    :size="13" class="file-row-state" :class="fileExistsInContext(file) ? 'is-ok' : 'is-missing'"
                    :title="fileExistsInContext(file) ? tr('文件存在') : tr('文件不存在')"
                  />
                  <span v-if="file.selected === false" class="file-row-skip">{{ $t('未选择') }}</span>
                  <span v-else-if="filePercent(file) < 100" class="file-row-pct">{{ filePercent(file) }}%</span>
                  <span class="file-row-size">{{ formatBytes(file.length) }}</span>
                </div>
              </div>
            </section>

            <!-- 危险操作 -->
            <section class="sheet-section sheet-danger" aria-labelledby="sheet-danger-title">
              <h3 id="sheet-danger-title" class="section-title">{{ $t('移除与删除') }}</h3>
              <button type="button" class="danger-row" :disabled="blocked" @click="actions.askDelete('remove', [task.gid], 'drawer')">
                <span class="danger-row-text">
                  <span class="danger-row-title">{{ removeLabel }}</span>
                  <span class="danger-row-hint">{{ removeHint }}</span>
                </span>
                <AppIcon :path="mdiDeleteOutline" :size="18" />
              </button>
              <button type="button" class="danger-row is-danger" :disabled="blocked" @click="actions.askDelete('delete', [task.gid], 'drawer')">
                <span class="danger-row-text">
                  <span class="danger-row-title">{{ $t('删除任务和文件…') }}</span>
                  <span class="danger-row-hint">{{ $t('永久删除任务和磁盘上的文件，无法恢复') }}</span>
                </span>
                <AppIcon :path="mdiTrashCanOutline" :size="18" />
              </button>
            </section>
          </template>
        </div>
      </aside>
    </Transition>
  </Teleport>
</template>

<style scoped lang="scss">
.sheet-backdrop { position: fixed; inset: 0; background: rgba(10, 14, 18, 0.32); z-index: 1100; }
:global([data-theme='dark']) .sheet-backdrop { background: rgba(0, 0, 0, 0.5); }
.task-sheet {
  position: fixed; top: 0; right: 0; bottom: 0; width: min(420px, 100vw); z-index: 1101;
  display: flex; flex-direction: column; background: var(--surface); color: var(--text-1);
  border-left: 1px solid var(--border); box-shadow: -12px 0 40px rgba(10, 20, 28, 0.14);
  outline: none;
}
.task-sheet:focus-visible { outline: none; }
.sheet-topbar { flex: none; display: flex; align-items: center; gap: 8px; min-height: 52px; padding: 6px 10px 6px 20px; border-bottom: 1px solid var(--border-subtle); position: relative; }
.sheet-grip { display: none; }
.sheet-topbar-label { font-size: 13px; font-weight: 600; color: var(--text-1); }
.sheet-topbar-spacer { flex: 1; }
.sheet-close { width: 34px; height: 34px; color: var(--text-2); }
.sheet-close:hover { background: var(--hover); color: var(--text-1); }
.status-badge { display: inline-flex; align-items: center; gap: 6px; height: 24px; padding: 0 9px; border-radius: 99px; font-size: 12px; font-weight: 550; white-space: nowrap; border: 1px solid transparent; }
.status-dot { width: 6px; height: 6px; border-radius: 50%; background: currentColor; }
.status-badge.tone-active { color: var(--primary-strong); background: var(--primary-tint); border-color: var(--primary-border); }
.status-badge.tone-waiting { color: var(--text-2); background: var(--surface-subtle); border-color: var(--border); }
.status-badge.tone-paused { color: var(--text-2); background: var(--surface-subtle); border-color: var(--border); }
.status-badge.tone-complete { color: var(--success-text); background: var(--success-bg); border-color: var(--success-border); }
.status-badge.tone-error { color: var(--danger); background: var(--danger-bg); border-color: var(--danger-border); }
.status-badge.tone-muted { color: var(--text-3); background: var(--surface-subtle); border-color: var(--border); }
.status-badge.tone-confirm { color: var(--warn-text); background: var(--warn-bg); border-color: var(--warn-border); }
.sheet-body { flex: 1; min-height: 0; overflow-y: auto; padding: 18px 20px calc(24px + env(safe-area-inset-bottom)); overscroll-behavior: contain; }
.sheet-title-block { margin-bottom: 16px; }
.sheet-title-row { display: flex; align-items: flex-start; gap: 11px; }
.sheet-file-icon { width: 38px; height: 38px; flex: none; border-radius: 8px; background: var(--icon-bg); color: var(--text-2); display: inline-flex; align-items: center; justify-content: center; margin-top: 1px; }
.sheet-file-icon.cat-video { color: var(--icon-video); }
.sheet-file-icon.cat-audio { color: var(--icon-audio); }
.sheet-file-icon.cat-archive { color: var(--icon-archive); }
.sheet-file-icon.cat-disc { color: var(--icon-disc); }
.sheet-file-icon.cat-document { color: var(--icon-doc); }
.sheet-file-icon.cat-magnet, .sheet-file-icon.cat-torrent { color: var(--primary-strong); }
.sheet-title-text { min-width: 0; }
.sheet-title { margin: 0; font-size: 16px; font-weight: 620; line-height: 1.42; color: var(--text-1); overflow-wrap: anywhere; word-break: break-word; letter-spacing: -0.005em; }
.sheet-sub { margin: 4px 0 0; font-size: 12px; color: var(--text-3); }
.hero { margin-bottom: 14px; }
.hero-line { display: flex; align-items: baseline; justify-content: space-between; gap: 10px; margin-bottom: 9px; }
.hero-pct { font-size: 32px; line-height: 1.05; font-weight: 640; letter-spacing: -0.025em; color: var(--text-1); font-variant-numeric: tabular-nums; }
.hero-unit { font-size: 17px; font-weight: 550; color: var(--text-2); margin-left: 1px; }
.hero-state { font-size: 25px; line-height: 1.2; font-weight: 640; letter-spacing: -0.02em; color: var(--text-1); }
.hero-size { font-size: 12.5px; color: var(--text-2); font-variant-numeric: tabular-nums; white-space: nowrap; }
.hero-bar { height: 6px; border-radius: 99px; background: var(--progress-track); overflow: hidden; }
.hero-fill { height: 100%; border-radius: 99px; background: var(--primary); transition: width 900ms linear; }
.hero-fill.is-complete { background: var(--success); }
.hero-fill.is-paused { background: var(--progress-muted); }
.hero-note { margin: 9px 0 0; font-size: 12.5px; line-height: 1.6; color: var(--text-2); }
.hero-error { border: 1px solid var(--danger-border); background: var(--danger-bg); border-radius: 8px; padding: 11px 12px; }
.error-head { display: flex; align-items: flex-start; gap: 9px; }
.error-badge { width: 28px; height: 28px; border-radius: 6px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface); color: var(--danger); flex: none; }
.error-title { font-size: 12.5px; font-weight: 650; color: var(--danger); line-height: 28px; }
.error-detail { margin: 3px 0 0; font-size: 12.5px; line-height: 1.6; color: var(--danger-text); overflow-wrap: anywhere; }
.hero-error .hero-note { color: var(--danger-text); opacity: 0.9; }
.hero-meta { border: 1px dashed var(--border-strong); border-radius: 8px; padding: 12px; }
.meta-line { display: flex; align-items: center; gap: 8px; font-size: 13.5px; font-weight: 550; color: var(--text-1); }
.meta-line .app-icon { color: var(--primary); }
.hero-confirm { border: 1px dashed var(--primary-border); background: var(--primary-tint); border-radius: 8px; padding: 12px; }
.hero-confirm strong { font-weight: 600; color: var(--text-1); }
.confirm-actions { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; margin-top: 11px; }
.confirm-actions .btn { height: 34px; }
.confirm-actions .btn:not(.btn--primary) { background: var(--surface); }
.hero-stats { display: grid; grid-auto-flow: column; grid-auto-columns: minmax(0, 1fr); border: 1px solid var(--border-subtle); border-radius: 8px; background: var(--surface-subtle); padding: 10px 0; margin-bottom: 14px; }
.hstat { display: flex; flex-direction: column; gap: 3px; padding: 0 12px; min-width: 0; border-right: 1px solid var(--border-subtle); }
.hstat:last-child { border-right: 0; }
.hstat-label { font-size: 11px; color: var(--text-3); white-space: nowrap; }
.hstat-value { font-size: 12.5px; font-weight: 600; color: var(--text-1); font-variant-numeric: tabular-nums; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.sheet-actions { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; margin-bottom: 18px; }
.sheet-actions .btn { height: 34px; }
.sheet-primary { min-width: 86px; justify-content: center; }
.sheet-section { padding-top: 15px; border-top: 1px solid var(--border-subtle); margin-top: 15px; }
.section-title { margin: 0 0 8px; font-size: 12px; font-weight: 600; color: var(--text-2); letter-spacing: 0.01em; }
.section-count { margin-left: 4px; color: var(--text-3); font-weight: 500; font-variant-numeric: tabular-nums; }
.section-note { margin: 6px 0 0; font-size: 12px; color: var(--text-3); }
.file-context { border: 1px solid var(--border-subtle); border-radius: 8px; background: var(--surface-subtle); padding: 10px 11px; }
.file-context.tone-danger { border-color: var(--danger-border); background: var(--danger-bg); }
.file-context.tone-warn { border-color: var(--warn-border); background: var(--warn-bg); }
.file-context-head { display: flex; align-items: center; gap: 6px; font-size: 12.5px; font-weight: 600; line-height: 1.4; color: var(--text-1); min-width: 0; }
.file-context-label { min-width: 0; overflow-wrap: anywhere; }
.file-context.tone-ok .file-context-head { color: var(--success-text); }
.file-context.tone-warn .file-context-head { color: var(--warn-text); }
.file-context.tone-danger .file-context-head { color: var(--danger); }
.file-context.tone-muted .file-context-head { color: var(--text-2); }
.file-context-recheck { margin-left: auto; width: 24px; height: 24px; flex: none; color: var(--text-3); }
.file-context-recheck:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.file-context-recheck:disabled { opacity: 0.5; cursor: default; }
.file-context-note { margin: 4px 0 0; font-size: 12px; line-height: 1.55; color: var(--text-2); overflow-wrap: anywhere; }
.file-context.tone-danger .file-context-note { color: var(--danger-text); }
.file-context-missing { margin: 4px 0 0; font-size: 11.5px; line-height: 1.5; color: var(--text-3); overflow-wrap: anywhere; }
.file-context-actions { display: flex; flex-wrap: wrap; gap: 6px; margin-top: 8px; }
.file-context-actions .btn { height: 30px; font-size: 12px; padding: 0 9px; gap: 5px; }
.file-context-actions .btn:disabled { opacity: 0.5; cursor: default; }
.file-context-host { margin: 6px 0 0; font-size: 11.5px; line-height: 1.5; color: var(--text-3); }
.info-list { margin: 0; }
.info-row { display: grid; grid-template-columns: 72px minmax(0, 1fr) 26px; align-items: start; gap: 8px; padding: 5px 0; font-size: 12.5px; line-height: 1.55; min-height: 30px; }
.info-row dt { color: var(--text-3); }
.info-row dd { margin: 0; color: var(--text-2); min-width: 0; overflow-wrap: anywhere; }
.info-sub { color: var(--text-3); }
.mono-wrap { font-variant-numeric: tabular-nums; overflow-wrap: anywhere; word-break: break-word; }
.gid-code { font-family: var(--font-mono); font-size: 11.5px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); padding: 1px 5px; border-radius: 4px; color: var(--text-2); }
.info-copy { width: 26px; height: 26px; color: var(--text-3); margin-top: -2px; }
.info-copy:hover { color: var(--text-1); background: var(--hover); }
.uri-row { display: flex; align-items: flex-start; gap: 6px; padding: 6px 8px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 6px; margin-bottom: 5px; }
.uri-text { flex: 1; min-width: 0; font-family: var(--font-mono); font-size: 11px; line-height: 1.55; color: var(--text-2); word-break: break-all; overflow-wrap: anywhere; }
.files-list { border: 1px solid var(--border-subtle); border-radius: 6px; max-height: 300px; overflow-y: auto; }
.file-row { display: flex; align-items: center; gap: 7px; padding: 7px 9px; font-size: 12px; color: var(--text-1); border-bottom: 1px solid var(--border-subtle); min-width: 0; }
.file-row:last-child { border-bottom: 0; }
.file-row-icon { color: var(--text-3); flex: none; }
.file-row-name { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.file-row-pct { flex: none; font-size: 11px; color: var(--text-3); font-variant-numeric: tabular-nums; }
.file-row-size { flex: none; font-size: 11.5px; color: var(--text-3); font-variant-numeric: tabular-nums; margin-left: 4px; }
.file-row-state { flex: none; color: var(--text-3); }
.file-row-state.is-ok { color: var(--success); }
.file-row-state.is-missing { color: var(--danger); }
.file-row-skip { flex: none; font-size: 10.5px; line-height: 17px; padding: 0 6px; border-radius: 99px; color: var(--warn-text); background: var(--warn-bg); border: 1px solid var(--warn-border); }
.file-row.is-skipped .file-row-name, .file-row.is-skipped .file-row-icon { opacity: 0.55; }
.sheet-danger { margin-bottom: 4px; }
.danger-row { display: flex; align-items: center; justify-content: space-between; gap: 10px; width: 100%; text-align: left; padding: 8px 9px; margin: 0 -9px; border: 0; background: transparent; border-radius: 6px; color: var(--text-1); cursor: pointer; font-family: inherit; }
.danger-row:hover { background: var(--hover); }
.danger-row:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.danger-row:disabled { opacity: 0.45; cursor: default; }
.danger-row .app-icon { color: var(--text-3); flex: none; }
.danger-row-text { display: flex; flex-direction: column; gap: 2px; min-width: 0; }
.danger-row-title { font-size: 12.5px; font-weight: 550; }
.danger-row-hint { font-size: 11.5px; color: var(--text-3); line-height: 1.45; }
.danger-row.is-danger .danger-row-title, .danger-row.is-danger .app-icon { color: var(--danger); }
.danger-row.is-danger:hover { background: var(--danger-bg); }
.sheet-missing { display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; min-height: 60%; gap: 7px; padding: 24px 8px; }
.sheet-missing h2 { margin: 2px 0 0; font-size: 15px; font-weight: 600; }
.sheet-missing p { margin: 0; font-size: 12.5px; line-height: 1.6; color: var(--text-3); max-width: 280px; }
.sheet-missing > .app-icon { color: var(--primary); }
.missing-icon { width: 44px; height: 44px; border-radius: 50%; background: var(--surface-subtle); border: 1px solid var(--border-subtle); display: inline-flex; align-items: center; justify-content: center; color: var(--text-3); }
.missing-actions { display: flex; gap: 8px; margin-top: 8px; }

/* 动效 */
.sheet-backdrop-enter-active, .sheet-backdrop-leave-active { transition: opacity 170ms ease; }
.sheet-backdrop-enter-from, .sheet-backdrop-leave-to { opacity: 0; }
.sheet-slide-enter-active, .sheet-slide-leave-active { transition: transform 190ms cubic-bezier(0.22, 0.8, 0.3, 1), opacity 150ms ease; }
.sheet-slide-enter-from, .sheet-slide-leave-to { transform: translateX(18px); opacity: 0.5; }

@media (max-width: 640px) {
  .task-sheet { top: auto; left: 0; right: 0; bottom: 0; width: 100%; max-height: 90dvh; height: auto; border-left: 0; border-top: 1px solid var(--border); border-radius: 14px 14px 0 0; box-shadow: 0 -12px 40px rgba(10, 20, 28, 0.2); }
  .sheet-topbar { padding: 12px 10px 8px 18px; min-height: 48px; }
  .sheet-grip { display: block; position: absolute; top: 6px; left: 50%; transform: translateX(-50%); width: 34px; height: 4px; border-radius: 99px; background: var(--border-strong); }
  .sheet-body { padding: 12px 18px calc(20px + env(safe-area-inset-bottom)); }
  .sheet-slide-enter-from, .sheet-slide-leave-to { transform: translateY(32px); opacity: 0.6; }
  .hero-pct { font-size: 28px; }
}
@media (prefers-reduced-motion: reduce) {
  .sheet-backdrop-enter-active, .sheet-backdrop-leave-active, .sheet-slide-enter-active, .sheet-slide-leave-active { transition: none; }
  .hero-fill { transition: none; }
}
</style>
