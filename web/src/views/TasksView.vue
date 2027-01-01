<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { VList, VListItem, VMenu, VVirtualScroll } from 'vuetify/components';
import {
  mdiAlertCircleOutline, mdiAlertOutline, mdiArrowDown, mdiArrowUp, mdiCheckCircleOutline, mdiChevronDown, mdiClose,
  mdiDatabaseSearchOutline, mdiDeleteOutline, mdiDotsVertical, mdiFileSearchOutline, mdiFolderPlusOutline, mdiLoading, mdiMagnify, mdiPause, mdiPlay, mdiPlus, mdiRefresh, mdiRestart, mdiSort,
  mdiTrashCanOutline, mdiTrayArrowDown,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import AppCheck from '@/components/AppCheck.vue';
import TaskRow from '@/components/TaskRow.vue';
import TaskMobileList from '@/components/TaskMobileList.vue';
import BulkBar from '@/components/BulkBar.vue';
import ResultBanner from '@/components/ResultBanner.vue';
import UnfinishedExportDialog from '@/components/UnfinishedExportDialog.vue';
import TaskMetaRecheckDialog from '@/components/TaskMetaRecheckDialog.vue';
import LocalFilesExportDialog from '@/components/LocalFilesExportDialog.vue';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { useTaskActions } from '@/composables/useTaskActions';
import { useFnosDirectoryPicker } from '@/composables/useFnosDirectoryPicker';
import { useMobileLayout } from '@/composables/useMobileLayout';
import {
  FILTER_LABELS, SORT_KEYS, TASK_FILTERS, sortLabelFor, taskDisplayName, totalSize as calcTotalSize,
} from '@/utils/task';
import { formatBytes, formatClock, formatSmartDateTime, formatSpeed } from '@/utils/format';
import { copyText } from '@/utils/clipboard';
import { collectFailedFiles, formatUnfinishedExport } from '@/utils/unfinished';
import type { SortKey, Task, TaskFilter, TaskView } from '@/types/api';

const route = useRoute();
const router = useRouter();
const tasks = useTasksStore();
const settings = useSettingsStore();
const { picking: dirPicking, pickDirectory } = useFnosDirectoryPicker();
const ui = useUiStore();
const actions = useTaskActions();
const isMobile = useMobileLayout();
const listPanelRef = ref<HTMLElement | null>(null);
const showUnfinishedExport = ref(false);
const showMetaRecheck = ref(false);
const showLocalFiles = ref(false);

const view = computed<TaskView>(() => (route.meta.view as TaskView | undefined) ?? 'downloads');
const virtualRef = ref<InstanceType<typeof VVirtualScroll> | null>(null);
const listScrollRef = ref<HTMLElement | null>(null);
const searchInputEl = ref<HTMLInputElement | null>(null);
const searchFocused = ref(false);

function parseFilter(raw: unknown): TaskFilter {
  if (typeof raw === 'string' && (TASK_FILTERS as string[]).includes(raw)) return raw as TaskFilter;
  return 'all';
}

const initialFilter = view.value === 'downloads' ? parseFilter(route.query.filter) : 'all';
const initialQuery = typeof route.query.q === 'string' ? route.query.q : '';
const filter = ref<TaskFilter>(initialFilter);
const searchInput = ref(initialQuery);

// 进入视图时以 URL 为准；离开时撤销选择与上一页的批量结果（新任务高亮保留，由 notifyTasksAdded 负责）。
tasks.setActiveView(view.value);
tasks.setFilter(initialFilter);
tasks.setSearch(initialQuery.trim());
tasks.clearSelection();
ui.clearBatchResult();

const visibleGids = computed(() => tasks.visibleTasks.map((t) => t.gid));
const rowHeight = computed(() => (ui.density === 'compact' ? 46 : 54));
const viewTitle = computed(() => (view.value === 'downloads' ? tr('下载') : view.value === 'completed' ? tr('已完成') : tr('失败')));
const showCounts = computed(() => tasks.status === 'ready' || tasks.status === 'error');
const titleCount = computed(() => tasks.counts[view.value]);

const completedSize = computed(() => calcTotalSize(tasks.tasks.filter((t) => t.status === 'complete')));
const latestCompleted = computed(() => {
  const times = tasks.tasks.filter((t) => t.status === 'complete' && t.completedAt).map((t) => new Date(t.completedAt as string).getTime());
  if (!times.length) return '';
  return formatSmartDateTime(new Date(Math.max(...times)).toISOString());
});

const downloadsRemaining = computed(() => tasks.tasks
  .filter((t) => t.status === 'active' || t.status === 'waiting' || t.status === 'paused' || t.status === 'removing')
  .reduce((sum, t) => sum + Math.max(0, (t.totalBytes || 0) - (t.completedBytes || 0)), 0));
const timeColumnLabel = computed(() => (view.value === 'completed' ? tr('完成时间') : tr('添加时间')));

const canCreate = computed(() => tasks.status === 'ready' && tasks.connection === 'connected' && !tasks.engineBlocked && settings.hasDirs);
const newTaskDisabledReason = computed(() => {
  if (tasks.connection === 'disconnected') return tr('与 NAS 的连接已断开，暂时无法新建任务');
  if (tasks.status === 'error') return tr('任务列表加载失败，请先重试加载');
  if (tasks.status === 'loading' || tasks.status === 'idle') return tr('正在加载任务列表…');
  if (tasks.engineBlocked) return tasks.engine?.restarting ? tr('下载引擎正在重启，暂时无法新建任务') : tr('下载引擎未就绪，暂时无法新建任务');
  if (!settings.hasDirs) return tr('尚未授权下载目录，请先用「从飞牛选择目录」授权');
  return '';
});

const allSelected = computed(() => visibleGids.value.length > 0 && visibleGids.value.every((gid) => tasks.selected.includes(gid)));
const someSelected = computed(() => !allSelected.value && visibleGids.value.some((gid) => tasks.selected.includes(gid)));

const hasNarrowing = computed(() => filter.value !== 'all' || !!tasks.searchQuery);
const emptyIcon = computed(() => {
  if (tasks.searchQuery) return mdiMagnify;
  if (view.value === 'completed') return mdiCheckCircleOutline;
  if (view.value === 'failed') return mdiAlertCircleOutline;
  return mdiTrayArrowDown;
});
const emptyTitle = computed(() => {
  const f = filter.value;
  if (tasks.searchQuery && f !== 'all') return tr('没有符合“{label}”的搜索结果', { label: FILTER_LABELS[f] });
  if (tasks.searchQuery) return tr('没有找到与“{query}”匹配的任务', { query: tasks.searchQuery });
  if (view.value === 'downloads' && f !== 'all') return tr('没有“{label}”的任务', { label: FILTER_LABELS[f] });
  if (view.value === 'downloads') return tr('还没有下载任务');
  if (view.value === 'completed') return tr('还没有已完成的任务');
  return tr('没有失败的任务');
});
const emptyDesc = computed(() => {
  if (tasks.searchQuery) return tr('试试更短的关键词，或检查文件名、GID 与保存路径。');
  if (hasNarrowing.value) return tr('切换其他状态筛选，或清除筛选查看全部任务。');
  if (view.value === 'downloads') {
    return settings.hasDirs
      ? tr('粘贴链接或拖入 .torrent 文件开始下载，按 N 可以快速新建任务。')
      : tr('先点「从飞牛选择目录」授权一个可写目录，或到 fnOS 应用设置添加后刷新。');
  }
  if (view.value === 'completed') return tr('下载完成的任务会出现在这里，点击任意一行可以查看详情。');
  return tr('失败的任务会出现在这里，并附带错误原因与重试按钮。');
});
const showEmptyNew = computed(() => view.value === 'downloads' && !hasNarrowing.value);

const sortLabel = computed(() => sortLabelFor(view.value, tasks.sort));
const sortKeys = SORT_KEYS;

const overflowItems = computed(() => {
  if (view.value === 'downloads') {
    return [
      { key: 'pauseAll', label: tr('全部暂停'), icon: mdiPause, disabled: !tasks.canMutate },
      { key: 'resumeAll', label: tr('全部继续'), icon: mdiPlay, disabled: !tasks.canMutate },
    ];
  }
  if (view.value === 'completed') {
    return [{ key: 'clear', label: tr('清空已完成'), icon: mdiDeleteOutline, disabled: !tasks.canMutate }];
  }
  return [{ key: 'retryAll', label: tr('全部重试'), icon: mdiRestart, disabled: !tasks.canMutate }];
});

const liveTitle = computed(() => (tasks.lastUpdatedAt ? tr('最后更新 {time}', { time: formatClock(tasks.lastUpdatedAt) }) : ''));

// ── URL ↔ 列表状态 ──────────────────────────────────────────────────────────
let searchTimer: ReturnType<typeof setTimeout> | undefined;

function urlWithQuery(patch: { filter?: TaskFilter; q?: string }): Record<string, string> {
  const next: Record<string, string> = {};
  for (const [key, value] of Object.entries(route.query)) {
    if (key === 'filter' || key === 'q') continue;
    if (typeof value === 'string') next[key] = value;
  }
  const f = patch.filter ?? filter.value;
  const q = patch.q ?? undefined;
  if (view.value === 'downloads' && f !== 'all') next.filter = f;
  const query = q !== undefined ? q : (typeof route.query.q === 'string' ? route.query.q : '');
  if (query) next.q = query;
  return next;
}

function changeFilter(next: TaskFilter): void {
  if (filter.value === next) return;
  filter.value = next;
  tasks.setFilter(next);
  const query = urlWithQuery({ filter: next });
  if ((query.filter ?? 'all') === (route.query.filter ?? 'all')) return;
  void router.replace({ query });
}

function pushSearchToUrl(q: string): void {
  const current = typeof route.query.q === 'string' ? route.query.q : '';
  if (current === q) return;
  void router.replace({ query: urlWithQuery({ q }) });
}

function commitSearch(raw: string, immediate: boolean): void {
  if (searchTimer) { clearTimeout(searchTimer); searchTimer = undefined; }
  const q = raw.trim();
  tasks.setSearch(q);
  if (immediate) pushSearchToUrl(q);
}

watch(searchInput, (value) => {
  if (searchTimer) clearTimeout(searchTimer);
  searchTimer = setTimeout(() => { searchTimer = undefined; tasks.setSearch(value.trim()); pushSearchToUrl(value.trim()); }, 200);
});

watch(() => route.query.q, (value) => {
  const q = typeof value === 'string' ? value : '';
  if (searchTimer) { clearTimeout(searchTimer); searchTimer = undefined; }
  if (searchInput.value.trim() !== q) searchInput.value = q;
  tasks.setSearch(q);
});

watch(() => route.query.filter, (value) => {
  if (view.value !== 'downloads') return;
  const next = parseFilter(value);
  if (next !== filter.value) { filter.value = next; tasks.setFilter(next); }
});

function clearSearch(immediate = true): void {
  searchInput.value = '';
  commitSearch('', immediate);
}

function onSearchEsc(): void {
  clearSearch(true);
  searchInputEl.value?.blur();
}

function resetFilters(): void {
  filter.value = 'all';
  tasks.setFilter('all');
  searchInput.value = '';
  tasks.setSearch('');
  if (searchTimer) { clearTimeout(searchTimer); searchTimer = undefined; }
  void router.replace({ query: urlWithQuery({ filter: 'all', q: '' }) });
}

watch(() => ui.searchFocusTick, async () => {
  await nextTick();
  searchInputEl.value?.focus();
  searchInputEl.value?.select();
});

// ── 交互 ───────────────────────────────────────────────────────────────────
function changeSort(key: SortKey): void { tasks.setSort(key); }

function onToggleSelect(payload: { gid: string; shift: boolean }): void {
  tasks.toggleSelect(payload.gid, visibleGids.value, { range: payload.shift });
}

function toggleSelectAll(): void {
  if (allSelected.value) tasks.clearSelection();
  else tasks.selectAllVisible(visibleGids.value);
}

function onOverflow(key: string): void {
  if (key === 'pauseAll') void actions.pauseAll();
  else if (key === 'resumeAll') void actions.resumeAll();
  else if (key === 'retryAll') void actions.retryAll();
  else if (key === 'clear') actions.requestClearCompleted();
}

async function manualRefresh(): Promise<void> {
  if (tasks.refreshing) return;
  const ok = await tasks.refresh();
  if (ok) ui.pushToast(tr('已刷新任务列表'), { duration: 1800 });
  else if (tasks.connection === 'disconnected') ui.pushToast(tr('刷新失败：与 NAS 的连接已断开'), { tone: 'error' });
  else ui.pushToast(tasks.loadError ?? tr('刷新失败，请稍后重试。'), { tone: 'error' });
}

/** 失败页「一键导出」：直接把所有失败任务的全部文件复制成清单，剪贴板不可用时退回弹窗。 */
async function exportFailedFiles(): Promise<void> {
  const collection = collectFailedFiles(tasks.tasks);
  if (!collection.entries.length) {
    ui.pushToast(tr('当前没有失败任务或可导出的文件'));
    return;
  }
  const ok = await copyText(formatUnfinishedExport(collection, new Date()));
  if (ok) {
    ui.pushToast(
      tr('已复制 {files} 个失败文件（{tasks} 个任务），到 PikPakWeb 点「从剪贴板粘贴并查找」', {
        files: collection.entries.length,
        tasks: collection.taskCount,
      }),
      { tone: 'success', duration: 4000 },
    );
    return;
  }
  showUnfinishedExport.value = true;
}

async function refreshDirs(): Promise<void> {
  await settings.load(true);
  if (settings.hasDirs) ui.pushToast(tr('授权目录已刷新'), { tone: 'success' });
  else ui.pushToast(tr('仍未获取到授权目录：请用「从飞牛选择目录」授权，或到 fnOS 应用设置添加'), { tone: 'warning', duration: 5000 });
}

async function pickDir(): Promise<void> {
  await pickDirectory();
}

// 新增任务后滚动到第一条新任务
watch(() => tasks.revealTick, async () => {
  if (!tasks.revealGids.length) return;
  await nextTick();
  await new Promise((resolve) => setTimeout(resolve, 40));
  const index = tasks.visibleTasks.findIndex((t) => t.gid === tasks.revealGids[0]);
  if (index < 0) return;
  if (isMobile.value) {
    const card = listPanelRef.value?.querySelector('[data-task-gid="' + tasks.revealGids[0] + '"]') as HTMLElement | null;
    card?.scrollIntoView({ block: 'nearest' });
    return;
  }
  const vs = virtualRef.value as unknown as { scrollToIndex?: (i: number) => void } | null;
  if (vs?.scrollToIndex) {
    vs.scrollToIndex(index);
  } else {
    const el = listScrollRef.value?.querySelector('.v-virtual-scroll') as HTMLElement | null;
    if (el) el.scrollTop = index * rowHeight.value;
  }
});

onBeforeUnmount(() => { if (searchTimer) clearTimeout(searchTimer); });

void taskDisplayName;
</script>

<template>
  <div class="page page--tasks">
    <header class="page-head">
      <div class="head-left">
        <div class="title-row">
          <h1 class="page-title">{{ viewTitle }}</h1>
          <span v-if="showCounts" class="title-count">{{ titleCount }}</span>
        </div>
        <div class="page-stats" aria-live="off">
          <template v-if="view === 'downloads'">
            <span class="stat"><span class="stat-label">{{ $t('下载中') }}</span> <b>{{ tasks.downloadCounts.active }}</b></span>
            <span class="stat-sep" aria-hidden="true">·</span>
            <span class="stat"><span class="stat-label">{{ $t('等待中') }}</span> <b>{{ tasks.downloadCounts.waiting }}</b></span>
            <span class="stat-sep" aria-hidden="true">·</span>
            <span class="stat"><span class="stat-label">{{ $t('已暂停') }}</span> <b>{{ tasks.downloadCounts.paused }}</b></span>
            <span class="stat-sep" aria-hidden="true">·</span>
            <span class="stat">{{ $t('剩余') }} <b>{{ formatBytes(downloadsRemaining) }}</b></span>
            <span v-if="tasks.totalSpeed > 0" class="stat-speed">
              <AppIcon :path="mdiArrowDown" :size="14" /> {{ $t('总速度') }} <b>{{ formatSpeed(tasks.totalSpeed) }}</b>
            </span>
            <span v-else class="stat-speed is-idle">{{ $t('当前没有下载速度') }}</span>
          </template>
          <template v-else-if="view === 'completed'">
            <span class="stat">{{ $t('共') }} <b>{{ tasks.counts.completed }}</b> {{ $t('个已完成任务') }}</span>
            <span class="stat-sep" aria-hidden="true">·</span>
            <span class="stat">{{ $t('合计') }} <b>{{ formatBytes(completedSize) }}</b></span>
            <template v-if="latestCompleted">
              <span class="stat-sep" aria-hidden="true">·</span>
              <span class="stat">{{ $t('最近完成：') }}{{ latestCompleted }}</span>
            </template>
          </template>
          <template v-else>
            <span class="stat">{{ $t('共') }} <b>{{ tasks.counts.failed }}</b> {{ $t('个失败任务') }}</span>
            <span class="stat-sep" aria-hidden="true">·</span>
            <span class="stat">{{ $t('查看失败原因后点「重试」可重新加入队列') }}</span>
          </template>
        </div>
      </div>

      <div class="head-actions">
        <div class="search-box" :class="{ 'is-focused': searchFocused }">
          <AppIcon :path="mdiMagnify" :size="18" class="search-icon" />
          <input
            ref="searchInputEl" v-model="searchInput" type="search" class="search-input"
            :placeholder="$t('搜索文件名、GID 或保存路径')" :aria-label="$t('搜索任务')" autocomplete="off" spellcheck="false"
            @focus="searchFocused = true" @blur="searchFocused = false" @keydown.esc.stop.prevent="onSearchEsc"
          />
          <button v-if="searchInput" type="button" class="search-clear" :aria-label="$t('清空搜索')" @click="clearSearch(true)">
            <AppIcon :path="mdiClose" :size="14" />
          </button>
          <kbd v-else class="search-kbd" aria-hidden="true">/</kbd>
        </div>
        <span class="new-task-wrap" :title="newTaskDisabledReason || undefined">
          <button type="button" class="btn btn--primary new-task-btn" :disabled="!!newTaskDisabledReason" @click="ui.openNewTask()">
            <AppIcon :path="mdiPlus" :size="18" /> {{ $t('新建任务') }}
          </button>
        </span>
      </div>
    </header>

    <div v-if="view === 'downloads' && !settings.hasDirs" class="dirs-guide" role="status">
      <div class="dirs-guide-text">
        <strong>{{ $t('尚未授权下载目录') }}</strong>
        <p>{{ $t('MoDL 只能把文件保存到 fnOS 授权的目录。点「从飞牛选择目录」调用系统弹窗授权，也可以到 fnOS 应用设置添加后刷新。') }}</p>
      </div>
      <div class="dirs-guide-actions">
        <button type="button" class="btn btn--primary btn--sm" :disabled="dirPicking || settings.loading" @click="pickDir">
          <AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="15" :class="{ 'icon-spin': dirPicking }" /> {{ dirPicking ? $t('等待飞牛弹窗…') : $t('从飞牛选择目录') }}
        </button>
        <button type="button" class="btn btn--sm" :disabled="settings.loading" @click="refreshDirs">
          <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': settings.loading }" /> {{ $t('刷新授权目录') }}
        </button>
      </div>
    </div>

    <div class="toolbar">
      <div v-if="view === 'downloads'" class="chips" role="group" :aria-label="$t('按状态筛选')">
        <button
          v-for="f in TASK_FILTERS" :key="f" type="button" class="chip" :class="{ 'is-active': filter === f }"
          :aria-pressed="filter === f" @click="changeFilter(f)"
        >
          {{ FILTER_LABELS[f] }} <span class="chip-count">{{ tasks.downloadCounts[f] }}</span>
        </button>
      </div>
      <div v-else class="chips">
        <span class="toolbar-note">{{ view === 'completed' ? $t('已完成的任务记录；下载的文件不会被「移除记录」删除') : $t('失败的任务会保留在这里，直到重试或移除') }}</span>
      </div>

      <div class="toolbar-right">
        <span v-if="tasks.status === 'ready' && tasks.connection === 'connected' && !tasks.engineBlocked" class="live" :title="liveTitle">
          <span class="live-dot" aria-hidden="true" /> {{ $t('实时同步') }}
        </span>
        <button type="button" class="icon-btn toolbar-icon" :aria-label="tr('刷新列表')" :title="$t('刷新列表')" :disabled="tasks.refreshing" @click="manualRefresh">
          <AppIcon :path="mdiRefresh" :size="18" :class="{ 'icon-spin': tasks.refreshing }" />
        </button>
        <VMenu content-class="app-menu" location="bottom end" :offset="[0, 4]">
          <template #activator="{ props: menuProps }">
            <button type="button" class="btn btn--ghost btn--sm sort-btn" v-bind="menuProps">
              <AppIcon :path="mdiSort" :size="16" /> {{ $t('排序：') }}{{ sortLabel }} <AppIcon :path="mdiChevronDown" :size="15" />
            </button>
          </template>
          <VList density="compact" role="menu" :aria-label="$t('排序方式')">
            <VListItem
              v-for="key in sortKeys" :key="key" :title="sortLabelFor(view, key)" :active="tasks.sort === key"
              role="menuitemradio" :aria-checked="tasks.sort === key" @click="changeSort(key)"
            />
          </VList>
        </VMenu>
        <button
          v-if="view === 'failed'" type="button" class="btn btn--ghost btn--sm sort-btn unfinished-export-btn"
          data-testid="open-local-files"
          :title="$t('扫描授权目录导出本机实际存在的文件名清单，到 PikPakWeb「对比本机文件」核查与网盘的差距')"
          :aria-label="$t('导出本机文件')" @click="showLocalFiles = true"
        >
          <AppIcon :path="mdiFileSearchOutline" :size="16" /> {{ $t('导出本机文件') }}
        </button>
        <button
          v-if="view === 'failed'" type="button" class="btn btn--ghost btn--sm sort-btn unfinished-export-btn"
          data-testid="open-meta-recheck"
          :title="$t('按任务创建时间复查数据库中的任务记录，找出磁盘上已缺失的文件并导出找回清单')"
          :aria-label="$t('复查任务记录')" @click="showMetaRecheck = true"
        >
          <AppIcon :path="mdiDatabaseSearchOutline" :size="16" /> {{ $t('复查任务记录') }}
        </button>
        <button
          v-if="view === 'failed'" type="button" class="btn btn--ghost btn--sm sort-btn unfinished-export-btn"
          data-testid="open-unfinished-export"
          :title="$t('一键复制失败任务的全部文件清单，到 PikPakWeb 点「从剪贴板粘贴并查找」即可重新获取下载链接')"
          :aria-label="$t('导出失败文件')" @click="exportFailedFiles"
        >
          <AppIcon :path="mdiTrayArrowDown" :size="16" /> {{ $t('导出失败文件') }}
        </button>
        <VMenu content-class="app-menu" location="bottom end" :offset="[0, 4]">
          <template #activator="{ props: menuProps }">
            <button type="button" class="icon-btn toolbar-icon" v-bind="menuProps" :aria-label="$t('更多列表操作')" :title="$t('更多操作')">
              <AppIcon :path="mdiDotsVertical" :size="18" />
            </button>
          </template>
          <VList density="compact" role="menu">
            <VListItem
              v-for="item in overflowItems" :key="item.key" :prepend-icon="item.icon" :title="item.label"
              :disabled="item.disabled" role="menuitem" @click="onOverflow(item.key)"
            />
          </VList>
        </VMenu>
      </div>
    </div>

    <BulkBar :view="view" />
    <ResultBanner />

    <section ref="listPanelRef" class="list-panel" :aria-label="$t('任务列表')">
      <!-- 加载失败 -->
      <div v-if="tasks.status === 'error'" class="state-panel" role="alert">
        <span class="state-icon state-icon--danger"><AppIcon :path="mdiAlertOutline" :size="24" /></span>
        <h2>{{ $t('无法加载任务列表') }}</h2>
        <p>{{ tasks.loadError || $t('请检查与 NAS 的连接后重试。') }}</p>
        <div class="empty-actions">
          <button type="button" class="btn btn--primary" @click="tasks.hardReload()">
            <AppIcon :path="mdiRefresh" :size="16" /> {{ $t('重试') }}
          </button>
        </div>
      </div>

      <!-- 首次加载骨架 -->
      <div v-else-if="tasks.status === 'loading' && tasks.tasks.length === 0" class="skeleton-list" aria-busy="true" :aria-label="$t('正在加载任务列表')">
        <div v-for="i in 4" :key="i" class="skeleton-row">
          <span class="sk sk-check task-col-check" />
          <span class="sk-name-cell task-col-name">
            <span class="sk sk-icon" />
            <span class="sk-lines">
              <span class="sk sk-name" :style="{ width: (42 + i * 9) + '%' }" />
              <span class="sk sk-meta" :style="{ width: (26 + i * 5) + '%' }" />
            </span>
          </span>
          <span class="sk sk-size task-col-size" />
          <span class="sk sk-progress task-col-progress" />
          <span class="sk sk-status task-col-status" />
          <span class="sk sk-speed task-col-speed" />
          <span class="sk sk-eta task-col-eta" />
          <span class="sk sk-conn task-col-conn" />
          <span class="sk sk-time task-col-time" />
          <span class="sk sk-actions task-col-actions" />
        </div>
      </div>

      <!-- 空状态 -->
      <div v-else-if="!tasks.visibleTasks.length" class="state-panel empty-panel">
        <span class="state-icon"><AppIcon :path="emptyIcon" :size="26" /></span>
        <h2>{{ emptyTitle }}</h2>
        <p>{{ emptyDesc }}</p>
        <div class="empty-actions">
          <button v-if="hasNarrowing" type="button" class="btn btn--sm" @click="resetFilters">{{ $t('清除筛选') }}</button>
          <button v-if="showEmptyNew && view === 'downloads' && !settings.hasDirs" type="button" class="btn btn--primary btn--sm" :disabled="dirPicking" @click="pickDir">
            <AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="15" :class="{ 'icon-spin': dirPicking }" /> {{ $t('从飞牛选择目录') }}
          </button>
          <button v-if="showEmptyNew && view === 'downloads' && !settings.hasDirs" type="button" class="btn btn--sm" @click="refreshDirs">
            <AppIcon :path="mdiRefresh" :size="15" /> {{ $t('刷新授权目录') }}
          </button>
          <button v-if="showEmptyNew && newTaskDisabledReason === ''" type="button" class="btn btn--primary" @click="ui.openNewTask()">
            <AppIcon :path="mdiPlus" :size="17" /> {{ $t('新建任务') }}
          </button>
        </div>
      </div>

      <!-- 任务列表 -->
      <template v-else>
        <template v-if="!isMobile">
        <div class="list-head">
          <div class="head-cell task-col-check list-head-check">
            <AppCheck
              :model-value="allSelected" :indeterminate="someSelected" :label="$t('选择当前列表中的全部任务')"
              @update:model-value="toggleSelectAll"
            />
          </div>
          <div class="head-cell task-col-name">
            <button type="button" class="head-sort" :class="{ 'is-active': tasks.sort === 'name' }" :aria-pressed="tasks.sort === 'name'" :title="$t('按名称排序')" @click="changeSort('name')">
              {{ $t('任务') }}<AppIcon v-if="tasks.sort === 'name'" :path="mdiArrowUp" :size="12" class="sort-arrow" />
            </button>
          </div>
          <div class="head-cell task-col-size is-right">
            <button type="button" class="head-sort" :class="{ 'is-active': tasks.sort === 'size' }" :aria-pressed="tasks.sort === 'size'" :title="$t('按大小排序')" @click="changeSort('size')">
              {{ $t('大小') }}<AppIcon v-if="tasks.sort === 'size'" :path="mdiArrowDown" :size="12" class="sort-arrow" />
            </button>
          </div>
          <div class="head-cell task-col-progress is-right">
            <button type="button" class="head-sort" :class="{ 'is-active': tasks.sort === 'progress' }" :aria-pressed="tasks.sort === 'progress'" :title="$t('按进度排序')" @click="changeSort('progress')">
              {{ $t('进度') }}<AppIcon v-if="tasks.sort === 'progress'" :path="mdiArrowDown" :size="12" class="sort-arrow" />
            </button>
          </div>
          <div class="head-cell task-col-status"><span class="head-label">{{ $t('状态') }}</span></div>
          <div class="head-cell task-col-speed is-right">
            <button type="button" class="head-sort" :class="{ 'is-active': tasks.sort === 'speed' }" :aria-pressed="tasks.sort === 'speed'" :title="$t('按速度排序')" @click="changeSort('speed')">
              {{ $t('速度') }}<AppIcon v-if="tasks.sort === 'speed'" :path="mdiArrowDown" :size="12" class="sort-arrow" />
            </button>
          </div>
          <div class="head-cell task-col-eta is-right"><span class="head-label">{{ $t('剩余时间') }}</span></div>
          <div class="head-cell task-col-conn is-right"><span class="head-label">{{ $t('连接数') }}</span></div>
          <div class="head-cell task-col-time">
            <button type="button" class="head-sort" :class="{ 'is-active': tasks.sort === 'added' }" :aria-pressed="tasks.sort === 'added'" :title="$t('按{column}排序', { column: timeColumnLabel })" @click="changeSort('added')">
              {{ timeColumnLabel }}<AppIcon v-if="tasks.sort === 'added'" :path="mdiArrowDown" :size="12" class="sort-arrow" />
            </button>
          </div>
          <div class="head-cell task-col-actions is-right"><span class="head-label">{{ $t('操作') }}</span></div>
        </div>
        <div ref="listScrollRef" class="list-scroll">
          <VVirtualScroll
            ref="virtualRef" :items="tasks.visibleTasks" :item-height="rowHeight" height="100%" item-key="gid"
          >
            <template #default="{ item }">
              <TaskRow
                :task="item as Task" :view="view" :selected="tasks.isSelected(item.gid)"
                :highlighted="tasks.highlightGids.includes(item.gid)"
                @open="actions.openTask" @toggle-select="onToggleSelect"
              />
            </template>
          </VVirtualScroll>
        </div>
        </template>
        <TaskMobileList
          v-else :tasks="tasks.visibleTasks" :view="view" :selected-gids="tasks.selected"
          :highlight-gids="tasks.highlightGids" @open="actions.openTask" @toggle-select="onToggleSelect"
        />
      </template>
    </section>

    <UnfinishedExportDialog :show="showUnfinishedExport" @update:show="showUnfinishedExport = $event" />
    <TaskMetaRecheckDialog :show="showMetaRecheck" @update:show="showMetaRecheck = $event" />
    <LocalFilesExportDialog :show="showLocalFiles" @update:show="showLocalFiles = $event" />
  </div>
</template>

<style scoped lang="scss">
.page--tasks { width: 100%; max-width: 1200px; margin: 0 auto; padding: 22px 28px 16px; overflow: hidden; }
.page-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 16px; flex-wrap: wrap; flex: none; }
.head-left { min-width: 0; }
.title-row { display: flex; align-items: center; gap: 9px; min-height: 28px; }
.page-title { margin: 0; font-size: 22px; line-height: 28px; font-weight: 650; letter-spacing: -0.015em; color: var(--text-1); }
.title-count { display: inline-flex; align-items: center; justify-content: center; min-width: 24px; height: 20px; padding: 0 7px; border-radius: 99px; border: 1px solid var(--border); background: var(--surface); color: var(--text-3); font-size: 11.5px; font-weight: 550; font-variant-numeric: tabular-nums; }
.page-stats { display: flex; align-items: center; flex-wrap: wrap; gap: 6px; margin-top: 5px; font-size: 12.5px; color: var(--text-3); min-height: 18px; line-height: 18px; }
.stat { white-space: nowrap; }
.stat b { color: var(--text-2); font-weight: 600; font-variant-numeric: tabular-nums; }
.stat-sep { color: var(--border-strong); }
.stat-speed { margin-left: 12px; display: inline-flex; align-items: center; gap: 2px; color: var(--text-2); white-space: nowrap; font-variant-numeric: tabular-nums; }
.stat-speed .app-icon { color: var(--primary); margin-right: 1px; }
.stat-speed b { font-weight: 600; }
.stat-speed.is-idle { color: var(--text-3); font-weight: 400; margin-left: 12px; }
.head-actions { display: flex; align-items: center; gap: 8px; flex: none; padding-top: 1px; }
.search-box { display: flex; align-items: center; gap: 6px; width: 268px; height: 36px; padding: 0 6px 0 10px; background: var(--surface); border: 1px solid var(--border); border-radius: 6px; transition: border-color 120ms ease, box-shadow 120ms ease; }
.search-box.is-focused { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.search-icon { color: var(--text-3); }
.search-input { flex: 1; min-width: 0; height: 100%; border: 0; outline: none; background: transparent; color: var(--text-1); font-size: 13px; font-family: inherit; padding: 0; }
.search-input::placeholder { color: var(--text-3); }
.search-input::-webkit-search-cancel-button, .search-input::-webkit-search-decoration { -webkit-appearance: none; appearance: none; }
.search-clear { width: 24px; height: 24px; border: 0; background: transparent; color: var(--text-3); border-radius: 4px; display: inline-flex; align-items: center; justify-content: center; cursor: pointer; flex: none; }
.search-clear:hover { color: var(--text-1); background: var(--hover); }
.search-kbd { display: inline-flex; align-items: center; justify-content: center; height: 19px; min-width: 19px; padding: 0 5px; border: 1px solid var(--border); border-radius: 4px; font-family: var(--font-mono); font-size: 10.5px; color: var(--text-3); background: var(--surface-subtle); }
.new-task-wrap { display: inline-flex; }
.new-task-btn { height: 36px; padding: 0 13px 0 10px; gap: 5px; }
.toolbar { display: flex; align-items: center; justify-content: space-between; gap: 8px 12px; flex-wrap: wrap; margin: 12px 0 9px; flex: none; }
.chips { display: flex; align-items: center; gap: 2px 4px; flex-wrap: wrap; min-height: 30px; }
.chip { display: inline-flex; align-items: center; gap: 6px; height: 30px; padding: 0 10px; border: 1px solid transparent; border-radius: 6px; background: transparent; color: var(--text-2); font-size: 12.5px; font-weight: 500; cursor: pointer; font-family: inherit; white-space: nowrap; transition: background-color 120ms ease, color 120ms ease; }
.chip:hover { background: var(--hover); color: var(--text-1); }
.chip:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.chip.is-active { background: var(--primary-tint); color: var(--primary-strong); border-color: var(--primary-border); font-weight: 600; }
.chip-count { font-size: 11.5px; font-weight: 500; opacity: 0.72; font-variant-numeric: tabular-nums; }
.toolbar-note { font-size: 12px; color: var(--text-3); }
.toolbar-right { display: flex; align-items: center; gap: 2px; margin-left: auto; }
.live { display: inline-flex; align-items: center; gap: 5px; font-size: 11.5px; color: var(--text-3); margin-right: 5px; white-space: nowrap; }
.live-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--success); }
.toolbar-icon { width: 30px; height: 30px; color: var(--text-2); }
.toolbar-icon:hover:not(:disabled) { background: var(--hover); color: var(--text-1); }
.sort-btn { height: 30px; padding: 0 6px 0 8px; font-size: 12.5px; }
.unfinished-export-btn { height: 30px; padding: 0 6px 0 8px; font-size: 12.5px; flex: none; white-space: nowrap; }
.dirs-guide { flex: none; display: flex; align-items: center; justify-content: space-between; gap: 12px; padding: 10px 12px; margin-bottom: 8px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 8px; font-size: 12.5px; }
.dirs-guide-text { min-width: 0; }
.dirs-guide strong { font-weight: 600; }
.dirs-guide p { margin: 2px 0 0; line-height: 1.5; opacity: 0.9; }
.dirs-guide .btn { flex: none; background: var(--surface); }
.dirs-guide-actions { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; flex: none; }
.list-panel { flex: 1; min-height: 0; display: flex; flex-direction: column; background: var(--surface); border: 1px solid var(--border); border-radius: 8px; overflow: hidden; box-shadow: var(--panel-shadow); }
.list-head {
  flex: none; display: grid; grid-template-columns: var(--task-cols); align-items: center; column-gap: var(--task-gap, 8px);
  height: var(--task-head-h, 36px); padding: var(--task-pad); background: var(--surface-subtle);
  border-bottom: 1px solid var(--border); font-size: 11.5px; color: var(--text-3); letter-spacing: 0.02em;
}
.head-cell { min-width: 0; display: flex; align-items: center; white-space: nowrap; }
.head-cell.is-right { justify-content: flex-end; text-align: right; }
.list-head-check { justify-content: center; }
.head-label { padding: 0 2px; }
.head-sort {
  display: inline-flex; align-items: center; gap: 2px; height: 26px; margin: 0 -2px; padding: 0 2px;
  border: 0; border-radius: 4px; background: transparent; color: inherit; font: inherit; letter-spacing: inherit;
  cursor: pointer; white-space: nowrap;
}
.head-sort:hover { color: var(--text-1); background: var(--hover); }
.head-sort.is-active { color: var(--text-1); font-weight: 600; }
.head-sort:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.sort-arrow { flex: none; opacity: 0.9; }
.list-scroll { flex: 1; min-height: 0; position: relative; }
.list-scroll :deep(.v-virtual-scroll) { height: 100%; }

