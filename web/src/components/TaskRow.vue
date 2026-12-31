<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onMounted, ref, watch } from 'vue';
import { VList, VListItem, VMenu, VTooltip, VDivider } from 'vuetify/components';
import {
  mdiAlertCircleOutline, mdiAlertOutline, mdiCheck, mdiCheckCircleOutline, mdiClockOutline, mdiContentCopy, mdiDeleteOutline, mdiDotsVertical,
  mdiEyeOutline, mdiFileCheckOutline, mdiFolderOpenOutline, mdiFolderOutline, mdiHelpCircleOutline, mdiLinkVariant, mdiLoading, mdiPause, mdiPlay, mdiRestart, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useTaskActions } from '@/composables/useTaskActions';
import { useFnosHost } from '@/composables/useFnosHost';
import { describeTaskError } from '@/utils/errors';
import { fileContextLabel, fileContextNote, fileContextShortLabel, fileContextTone } from '@/utils/fileContext';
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
const host = useFnosHost();
const menuOpen = ref(false);

const task = computed(() => props.task);
const name = computed(() => taskDisplayName(props.task));
const category = computed(() => categoryForTask(props.task));
const icon = computed(() => iconForTask(props.task));
const pending = computed(() => tasks.pendingGids[props.task.gid] === true);
const blocked = computed(() => !tasks.canMutate);
const isMeta = computed(() => props.task.metaPending === true && props.task.status === 'active');
const isConfirm = computed(() => props.task.awaitingConfirmation === true);
const percent = computed(() => {
  if (props.task.status === 'complete') return 100;
  return Math.min(99, Math.floor(percentOf(props.task.completedBytes, props.task.totalBytes)));
});
const statusInfo = computed<{ label: string; tone: 'active' | 'waiting' | 'paused' | 'complete' | 'error' | 'removing' | 'meta' | 'confirm' }>(() => {
  if (isMeta.value) return { label: tr('获取元数据'), tone: 'meta' };
  if (isConfirm.value) return { label: tr('待确认'), tone: 'confirm' };
  switch (props.task.status) {
    case 'active': return { label: tr('下载中'), tone: 'active' };
    case 'waiting': return { label: tr('等待中'), tone: 'waiting' };
    case 'paused': return { label: tr('已暂停'), tone: 'paused' };
    case 'complete': return { label: tr('已完成'), tone: 'complete' };
    case 'error': return { label: tr('失败'), tone: 'error' };
    case 'removing': return { label: tr('移除中'), tone: 'removing' };
    default: return { label: tr('未知'), tone: 'waiting' };
  }
});
const sizeText = computed(() => (props.task.totalBytes > 0 ? formatBytes(props.task.totalBytes) : '—'));
const sizeTitle = computed(() => (props.task.totalBytes > 0
  ? tr('已完成 ') + formatBytes(props.task.completedBytes) + tr(' / 共 ') + formatBytes(props.task.totalBytes)
  : tr('大小未知')));
const etaText = computed(() => {
  if (props.task.status !== 'active' || isMeta.value) return '—';
  return formatEta(props.task.etaSeconds).replace(/^剩余\s*/, '') || '—';
});
const connText = computed(() => (props.task.status === 'active' && !isMeta.value ? String(props.task.connections ?? 0) : '—'));
const timeValue = computed(() => (props.view === 'completed' ? props.task.completedAt : props.task.addedAt));
const timeText = computed(() => formatSmartDateTime(timeValue.value ?? null));
const timeTitle = computed(() => (props.view === 'completed' ? tr('完成时间：') : tr('添加时间：')) + (timeValue.value ?? '—'));
const sublineText = computed(() => {
  if (isConfirm.value) {
    return tr('已解析 ') + props.task.filesCount + tr(' 个文件 · 共 ') + formatBytes(props.task.totalBytes) + tr(' · 确认后开始下载');
  }
  const dir = props.task.dir?.trim();
  if (props.task.status === 'waiting' && props.task.queuePosition != null) {
    return tr('排队第 ') + props.task.queuePosition + tr(' 位') + (dir ? ' · ' + dir : '');
  }
  return dir ? tr('保存到 ') + dir : '';
});
const errorText = computed(() => describeTaskError(props.task));
const speedText = computed(() => (props.task.status === 'active' && !isMeta.value ? formatSpeed(props.task.downloadSpeed) : ''));
const completedLabel = computed(() => formatSmartDateTime(props.task.completedAt));
const canToggle = computed(() => props.view === 'downloads' && !isConfirm.value && (props.task.status === 'active' || props.task.status === 'waiting' || props.task.status === 'paused'));
const pauseLabel = computed(() => (props.task.status === 'paused' ? tr('继续') : tr('暂停')));

