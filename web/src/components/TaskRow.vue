<script setup lang="ts">
import { computed, ref } from 'vue';
import { VList, VListItem, VMenu, VTooltip, VDivider } from 'vuetify/components';
import {
  mdiAlertOutline, mdiCheck, mdiCheckCircleOutline, mdiClockOutline, mdiContentCopy, mdiDeleteOutline, mdiDotsVertical,
  mdiEyeOutline, mdiFolderOutline, mdiLinkVariant, mdiLoading, mdiPause, mdiPlay, mdiRestart, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useTaskActions } from '@/composables/useTaskActions';
import { describeTaskError } from '@/utils/errors';
import { formatBytes, formatEta, formatSmartDateTime, formatSpeed, percentOf } from '@/utils/format';
import { iconForTask, categoryForTask } from '@/utils/icons';
import { taskDisplayName } from '@/utils/task';
import type { Task, TaskView } from '@/types/api';

const props = defineProps<{ task: Task; view: TaskView; selected: boolean; highlighted: boolean }>();
const emit = defineEmits<{
  (e: 'open', task: Task): void;
  (e: 'toggle-select', payload: { gid: string; shift: boolean }): void;
}>();

const tasks = useTasksStore();
const actions = useTaskActions();
const menuOpen = ref(false);

const task = computed(() => props.task);
const name = computed(() => taskDisplayName(props.task));
const category = computed(() => categoryForTask(props.task));
const icon = computed(() => iconForTask(props.task));
const pending = computed(() => tasks.pendingGids[props.task.gid] === true);
const blocked = computed(() => !tasks.canMutate);
const isMeta = computed(() => props.task.metaPending === true && props.task.status === 'active');
const percent = computed(() => {
  if (props.task.status === 'complete') return 100;
  return Math.min(99, Math.floor(percentOf(props.task.completedBytes, props.task.totalBytes)));
});
const errorText = computed(() => describeTaskError(props.task));
const speedText = computed(() => (props.task.status === 'active' && !isMeta.value ? formatSpeed(props.task.downloadSpeed) : ''));
const completedLabel = computed(() => formatSmartDateTime(props.task.completedAt));
const canToggle = computed(() => props.view === 'downloads' && (props.task.status === 'active' || props.task.status === 'waiting' || props.task.status === 'paused'));
const pauseLabel = computed(() => (props.task.status === 'paused' ? '继续' : '暂停'));

type MenuKey = 'details' | 'toggle' | 'retry' | 'copy-source' | 'copy-path' | 'remove' | 'delete' | 'divider';
interface MenuItem { key: MenuKey; label?: string; icon?: string; danger?: boolean; disabled?: boolean; }

const menuItems = computed<MenuItem[]>(() => {
  const t = props.task;
  const items: MenuItem[] = [{ key: 'details', label: '查看详情', icon: mdiEyeOutline }];
  if (props.view === 'downloads' && canToggle.value) {
    items.push({ key: 'toggle', label: pauseLabel.value, icon: t.status === 'paused' ? mdiPlay : mdiPause, disabled: blocked.value || pending.value });
  }
  if (props.view === 'failed') {
    items.push({ key: 'retry', label: '重试', icon: mdiRestart, disabled: blocked.value || pending.value });
  }
  items.push({ key: 'divider' });
  items.push({ key: 'copy-source', label: '复制源链接', icon: mdiLinkVariant, disabled: !(t.uris?.length) });
  items.push({ key: 'copy-path', label: '复制保存路径', icon: mdiFolderOutline });
  items.push({ key: 'divider' });
  if (props.view === 'completed') {
    items.push({ key: 'remove', label: '移除记录（保留文件）', icon: mdiDeleteOutline, disabled: blocked.value });
  } else {
    items.push({ key: 'remove', label: '移除任务', icon: mdiDeleteOutline, disabled: blocked.value });
  }
  items.push({ key: 'delete', label: '删除任务和文件…', icon: mdiTrashCanOutline, danger: true, disabled: blocked.value });
  return items;
});

function onRowClick(event: MouseEvent): void {
  const target = event.target as HTMLElement | null;
  if (target?.closest('button, a, input, [role="menuitem"]')) return;
  const selection = window.getSelection()?.toString();
  if (selection) return;
  emit('open', props.task);
}

function onFocusIn(): void { tasks.setLastFocused(props.task.gid); }

