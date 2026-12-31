<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onMounted, ref, watch } from 'vue';
import { VList, VListItem, VMenu, VDivider } from 'vuetify/components';
import {
  mdiAlertOutline, mdiCheck, mdiCheckCircleOutline, mdiClockOutline, mdiDeleteOutline, mdiDotsVertical,
  mdiEyeOutline, mdiFileCheckOutline, mdiFolderOpenOutline, mdiFolderOutline, mdiLinkVariant, mdiLoading, mdiPause, mdiPlay, mdiRestart, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useTaskActions } from '@/composables/useTaskActions';
import { useFnosHost } from '@/composables/useFnosHost';
import { describeTaskError } from '@/utils/errors';
import { fileContextLabel, fileContextNote, fileContextShortLabel, fileContextTone } from '@/utils/fileContext';
import { formatBytes, formatEta, formatSmartDateTime, formatSpeed, percentOf } from '@/utils/format';
import { categoryForTask, iconForTask } from '@/utils/icons';
import { taskDisplayName } from '@/utils/task';
import type { Task, TaskView } from '@/types/api';

const props = defineProps<{ tasks: Task[]; view: TaskView; selectedGids: string[]; highlightGids: string[] }>();
const emit = defineEmits<{
  (e: 'open', task: Task): void;
  (e: 'toggle-select', payload: { gid: string; shift: boolean }): void;
}>();

const tasksStore = useTasksStore();
const actions = useTaskActions();
const host = useFnosHost();
const selectedSet = computed(() => new Set(props.selectedGids));
const highlightSet = computed(() => new Set(props.highlightGids));

type Tone = 'active' | 'waiting' | 'paused' | 'complete' | 'error' | 'removing' | 'meta' | 'confirm';
interface MobileCard {
  task: Task; name: string; category: string; icon: string; isMeta: boolean; percent: number;
  statusLabel: string; tone: Tone; sizeText: string; speedText: string; etaText: string; timeText: string;
  errorText: string; subline: string; canToggle: boolean; pauseLabel: string; pending: boolean; blocked: boolean; isConfirm: boolean;
  fileLabel: string; fileTone: string; fileTitle: string;
}

const cards = computed<MobileCard[]>(() => props.tasks.map((task) => {
  const isMeta = task.metaPending === true && task.status === 'active';
  const isConfirm = task.awaitingConfirmation === true;
  const percent = task.status === 'complete' ? 100 : Math.min(99, Math.floor(percentOf(task.completedBytes, task.totalBytes)));
  let statusLabel = tr('未知');
  let tone: Tone = 'waiting';
  if (isConfirm) { statusLabel = tr('待确认'); tone = 'confirm'; }
  else if (isMeta) { statusLabel = tr('获取元数据'); tone = 'meta'; }
  else if (task.status === 'active') { statusLabel = tr('下载中'); tone = 'active'; }
  else if (task.status === 'waiting') { statusLabel = tr('等待中'); tone = 'waiting'; }
  else if (task.status === 'paused') { statusLabel = tr('已暂停'); tone = 'paused'; }
  else if (task.status === 'complete') { statusLabel = tr('已完成'); tone = 'complete'; }
  else if (task.status === 'error') { statusLabel = tr('失败'); tone = 'error'; }
  else if (task.status === 'removing') { statusLabel = tr('移除中'); tone = 'removing'; }
  const dir = task.dir?.trim() ?? '';
  const subline = task.status === 'waiting' && task.queuePosition != null
    ? tr('排队第 ') + task.queuePosition + tr(' 位') + (dir ? ' · ' + dir : '')
    : (dir ? tr('保存到 ') + dir : '');
  const pending = tasksStore.pendingGids[task.gid] === true;
  const fc = tasksStore.fileContexts[task.gid] ?? null;
  const fcLoading = tasksStore.fileContextLoading[task.gid] === true;
  const fcError = tasksStore.fileContextErrors[task.gid] ?? '';
  const fileLabel = fileContextShortLabel(fc, fcLoading, fcError);
  const fileNote = fileContextNote(fc, fcLoading, fcError);
  const fullLabel = fileContextLabel(fc, fcLoading, fcError);
  return {
    task, name: taskDisplayName(task), category: categoryForTask(task), icon: iconForTask(task), isMeta, percent,
    statusLabel, tone,
    sizeText: task.totalBytes > 0 ? formatBytes(task.totalBytes) : '—',
    speedText: task.status === 'active' && !isMeta ? formatSpeed(task.downloadSpeed) : '',
    etaText: task.status === 'active' && !isMeta ? formatEta(task.etaSeconds).replace(/^剩余\s*/, '') || '—' : '—',
    timeText: formatSmartDateTime((props.view === 'completed' ? task.completedAt : task.addedAt) ?? null),
    errorText: describeTaskError(task),
    subline,
    canToggle: props.view === 'downloads' && !isConfirm && (task.status === 'active' || task.status === 'waiting' || task.status === 'paused'),
    pauseLabel: task.status === 'paused' ? tr('继续') : tr('暂停'),
    pending, blocked: !tasksStore.canMutate, isConfirm,
    fileLabel, fileTone: fileContextTone(fc, fcLoading, fcError), fileTitle: fileNote ? fullLabel + tr('：') + fileNote : fullLabel,
  };
}));