// 已完成任务：本地文件存在性（按需加载，不轮询）。
const fileContext = computed(() => tasks.fileContexts[props.task.gid] ?? null);
const fileContextLoading = computed(() => tasks.fileContextLoading[props.task.gid] === true);
const fileContextError = computed(() => tasks.fileContextErrors[props.task.gid] ?? '');
const fileState = computed(() => {
  const tone = fileContextTone(fileContext.value, fileContextLoading.value, fileContextError.value);
  const label = fileContextShortLabel(fileContext.value, fileContextLoading.value, fileContextError.value);
  const fullLabel = fileContextLabel(fileContext.value, fileContextLoading.value, fileContextError.value);
  const note = fileContextNote(fileContext.value, fileContextLoading.value, fileContextError.value);
  const icon = tone === 'ok' ? mdiCheckCircleOutline
    : tone === 'danger' ? mdiAlertCircleOutline
      : tone === 'warn' ? mdiAlertOutline
        : tone === 'loading' ? mdiLoading : mdiHelpCircleOutline;
  return { tone, label, icon, title: note ? tr('{label}：{note}', { label: fullLabel, note }) : fullLabel };
});

const fileManagerItem = computed<MenuItem>(() => {
  const ctx = fileContext.value;
  if (host.hostKind.value === null) {
    return { key: 'open-file-manager', label: tr('在文件管理器中打开'), icon: mdiFolderOpenOutline, disabled: true, hint: tr('正在检测运行环境…') };
  }
  if (!host.hostSupported.value) {
    return {
      key: 'open-file-manager', label: tr('在文件管理器中打开（仅 fnOS 宿主）'), icon: mdiFolderOpenOutline, disabled: true,
      hint: tr('请在 fnOS 桌面端或手机 App 中使用'),
    };
  }
  if (fileContextLoading.value) return { key: 'open-file-manager', label: tr('在文件管理器中打开'), icon: mdiFolderOpenOutline, disabled: true, hint: tr('正在检查任务文件…') };
  if (!ctx) return { key: 'open-file-manager', label: tr('在文件管理器中打开'), icon: mdiFolderOpenOutline, disabled: true, hint: fileContextError.value || tr('文件状态未知，请打开详情重新检查') };
  if (!ctx.fileManagerPath) return { key: 'open-file-manager', label: tr('在文件管理器中打开'), icon: mdiFolderOpenOutline, disabled: true, hint: fileContextLabel(ctx) };
  return { key: 'open-file-manager', label: tr('在文件管理器中打开'), icon: mdiFolderOpenOutline };
});

type MenuKey = 'details' | 'open-file-manager' | 'confirm' | 'toggle' | 'retry' | 'copy-source' | 'copy-path' | 'remove' | 'delete' | 'divider';
interface MenuItem { key: MenuKey; label?: string; icon?: string; danger?: boolean; disabled?: boolean; hint?: string; }