function onRowKeydown(event: KeyboardEvent): void {
  if (event.target !== event.currentTarget) return;
  if (event.key === 'Enter') {
    event.preventDefault();
    emit('open', props.task);
  } else if (event.key === ' ' || event.code === 'Space') {
    event.preventDefault();
    if (blocked.value || pending.value) return;
    if (props.task.status === 'error') void actions.retry(props.task);
    else if (canToggle.value) void actions.togglePause(props.task);
  } else if (event.key === 'Delete') {
    event.preventDefault();
    if (blocked.value) return;
    const gids = tasks.selected.includes(props.task.gid) ? [...tasks.selected] : [props.task.gid];
    actions.askDelete('remove', gids, 'shortcut');
  }
}

function onCheckClick(event: MouseEvent): void {
  emit('toggle-select', { gid: props.task.gid, shift: event.shiftKey });
}

function onMenuClick(key: MenuKey): void {
  const t = props.task;
  switch (key) {
    case 'details': emit('open', t); break;
    case 'toggle': void actions.togglePause(t); break;
    case 'retry': void actions.retry(t); break;
    case 'copy-source': void actions.copySource(t); break;
    case 'copy-path': void actions.copyPath(t); break;
    case 'remove': actions.askDelete('remove', [t.gid], 'menu'); break;
    case 'delete': actions.askDelete('delete', [t.gid], 'menu'); break;
  }
}

function onMenuModel(value: boolean): void { menuOpen.value = value; }

void mdiContentCopy;
</script>

<template>
  <div
    class="task-row" :class="{ 'is-selected': selected, 'is-highlight': highlighted, 'is-menu-open': menuOpen, 'is-error': task.status === 'error' }"
    :data-task-gid="task.gid" tabindex="0" @click="onRowClick" @keydown="onRowKeydown" @focusin="onFocusIn"
  >
    <div class="cell-check" @click.stop>
      <button
        type="button" class="check" role="checkbox" :aria-checked="selected ? 'true' : 'false'"
        :aria-label="`选择 ${name}`" @click="onCheckClick"
      >
        <AppIcon v-if="selected" :path="mdiCheck" :size="13" />
      </button>
    </div>

    <span class="file-icon" :class="`cat-${category}`" aria-hidden="true"><AppIcon :path="icon" :size="19" /></span>

    <div class="row-main">
      <div class="row-title">
        <VTooltip v-if="!isMeta" :text="name" location="top" :open-delay="500">
          <template #activator="{ props: tipProps }">
            <span class="task-name" v-bind="tipProps">{{ name }}</span>
          </template>
        </VTooltip>
        <span v-else class="task-name is-meta">{{ name }}</span>
      </div>

      <div class="row-meta">
        <!-- 下载中 -->
        <template v-if="task.status === 'active' && !isMeta">
          <div class="progress" role="progressbar" :aria-valuenow="percent" aria-valuemin="0" aria-valuemax="100" :aria-label="`${name} 下载进度`">
            <div class="progress-fill" :style="{ width: `${percent}%` }" />
          </div>
          <span class="pct">{{ percent }}%</span>
          <span class="sizes">{{ formatBytes(task.completedBytes) }} / {{ formatBytes(task.totalBytes) }}</span>
          <span class="row-eta">{{ formatEta(task.etaSeconds) }}</span>
        </template>

        <!-- 磁力：正在获取元数据，不显示假进度 -->
        <template v-else-if="isMeta">
          <span class="state-label is-meta">
            <AppIcon :path="mdiLoading" :size="15" class="icon-spin" /> 正在获取元数据…
          </span>
          <span class="row-eta">不占用下载连接</span>
        </template>

        <!-- 等待中 -->
        <template v-else-if="task.status === 'waiting'">
          <span class="state-label is-muted">
            <AppIcon :path="mdiClockOutline" :size="15" /> 排队中 · 第 {{ task.queuePosition ?? '—' }} 位
          </span>
          <span class="sizes">{{ formatBytes(task.totalBytes) }}</span>
        </template>

        <!-- 已暂停 -->
        <template v-else-if="task.status === 'paused'">
          <div class="progress is-muted" role="progressbar" :aria-valuenow="percent" aria-valuemin="0" aria-valuemax="100" :aria-label="`${name} 下载进度`">
            <div class="progress-fill" :style="{ width: `${percent}%` }" />
          </div>
          <span class="state-label is-muted"><AppIcon :path="mdiPause" :size="15" /> 已暂停 · {{ percent }}%</span>
          <span class="sizes">{{ formatBytes(task.completedBytes) }} / {{ formatBytes(task.totalBytes) }}</span>
        </template>

        <!-- 已完成 -->
        <template v-else-if="task.status === 'complete'">
          <span class="state-label is-done"><AppIcon :path="mdiCheckCircleOutline" :size="15" /> 已完成</span>
          <span class="sizes">{{ formatBytes(task.totalBytes) }}</span>
          <span class="row-eta">{{ completedLabel }}</span>
        </template>

        <!-- 失败 -->
        <template v-else-if="task.status === 'error'">
          <span class="state-label is-error">
            <AppIcon :path="mdiAlertOutline" :size="15" />
            <span class="error-text" :title="errorText">{{ errorText }}</span>
          </span>
          <button type="button" class="inline-retry" :disabled="blocked || pending" @click.stop="actions.retry(task)">
            <AppIcon v-if="pending" :path="mdiLoading" :size="14" class="icon-spin" />
            {{ pending ? '重试中…' : '重试' }}
          </button>
        </template>

        <template v-else>
          <span class="state-label is-muted">正在移除…</span>
        </template>
      </div>
    </div>

    <div class="cell-speed">
      <span v-if="speedText" class="speed-text">{{ speedText }}</span>
    </div>

    <div class="row-actions" @click.stop>
      <button
        v-if="canToggle" type="button" class="icon-btn row-act row-pause"
        :aria-label="`${pauseLabel} ${name}`" :title="blocked ? '下载引擎暂不可用，无法操作' : pauseLabel"
        :disabled="blocked || pending" @click="actions.togglePause(task)"
      >
        <AppIcon :path="pending ? mdiLoading : task.status === 'paused' ? mdiPlay : mdiPause" :size="18" :class="{ 'icon-spin': pending }" />
      </button>
      <VMenu content-class="app-menu" location="bottom end" :offset="[0, 4]" @update:model-value="onMenuModel">
        <template #activator="{ props: menuProps }">
          <button type="button" class="icon-btn row-act" v-bind="menuProps" :aria-label="`更多操作：${name}`" title="更多操作">
            <AppIcon :path="mdiDotsVertical" :size="18" />
          </button>
        </template>
        <VList density="compact" class="row-menu" role="menu">
          <template v-for="item in menuItems" :key="item.key">
            <VDivider v-if="item.key === 'divider'" class="menu-divider" />
            <VListItem
              v-else :prepend-icon="item.icon" :title="item.label" :disabled="item.disabled"
              :class="{ 'menu-danger': item.danger }" role="menuitem" @click="onMenuClick(item.key)"
            />
          </template>
        </VList>
      </VMenu>
    </div>
  </div>