onMounted(() => { void host.detect(); });
watch(() => props.tasks.map((task) => task.gid + ':' + task.status).join('|'), () => {
  for (const task of props.tasks) {
    if (task.status === 'complete') void tasksStore.loadFileContext(task.gid);
  }
}, { immediate: true });

type MenuKey = 'details' | 'open-file-manager' | 'confirm' | 'toggle' | 'retry' | 'copy-source' | 'copy-path' | 'remove' | 'delete' | 'divider';
interface MenuItem { key: MenuKey; label?: string; icon?: string; danger?: boolean; disabled?: boolean; hint?: string; }

function menuItems(card: MobileCard): MenuItem[] {
  const t = card.task;
  const items: MenuItem[] = [{ key: 'details', label: tr('查看详情'), icon: mdiEyeOutline }];
  if (card.isConfirm) {
    items.push({ key: 'confirm', label: tr('选择文件并开始下载'), icon: mdiFileCheckOutline, disabled: card.blocked || card.pending });
  }
  if (t.status === 'complete') {
    const ctx = tasksStore.fileContexts[t.gid] ?? null;
    const loading = tasksStore.fileContextLoading[t.gid] === true;
    const supported = host.hostSupported.value;
    const disabled = host.hostKind.value === null || !supported || loading || !ctx || !ctx.fileManagerPath;
    items.push({
      key: 'open-file-manager',
      label: supported ? tr('在文件管理器中打开') : tr('在文件管理器中打开（仅 fnOS 宿主）'),
      icon: mdiFolderOpenOutline,
      disabled,
      hint: host.hostKind.value === null ? tr('正在检测运行环境…')
        : !supported ? tr('请在 fnOS 桌面端或手机 App 中使用')
          : loading ? tr('正在检查任务文件…')
            : !ctx ? (tasksStore.fileContextErrors[t.gid] || tr('文件状态未知，请打开详情重新检查'))
              : !ctx.fileManagerPath ? fileContextLabel(ctx) : undefined,
    });
  }
  if (props.view === 'downloads' && card.canToggle) {
    items.push({ key: 'toggle', label: card.pauseLabel, icon: t.status === 'paused' ? mdiPlay : mdiPause, disabled: card.blocked || card.pending });
  }
  if (props.view === 'failed') items.push({ key: 'retry', label: tr('重试'), icon: mdiRestart, disabled: card.blocked || card.pending });
  items.push({ key: 'divider' });
  items.push({ key: 'copy-source', label: tr('复制源链接'), icon: mdiLinkVariant, disabled: !(t.uris?.length) });
  items.push({ key: 'copy-path', label: tr('复制保存路径'), icon: mdiFolderOutline });
  items.push({ key: 'divider' });
  if (props.view === 'completed') items.push({ key: 'remove', label: tr('移除记录（保留文件）'), icon: mdiDeleteOutline, disabled: card.blocked });
  else items.push({ key: 'remove', label: tr('移除任务'), icon: mdiDeleteOutline, disabled: card.blocked });
  items.push({ key: 'delete', label: tr('删除任务和文件…'), icon: mdiTrashCanOutline, danger: true, disabled: card.blocked });
  return items;
}