const menuItems = computed<MenuItem[]>(() => {
  const t = props.task;
  const items: MenuItem[] = [{ key: 'details', label: tr('查看详情'), icon: mdiEyeOutline }];
  if (t.status === 'complete') items.push(fileManagerItem.value);
  if (isConfirm.value) {
    items.push({ key: 'confirm', label: tr('选择文件并开始下载'), icon: mdiFileCheckOutline, disabled: blocked.value || pending.value });
  }
  if (props.view === 'downloads' && canToggle.value) {
    items.push({ key: 'toggle', label: pauseLabel.value, icon: t.status === 'paused' ? mdiPlay : mdiPause, disabled: blocked.value || pending.value });
  }
  if (props.view === 'failed') {
    items.push({ key: 'retry', label: tr('重试'), icon: mdiRestart, disabled: blocked.value || pending.value });
  }
  items.push({ key: 'divider' });
  items.push({ key: 'copy-source', label: tr('复制源链接'), icon: mdiLinkVariant, disabled: !(t.uris?.length) });
  items.push({ key: 'copy-path', label: tr('复制保存路径'), icon: mdiFolderOutline });
  items.push({ key: 'divider' });
  if (props.view === 'completed') {
    items.push({ key: 'remove', label: tr('移除记录（保留文件）'), icon: mdiDeleteOutline, disabled: blocked.value });
  } else {
    items.push({ key: 'remove', label: tr('移除任务'), icon: mdiDeleteOutline, disabled: blocked.value });
  }
  items.push({ key: 'delete', label: tr('删除任务和文件…'), icon: mdiTrashCanOutline, danger: true, disabled: blocked.value });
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
    if (isConfirm.value) actions.openMagnetConfirm(props.task);
    else if (props.task.status === 'error') void actions.retry(props.task);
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
    case 'open-file-manager': void actions.openTaskFileManager(t); break;
    case 'confirm': actions.openMagnetConfirm(t); break;
    case 'toggle': void actions.togglePause(t); break;
    case 'retry': void actions.retry(t); break;
    case 'copy-source': void actions.copySource(t); break;
    case 'copy-path': void actions.copyPath(t); break;
    case 'remove': actions.askDelete('remove', [t.gid], 'menu'); break;
    case 'delete': actions.askDelete('delete', [t.gid], 'menu'); break;
  }
}

function onMenuModel(value: boolean): void { menuOpen.value = value; }

onMounted(() => {
  void host.detect();
  // Visible completed rows check their files once; cached afterwards, rechecked on refresh/drawer open.
  if (props.task.status === 'complete') void tasks.loadFileContext(props.task.gid);
});

watch(() => props.task.status, (status, previous) => {
  if (status === 'complete' && previous !== 'complete') void tasks.loadFileContext(props.task.gid);
});

void mdiContentCopy;
</script>