</template>

<style scoped lang="scss">
.task-row {
  height: var(--row-h);
  display: grid;
  grid-template-columns: var(--task-cols);
  align-items: center;
  column-gap: 2px;
  padding: var(--task-pad);
  background: var(--surface);
  border-bottom: 1px solid var(--border-subtle);
  position: relative;
  cursor: pointer;
  transition: background-color 120ms ease;
  scroll-margin-top: 8px;
}
.task-row:hover { background: var(--row-hover); }
.task-row:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; z-index: 1; }
.task-row.is-selected { background: var(--selected-bg); }
.task-row.is-selected:hover { background: var(--selected-bg-hover); }
.task-row.is-highlight { animation: row-highlight 3s ease-out; }
.task-row.is-error:hover { background: var(--row-hover); }
.cell-check { display: flex; align-items: center; justify-content: center; height: 100%; }
.check {
  width: 26px; height: 26px; display: inline-flex; align-items: center; justify-content: center; padding: 0;
  background: transparent; border: 0; cursor: pointer; border-radius: 5px; color: #fff;
}
.check::before {
  content: ''; width: 15px; height: 15px; border: 1.5px solid var(--check-border); border-radius: 4px;
  background: var(--surface); box-sizing: border-box; transition: background-color 100ms ease, border-color 100ms ease;
}
.check[aria-checked='true']::before { display: none; }
.check[aria-checked='true'] { background: var(--primary); border: 1px solid var(--primary); }
.check:hover::before { border-color: var(--primary); }
.check:hover[aria-checked='true'] { background: var(--primary-strong); }
.check:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.file-icon {
  width: 30px; height: 30px; border-radius: 7px; display: inline-flex; align-items: center; justify-content: center;
  background: var(--icon-bg); color: var(--text-2);
}
.file-icon.cat-video { color: var(--icon-video); }
.file-icon.cat-audio { color: var(--icon-audio); }
.file-icon.cat-archive { color: var(--icon-archive); }
.file-icon.cat-disc { color: var(--icon-disc); }
.file-icon.cat-document { color: var(--icon-doc); }
.file-icon.cat-magnet, .file-icon.cat-torrent { color: var(--primary-strong); }
.row-main { min-width: 0; padding-left: 4px; display: flex; flex-direction: column; justify-content: center; gap: 4px; height: 100%; }
.row-title { display: flex; align-items: center; gap: 6px; min-width: 0; height: 20px; }
.task-name {
  font-size: 13.5px; font-weight: 540; color: var(--text-1); line-height: 20px; letter-spacing: -0.003em;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; display: inline-block;
}
.task-name.is-meta { color: var(--text-2); font-weight: 500; }
.row-meta { display: flex; align-items: center; gap: 10px; min-width: 0; height: 18px; font-size: 12px; color: var(--text-3); line-height: 18px; }
.progress { flex: 1 1 100px; max-width: 400px; min-width: 46px; height: 4px; border-radius: 99px; background: var(--progress-track); overflow: hidden; }
.progress-fill { height: 100%; border-radius: 99px; background: var(--primary); transition: width 900ms linear; }
.progress.is-muted .progress-fill { background: var(--progress-muted); }
.pct { flex: none; width: 32px; text-align: right; color: var(--text-2); font-weight: 560; font-variant-numeric: tabular-nums; }
.sizes { flex: none; white-space: nowrap; font-variant-numeric: tabular-nums; color: var(--text-3); }
.row-eta { flex: none; white-space: nowrap; font-variant-numeric: tabular-nums; color: var(--text-3); }
.state-label { display: inline-flex; align-items: center; gap: 5px; min-width: 0; white-space: nowrap; font-variant-numeric: tabular-nums; }
.state-label.is-muted { color: var(--text-2); font-weight: 500; }
.state-label.is-done { color: var(--success-text); font-weight: 550; }
.state-label.is-error { color: var(--danger); font-weight: 500; min-width: 0; flex: 0 1 auto; }
.state-label.is-meta { color: var(--text-2); }
.error-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
.inline-retry {
  flex: none; display: inline-flex; align-items: center; gap: 4px; height: 24px; padding: 0 8px; margin-left: 2px;
  border: 1px solid var(--border-strong); border-radius: 5px; background: var(--surface); color: var(--text-1);
  font-size: 12px; font-weight: 550; cursor: pointer; font-family: inherit; white-space: nowrap;
}
.inline-retry:hover { border-color: var(--primary); color: var(--primary-strong); }
.inline-retry:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.inline-retry:disabled { opacity: 0.55; cursor: default; }
.cell-speed { text-align: right; padding-right: 2px; min-width: 0; }
.speed-text { font-size: 12.5px; color: var(--text-2); font-variant-numeric: tabular-nums; white-space: nowrap; }
.row-actions { display: flex; align-items: center; justify-content: flex-end; gap: 0; opacity: 0; visibility: hidden; transition: opacity 120ms ease, visibility 120ms ease; }
.task-row:hover .row-actions, .task-row:focus-within .row-actions, .task-row.is-menu-open .row-actions, .task-row.is-selected .row-actions { opacity: 1; visibility: visible; }
.row-act { width: 32px; height: 32px; color: var(--text-2); border-radius: 5px; }
.row-act:hover { background: var(--hover-strong); color: var(--text-1); }
.row-act:disabled { opacity: 0.4; cursor: default; }
@media (hover: none), (pointer: coarse) {
  .row-actions { opacity: 1; visibility: visible; }
  .check { width: 36px; height: 36px; }
  .row-act { width: 38px; height: 38px; }
}
@media (max-width: 1180px) { .row-eta { display: none; } }
@media (max-width: 860px) {
  .cell-speed { display: none; }
  .row-main { padding-left: 2px; }
}
@media (max-width: 640px) {
  .task-row { column-gap: 0; }
  .row-pause { display: none; }
  .row-actions { gap: 0; }
  .row-act { width: 40px; height: 40px; }
  .file-icon { width: 28px; height: 28px; }
  .task-name { font-size: 13px; }
  .row-meta { gap: 8px; }
  .progress { min-width: 36px; }
  .check { width: 38px; height: 38px; }
}
@keyframes row-highlight {
  0% { background: var(--highlight-bg); }
  55% { background: var(--highlight-bg); }
  100% { background: transparent; }
}
@media (prefers-reduced-motion: reduce) {
  .task-row, .progress-fill, .row-actions, .check::before { transition: none; }
  .task-row.is-highlight { animation: none; background: var(--highlight-bg); }
}
</style>