function onMenuClick(key: MenuKey, card: MobileCard): void {
  const t = card.task;
  switch (key) {
    case 'details': emit('open', t); break;
    case 'confirm': actions.openMagnetConfirm(t); break;
    case 'open-file-manager': void actions.openTaskFileManager(t); break;
    case 'toggle': void actions.togglePause(t); break;
    case 'retry': void actions.retry(t); break;
    case 'copy-source': void actions.copySource(t); break;
    case 'copy-path': void actions.copyPath(t); break;
    case 'remove': actions.askDelete('remove', [t.gid], 'menu'); break;
    case 'delete': actions.askDelete('delete', [t.gid], 'menu'); break;
  }
}

function onCardClick(event: MouseEvent, card: MobileCard): void {
  const target = event.target as HTMLElement | null;
  if (target?.closest('button, a, input, [role="menuitem"]')) return;
  if (window.getSelection()?.toString()) return;
  if (card.isConfirm) { actions.openMagnetConfirm(card.task); return; }
  emit('open', card.task);
}

const openMenuGid = ref<string | null>(null);
function onMenuModel(gid: string, value: boolean): void { openMenuGid.value = value ? gid : (openMenuGid.value === gid ? null : openMenuGid.value); }
</script>

<template>
  <div class="task-mobile-list" role="list" :aria-label="$t('任务列表')">
    <article
      v-for="card in cards" :key="card.task.gid" class="task-card" role="listitem"
      :class="{ 'is-selected': selectedSet.has(card.task.gid), 'is-highlight': highlightSet.has(card.task.gid), 'is-menu-open': openMenuGid === card.task.gid, 'is-confirm': card.isConfirm }"
      :data-task-gid="card.task.gid" tabindex="0" @click="onCardClick($event, card)"
      @keydown.enter.prevent="emit('open', card.task)"
    >
      <div class="card-top">
        <button
          type="button" class="check" role="checkbox" :aria-checked="selectedSet.has(card.task.gid) ? 'true' : 'false'"
          :aria-label="tr('选择 ') + card.name" @click.stop="emit('toggle-select', { gid: card.task.gid, shift: $event.shiftKey })"
        >
          <AppIcon v-if="selectedSet.has(card.task.gid)" :path="mdiCheck" :size="12" />
        </button>
        <span class="file-icon" :class="'cat-' + card.category" aria-hidden="true"><AppIcon :path="card.icon" :size="19" /></span>
        <div class="card-main">
          <div class="card-name">{{ card.name }}</div>
          <div v-if="card.task.status === 'error'" class="card-error">{{ card.errorText }}</div>
          <div v-else class="card-sub">{{ card.subline || card.timeText }}</div>
        </div>
        <span class="status-pill" :class="'tone-' + card.tone"><span class="status-dot" aria-hidden="true" />{{ card.statusLabel }}</span>
      </div>

      <div class="card-progress-row" :role="card.isMeta ? undefined : 'progressbar'" :aria-valuenow="card.isMeta ? undefined : card.percent" aria-valuemin="0" aria-valuemax="100">
        <div class="card-progress" :class="'tone-' + card.tone"><div class="card-progress-fill" :style="{ width: card.percent + '%' }" /></div>
        <span class="card-pct">{{ card.isMeta ? '—' : card.percent + '%' }}</span>
      </div>

      <div class="card-meta">
        <span v-if="card.task.status === 'complete'" class="file-state" :class="'tone-' + card.fileTone" :title="card.fileTitle">{{ card.fileLabel }}</span>
        <span v-if="card.sizeText !== '—'">{{ card.sizeText }}</span>
        <span v-if="card.speedText">{{ card.speedText }}</span>
        <span v-if="card.etaText !== '—'" class="card-eta"><AppIcon :path="mdiClockOutline" :size="12" /> {{ card.etaText }}</span>
        <span v-if="card.timeText" class="card-time">{{ card.timeText }}</span>
      </div>

      <div class="card-actions">
        <button v-if="card.isConfirm" type="button" class="card-btn card-btn--confirm" :disabled="card.blocked || card.pending" @click.stop="actions.openMagnetConfirm(card.task)">
          <AppIcon :path="mdiFileCheckOutline" :size="15" /> {{ $t('选择文件') }}
        </button>
        <button v-if="card.canToggle" type="button" class="card-btn" :disabled="card.blocked || card.pending" @click.stop="actions.togglePause(card.task)">
          <AppIcon :path="card.pending ? mdiLoading : card.task.status === 'paused' ? mdiPlay : mdiPause" :size="15" :class="{ 'icon-spin': card.pending }" /> {{ card.pauseLabel }}
        </button>
        <button v-if="props.view === 'failed'" type="button" class="card-btn" :disabled="card.blocked || card.pending" @click.stop="actions.retry(card.task)">
          <AppIcon :path="mdiRestart" :size="15" /> {{ $t('重试') }}
        </button>
        <VMenu content-class="app-menu" location="bottom end" :offset="[0, 4]" @update:model-value="(value: boolean) => onMenuModel(card.task.gid, value)">
          <template #activator="{ props: menuProps }">
            <button type="button" class="card-btn card-more" v-bind="menuProps" :aria-label="tr('更多操作：') + card.name" @click.stop>
              <AppIcon :path="mdiDotsVertical" :size="17" /> {{ $t('更多') }}
            </button>
          </template>
          <VList density="compact" role="menu">
            <template v-for="item in menuItems(card)" :key="item.key">
              <VDivider v-if="item.key === 'divider'" class="menu-divider" />
              <VListItem
                v-else :prepend-icon="item.icon" :title="item.label" :subtitle="item.hint" :disabled="item.disabled"
                :class="{ 'menu-danger': item.danger }" role="menuitem" @click="onMenuClick(item.key, card)"
              />
            </template>
          </VList>
        </VMenu>
      </div>
    </article>
  </div>