<template>
  <div
    class="task-row" :class="{ 'is-selected': selected, 'is-highlight': highlighted, 'is-menu-open': menuOpen, 'is-error': task.status === 'error', 'is-confirm': isConfirm }"
    :data-task-gid="task.gid" tabindex="0" @click="onRowClick" @keydown="onRowKeydown" @focusin="onFocusIn"
  >
    <div class="cell cell-check task-col-check" @click.stop>
      <button
        type="button" class="check" role="checkbox" :aria-checked="selected ? 'true' : 'false'"
        :aria-label="tr('选择 ') + name" @click="onCheckClick"
      >
        <AppIcon v-if="selected" :path="mdiCheck" :size="12" />
      </button>
    </div>

    <div class="cell cell-name task-col-name">
      <span class="file-icon" :class="'cat-' + category" aria-hidden="true"><AppIcon :path="icon" :size="17" /></span>
      <div class="name-main">
        <div class="name-line">
          <VTooltip v-if="!isMeta" :text="name" location="top" :open-delay="500">
            <template #activator="{ props: tipProps }">
              <span class="task-name" v-bind="tipProps">{{ name }}</span>
            </template>
          </VTooltip>
          <span v-else class="task-name is-meta">{{ name }}</span>
        </div>
        <div v-if="task.status === 'error'" class="name-sub is-error">
          <span class="error-text" :title="errorText">{{ errorText }}</span>
          <button type="button" class="inline-retry" :disabled="blocked || pending" @click.stop="actions.retry(task)">
            <AppIcon v-if="pending" :path="mdiLoading" :size="12" class="icon-spin" />
            {{ pending ? $t('重试中…') : $t('重试') }}
          </button>
        </div>
        <div v-else class="name-sub">
          <span
            v-if="task.status === 'complete'" class="file-state" :class="'tone-' + fileState.tone"
            :title="fileState.title"
          >
            <AppIcon :path="fileState.icon" :size="12" :class="{ 'icon-spin': fileState.tone === 'loading' }" />
            <span class="file-state-text">{{ fileState.label }}</span>
          </span>
          <span class="sub-text" :title="sublineText">{{ sublineText }}</span>
          <button v-if="isConfirm" type="button" class="inline-confirm" :disabled="blocked || pending" @click.stop="actions.openMagnetConfirm(task)">
            {{ $t('选择文件') }}
          </button>
        </div>
      </div>
    </div>

    <div class="cell cell-size num task-col-size" :title="sizeTitle">{{ sizeText }}</div>

    <div
      class="cell cell-progress task-col-progress"
      :role="isMeta ? undefined : 'progressbar'" :aria-valuenow="isMeta ? undefined : percent"
      aria-valuemin="0" aria-valuemax="100" :aria-label="name + tr(' 下载进度')"
    >
      <div class="progress" :class="'tone-' + statusInfo.tone">
        <div class="progress-fill" :style="{ width: percent + '%' }" />
      </div>
      <span class="pct">{{ isMeta ? '—' : percent + '%' }}</span>
    </div>

    <div class="cell cell-status task-col-status">
      <span class="status-pill" :class="'tone-' + statusInfo.tone" :title="statusInfo.label">
        <span class="status-dot" aria-hidden="true" />{{ statusInfo.label }}
      </span>
    </div>

    <div class="cell cell-speed num task-col-speed" :class="{ 'is-empty': !speedText }">{{ speedText || '—' }}</div>
    <div class="cell cell-eta num task-col-eta" :class="{ 'is-empty': etaText === '—' }">{{ etaText }}</div>
    <div class="cell cell-conn num task-col-conn" :class="{ 'is-empty': connText === '—' }">{{ connText }}</div>
    <div class="cell cell-time task-col-time" :title="timeTitle">{{ timeText }}</div>

    <div class="cell cell-actions task-col-actions" @click.stop>
      <button
        v-if="isConfirm" type="button" class="icon-btn row-act row-confirm" :aria-label="tr('选择文件并确认：') + name"
        :title="blocked ? tr('下载引擎暂不可用，无法操作') : tr('选择文件并确认')" :disabled="blocked || pending"
        @click="actions.openMagnetConfirm(task)"
      >
        <AppIcon :path="pending ? mdiLoading : mdiFileCheckOutline" :size="17" :class="{ 'icon-spin': pending }" />
      </button>
      <button
        v-if="canToggle" type="button" class="icon-btn row-act row-pause"
        :aria-label="pauseLabel + ' ' + name" :title="blocked ? tr('下载引擎暂不可用，无法操作') : pauseLabel"
        :disabled="blocked || pending" @click="actions.togglePause(task)"
      >
        <AppIcon :path="pending ? mdiLoading : task.status === 'paused' ? mdiPlay : mdiPause" :size="17" :class="{ 'icon-spin': pending }" />
      </button>
      <VMenu content-class="app-menu" location="bottom end" :offset="[0, 4]" @update:model-value="onMenuModel">
        <template #activator="{ props: menuProps }">
          <button type="button" class="icon-btn row-act" v-bind="menuProps" :aria-label="tr('更多操作：') + name" :title="$t('更多操作')">
            <AppIcon :path="mdiDotsVertical" :size="17" />
          </button>
        </template>
        <VList density="compact" class="row-menu" role="menu">
          <template v-for="item in menuItems" :key="item.key">
            <VDivider v-if="item.key === 'divider'" class="menu-divider" />
            <VListItem
              v-else :prepend-icon="item.icon" :title="item.label" :subtitle="item.hint" :disabled="item.disabled"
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
  column-gap: var(--task-gap, 8px);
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
.task-row.is-selected { background: var(--selected-bg); box-shadow: inset 2px 0 0 var(--primary); }
.task-row.is-selected:hover { background: var(--selected-bg-hover); }
.task-row.is-highlight { animation: row-highlight 3s ease-out; }

.cell { min-width: 0; }
.num { text-align: right; font-variant-numeric: tabular-nums; white-space: nowrap; }
.is-empty { color: var(--text-3); opacity: 0.55; }