/* 空 / 错 / 加载状态 */
.state-panel { flex: 1; min-height: 0; display: flex; flex-direction: column; align-items: center; justify-content: center; text-align: center; padding: 36px 20px 48px; gap: 5px; }
.state-icon { width: 46px; height: 46px; border-radius: 50%; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-3); margin-bottom: 6px; }
.state-icon--danger { color: var(--danger); background: var(--danger-bg); border-color: var(--danger-border); }
.state-panel h2 { margin: 0; font-size: 15px; font-weight: 600; color: var(--text-1); letter-spacing: -0.005em; }
.state-panel p { margin: 0; font-size: 12.5px; line-height: 1.6; color: var(--text-3); max-width: 420px; }
.empty-actions { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; justify-content: center; margin-top: 10px; }
.skeleton-list { padding: 0; }
.skeleton-row { display: grid; grid-template-columns: var(--task-cols); align-items: center; column-gap: var(--task-gap, 8px); height: var(--row-h); padding: var(--task-pad); border-bottom: 1px solid var(--border-subtle); }
.sk { display: inline-block; background: var(--skeleton); border-radius: 4px; animation: sk-pulse 1.5s ease-in-out infinite; }
.sk-check { width: 15px; height: 15px; border-radius: 4px; justify-self: center; margin-left: 0; }
.sk-name-cell { display: flex; align-items: center; gap: 8px; min-width: 0; height: 100%; }
.sk-icon { flex: none; width: 28px; height: 28px; border-radius: 7px; }
.sk-lines { display: flex; flex-direction: column; gap: 7px; min-width: 0; flex: 1; }
.sk-name { height: 10px; max-width: 420px; }
.sk-meta { height: 7px; opacity: 0.72; max-width: 340px; }
.sk-size { width: 46px; height: 9px; justify-self: end; }
.sk-progress { width: 70px; height: 7px; justify-self: end; border-radius: 99px; }
.sk-status { width: 56px; height: 20px; justify-self: start; border-radius: 99px; }
.sk-speed { height: 10px; width: 50px; justify-self: end; }
.sk-eta { height: 9px; width: 42px; justify-self: end; }
.sk-conn { height: 9px; width: 18px; justify-self: end; }
.sk-time { height: 9px; width: 64px; justify-self: start; }
.sk-actions { height: 24px; width: 24px; justify-self: end; border-radius: 6px; }
@keyframes sk-pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.45; } }