</template>

<style scoped lang="scss">
.task-mobile-list { flex: 1; min-height: 0; overflow-y: auto; overscroll-behavior: contain; padding: 2px 8px 14px; display: flex; flex-direction: column; gap: 8px; -webkit-overflow-scrolling: touch; }
.task-card { position: relative; padding: 10px 10px 9px; border: 1px solid var(--border); border-radius: 10px; background: var(--surface); box-shadow: 0 1px 2px rgba(0, 0, 0, 0.06); cursor: pointer; scroll-margin: 8px; }
.task-card:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.task-card.is-selected { border-color: var(--primary-border); background: var(--selected-bg); box-shadow: inset 2px 0 0 var(--primary); }
.task-card.is-highlight { animation: card-highlight 3s ease-out; }
.card-top { display: flex; align-items: flex-start; gap: 6px; min-width: 0; }
.check { position: relative; width: 34px; height: 34px; flex: none; display: inline-flex; align-items: center; justify-content: center; padding: 0; border: 0; border-radius: 6px; background: transparent; color: #fff; }
.check::before { content: ''; position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%); width: 18px; height: 18px; border: 1.5px solid var(--check-border); border-radius: 5px; background: var(--surface); box-sizing: border-box; }
.check[aria-checked='true']::before { background: var(--primary); border-color: var(--primary); }
.check .app-icon { position: relative; z-index: 1; }
.file-icon { flex: none; width: 34px; height: 34px; margin-top: 2px; border-radius: 9px; display: inline-flex; align-items: center; justify-content: center; background: var(--icon-bg); color: var(--text-2); }
.file-icon.cat-video { color: var(--icon-video); } .file-icon.cat-audio { color: var(--icon-audio); } .file-icon.cat-archive { color: var(--icon-archive); } .file-icon.cat-disc { color: var(--icon-disc); } .file-icon.cat-document { color: var(--icon-doc); }
.file-icon.cat-magnet, .file-icon.cat-torrent { color: var(--primary-strong); }
.card-main { flex: 1; min-width: 0; padding-top: 1px; }
.card-name { font-size: 13.5px; font-weight: 560; line-height: 19px; color: var(--text-1); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.card-sub { margin-top: 1px; font-size: 11px; line-height: 16px; color: var(--text-3); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.card-error { margin-top: 1px; font-size: 11px; line-height: 16px; color: var(--danger); overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.status-pill { flex: none; display: inline-flex; align-items: center; gap: 4px; height: 21px; padding: 0 6px; border: 1px solid var(--border-subtle); border-radius: 99px; background: var(--surface-subtle); font-size: 10.5px; font-weight: 550; color: var(--text-2); white-space: nowrap; margin-top: 5px; }
.status-dot { width: 5px; height: 5px; border-radius: 50%; background: currentColor; }
.status-pill.tone-active { color: var(--primary-strong); background: var(--primary-tint); border-color: var(--primary-border); }
.status-pill.tone-complete { color: var(--success-text); background: var(--success-bg); border-color: var(--success-border); }
.status-pill.tone-error { color: var(--danger-text); background: var(--danger-bg); border-color: var(--danger-border); }
.status-pill.tone-meta { color: var(--primary-strong); background: var(--primary-tint); border-color: var(--primary-border); }
.status-pill.tone-confirm { color: var(--warn-text); background: var(--warn-bg); border-color: var(--warn-border); }
.card-progress-row { display: flex; align-items: center; gap: 8px; margin-top: 8px; }
.card-progress { flex: 1; height: 5px; border-radius: 99px; background: var(--track); overflow: hidden; }
.card-progress-fill { height: 100%; border-radius: inherit; background: var(--primary); transition: width 180ms linear; }
.card-progress.tone-complete .card-progress-fill { background: var(--success); }
.card-progress.tone-error .card-progress-fill { background: var(--danger); }
.card-progress.tone-paused .card-progress-fill { background: var(--text-3); }
.card-progress.tone-confirm .card-progress-fill { background: var(--progress-muted); }
.card-pct { flex: none; min-width: 34px; text-align: right; font-size: 11px; font-variant-numeric: tabular-nums; color: var(--text-2); }
.card-meta { display: flex; align-items: center; gap: 4px 10px; flex-wrap: wrap; margin-top: 6px; font-size: 11px; line-height: 16px; color: var(--text-3); font-variant-numeric: tabular-nums; }
.file-state { color: var(--text-2); font-weight: 600; }
.file-state.tone-ok { color: var(--success-text); }
.file-state.tone-warn { color: var(--warn-text); }
.file-state.tone-danger { color: var(--danger); }
.file-state.tone-loading { color: var(--text-3); font-weight: 500; }
.card-eta { display: inline-flex; align-items: center; gap: 2px; }
.card-actions { display: flex; align-items: center; justify-content: flex-end; gap: 5px; margin-top: 7px; padding-top: 7px; border-top: 1px solid var(--border-subtle); }
.card-btn { display: inline-flex; align-items: center; justify-content: center; gap: 4px; height: 34px; padding: 0 10px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface); color: var(--text-2); font-size: 12px; font-weight: 550; font-family: inherit; cursor: pointer; }
.card-btn:disabled { opacity: 0.45; cursor: default; }
.card-btn--confirm { color: var(--primary-strong); border-color: var(--primary-border); background: var(--primary-tint); font-weight: 600; }
.card-more { margin-left: auto; border-color: transparent; background: transparent; }
.card-btn:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
@keyframes card-highlight { 0%, 55% { background: var(--highlight-bg); } 100% { background: var(--surface); } }
@media (prefers-reduced-motion: reduce) { .card-progress-fill { transition: none; } .task-card.is-highlight { animation: none; background: var(--highlight-bg); } }
</style>