.cell-check { display: flex; align-items: center; justify-content: center; height: 100%; }
.check {
  position: relative; width: 26px; height: 26px; display: inline-flex; align-items: center; justify-content: center; padding: 0;
  background: transparent; border: 0; cursor: pointer; border-radius: 5px; color: #fff;
}
.check::before {
  content: ''; position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%);
  width: 16px; height: 16px; border: 1.5px solid var(--check-border); border-radius: 4px;
  background: var(--surface); box-sizing: border-box; transition: background-color 100ms ease, border-color 100ms ease;
}
.check[aria-checked='true']::before { background: var(--primary); border-color: var(--primary); }
.check[aria-checked='true'] .app-icon { position: relative; z-index: 1; }
.check:hover::before { border-color: var(--primary); }
.check:hover[aria-checked='true']::before { background: var(--primary-strong); border-color: var(--primary-strong); }
.check:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }

.cell-name { display: flex; align-items: center; gap: 8px; overflow: hidden; }
.file-icon {
  flex: none; width: 28px; height: 28px; border-radius: 7px; display: inline-flex; align-items: center; justify-content: center;
  background: var(--icon-bg); color: var(--text-2);
}
.file-icon.cat-video { color: var(--icon-video); }
.file-icon.cat-audio { color: var(--icon-audio); }
.file-icon.cat-archive { color: var(--icon-archive); }
.file-icon.cat-disc { color: var(--icon-disc); }
.file-icon.cat-document { color: var(--icon-doc); }
.file-icon.cat-magnet, .file-icon.cat-torrent { color: var(--primary-strong); }
.name-main { min-width: 0; flex: 1; display: flex; flex-direction: column; justify-content: center; gap: 1px; height: 100%; }
.name-line { display: flex; align-items: center; gap: 6px; min-width: 0; height: 19px; }
.task-name {
  font-size: 13px; font-weight: 560; color: var(--text-1); line-height: 19px; letter-spacing: -0.003em;
  white-space: nowrap; overflow: hidden; text-overflow: ellipsis; max-width: 100%; display: inline-block;
}
.task-name.is-meta { color: var(--text-2); font-weight: 500; }
.name-sub { display: flex; align-items: center; gap: 6px; min-width: 0; height: 16px; font-size: 11px; line-height: 16px; color: var(--text-3); }
.name-sub.is-error { color: var(--danger); font-weight: 500; gap: 4px; }
.sub-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; max-width: 100%; }
.file-state { flex: none; display: inline-flex; align-items: center; gap: 3px; font-size: 11px; font-weight: 600; line-height: 16px; white-space: nowrap; }
.file-state::after { content: '·'; margin-left: 2px; color: var(--text-3); font-weight: 400; }
.file-state.tone-ok { color: var(--success-text); }
.file-state.tone-warn { color: var(--warn-text); }
.file-state.tone-danger { color: var(--danger); }
.file-state.tone-muted { color: var(--text-3); }
.file-state.tone-loading { color: var(--text-3); font-weight: 500; }
.error-text { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; min-width: 0; }
.inline-retry {
  flex: none; display: inline-flex; align-items: center; gap: 3px; height: 20px; padding: 0 6px;
  border: 1px solid var(--danger-border); border-radius: 4px; background: var(--surface); color: var(--danger-text);
  font-size: 11px; font-weight: 600; cursor: pointer; font-family: inherit; white-space: nowrap;
}
.inline-retry:hover { border-color: var(--danger); }
.inline-retry:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.inline-retry:disabled { opacity: 0.55; cursor: default; }
.inline-confirm {
  flex: none; display: inline-flex; align-items: center; gap: 3px; height: 20px; padding: 0 7px;
  border: 1px solid var(--primary-border); border-radius: 4px; background: var(--primary-tint); color: var(--primary-strong);
  font-size: 11px; font-weight: 600; cursor: pointer; font-family: inherit; white-space: nowrap;
}
.inline-confirm:hover:not(:disabled) { border-color: var(--primary); }
.inline-confirm:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.inline-confirm:disabled { opacity: 0.55; cursor: default; }