@media (max-width: 1180px) { .search-box { width: 220px; } }
@media (max-width: 959px) {
  .page--tasks { padding: 12px 12px 0; }
  .head-left { display: none; }
  .head-actions { width: 100%; }
  .search-box { flex: 1; width: auto; }
  .new-task-wrap { display: none; }
  .toolbar { margin-top: 9px; }
  .toolbar-note { display: none; }
  .live { display: none; }
  .list-panel { border-radius: 8px 8px 0 0; border-bottom: 0; }
  .dirs-guide { flex-wrap: wrap; }
}
@media (max-width: 640px) {
  .page--tasks { padding: 10px 10px 0; }
  .toolbar { margin-top: 7px; }
  .chip { height: 32px; padding: 0 8px; }
  .state-panel { padding: 28px 16px 36px; }
  .list-head-check { justify-content: flex-start; }
  .list-head-check :deep(.app-check) { width: 30px; height: 30px; }
  .sk-check { justify-self: start; margin-left: 0; }
}
@media (max-width: 767px) {
  .page--tasks { padding: 10px 8px 0; }
  .list-panel { border: 0; border-radius: 0; background: transparent; box-shadow: none; overflow: visible; }
  .skeleton-list { background: var(--surface); border: 1px solid var(--border); border-radius: 10px; overflow: hidden; }
  .toolbar { gap: 6px; align-items: center; }
  .toolbar > .chips { flex: 1 1 100%; flex-wrap: nowrap; overflow-x: auto; padding-bottom: 2px; -webkit-overflow-scrolling: touch; scrollbar-width: none; }
  .toolbar > .chips::-webkit-scrollbar { display: none; }
  .chip { flex: none; height: 34px; }
  .toolbar-right { flex-wrap: wrap; justify-content: flex-end; row-gap: 4px; }
  .sort-btn { height: 34px; }
  .unfinished-export-btn { height: 34px; }
  .toolbar-icon { width: 36px; height: 36px; }
  .dirs-guide { margin-bottom: 4px; }
  .bulkbar { margin-bottom: 6px; }
}
@media (max-width: 480px) {
  .sk-icon { display: none; }
  .sk-name-cell { gap: 0; }
}
@media (prefers-reduced-motion: reduce) { .sk { animation: none; } }
</style>