.cell-size { font-size: 12px; font-weight: 500; color: var(--text-2); }
.cell-speed { font-size: 12px; font-weight: 560; color: var(--text-2); }
.cell-eta, .cell-conn { font-size: 12px; color: var(--text-3); }
.cell-time { font-size: 11.5px; color: var(--text-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-variant-numeric: tabular-nums; }

.cell-progress { display: flex; align-items: center; gap: 7px; }
.progress { flex: 1; min-width: 18px; height: 4px; border-radius: 99px; background: var(--progress-track); overflow: hidden; }
.progress-fill { height: 100%; border-radius: 99px; background: var(--primary); transition: width 900ms linear; }
.progress.tone-complete .progress-fill { background: var(--success); }
.progress.tone-error .progress-fill { background: var(--danger); }
.progress.tone-waiting .progress-fill, .progress.tone-paused .progress-fill, .progress.tone-removing .progress-fill, .progress.tone-meta .progress-fill, .progress.tone-confirm .progress-fill { background: var(--progress-muted); }
.pct { flex: none; width: 34px; text-align: right; font-size: 11.5px; font-weight: 600; color: var(--text-2); font-variant-numeric: tabular-nums; }

.cell-status { display: flex; align-items: center; }
.status-pill {
  display: inline-flex; align-items: center; gap: 5px; height: 22px; max-width: 100%; padding: 0 7px;
  border: 1px solid var(--border); border-radius: 999px; background: var(--surface-subtle); color: var(--text-2);
  font-size: 11.5px; font-weight: 600; line-height: 1; white-space: nowrap; overflow: hidden;
}
.status-dot { width: 6px; height: 6px; flex: none; border-radius: 50%; background: currentColor; }
.status-pill.tone-active, .status-pill.tone-meta { color: var(--primary-strong); background: var(--primary-tint); border-color: var(--primary-border); }
.status-pill.tone-complete { color: var(--success-text); background: var(--success-bg); border-color: var(--success-border); }
.status-pill.tone-error { color: var(--danger); background: var(--danger-bg); border-color: var(--danger-border); }
.status-pill.tone-waiting { color: var(--warn-text); background: var(--warn-bg); border-color: var(--warn-border); }
.status-pill.tone-paused { color: var(--text-2); background: var(--surface-subtle); border-color: var(--border); }
.status-pill.tone-removing { color: var(--text-3); background: var(--surface-subtle); border-color: var(--border); }
.status-pill.tone-confirm { color: var(--warn-text); background: var(--warn-bg); border-color: var(--warn-border); }

.cell-actions { display: flex; align-items: center; justify-content: flex-end; gap: 0; opacity: 0; visibility: hidden; transition: opacity 120ms ease, visibility 120ms ease; }
.task-row:hover .cell-actions, .task-row:focus-within .cell-actions, .task-row.is-menu-open .cell-actions, .task-row.is-selected .cell-actions { opacity: 1; visibility: visible; }
.row-act { width: 30px; height: 30px; color: var(--text-2); border-radius: 5px; }
.row-act:hover { background: var(--hover-strong); color: var(--text-1); }
.row-act:disabled { opacity: 0.4; cursor: default; }
.task-row.is-confirm .cell-actions { opacity: 1; visibility: visible; }
.row-confirm { color: var(--primary-strong); }
.row-confirm:hover:not(:disabled) { background: var(--primary-tint); color: var(--primary-strong); }

@media (hover: none), (pointer: coarse) {
  .cell-actions { opacity: 1; visibility: visible; }
  .check { width: 30px; height: 30px; }
  .row-act { width: 32px; height: 32px; }
}
@media (max-width: 640px) {
  .task-name { font-size: 12.5px; }
  .name-sub:not(.is-error) { display: none; }
  .name-sub.is-error { height: 18px; }
  .inline-retry { height: 20px; padding: 0 5px; }
  .inline-confirm { display: none; }
  .cell-progress { gap: 5px; }
  .pct { width: 28px; font-size: 11px; }
  .status-pill { padding: 0 5px; gap: 3px; font-size: 10.5px; }
  .row-act { width: 36px; height: 36px; }
  .row-pause { display: none; }
  .cell-check { justify-content: flex-start; }
  .check { width: 30px; height: 30px; }
}
@media (max-width: 480px) {
  .file-icon { display: none; }
  .cell-name { gap: 0; }
}
@keyframes row-highlight {
  0% { background: var(--highlight-bg); }
  55% { background: var(--highlight-bg); }
  100% { background: transparent; }
}
@media (prefers-reduced-motion: reduce) {
  .task-row, .progress-fill, .cell-actions, .check::before { transition: none; }
  .task-row.is-highlight { animation: none; background: var(--highlight-bg); }
}
</style>
