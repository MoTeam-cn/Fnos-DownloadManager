<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import {
  mdiAlertOutline, mdiCheckCircleOutline, mdiChevronDown, mdiChevronUp, mdiClose, mdiDeleteOutline,
  mdiInformationOutline, mdiLoading, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useUiStore } from '@/stores/ui';
import type { DeleteMode } from '@/stores/ui';
import { useTaskActions } from '@/composables/useTaskActions';
import { errorMessage } from '@/utils/errors';
import { formatBytes } from '@/utils/format';
import { iconForTask } from '@/utils/icons';
import { taskDisplayName } from '@/utils/task';
import type { Task } from '@/types/api';

const ui = useUiStore();
const tasks = useTasksStore();
const actions = useTaskActions();

const busy = ref(false);
const expanded = ref(false);

interface Snapshot { mode: DeleteMode; fromClearAll: boolean; gids: string[]; targets: Task[]; }
const snapshot = ref<Snapshot | null>(null);

watch(() => ui.deleteRequest?.id, () => {
  const req = ui.deleteRequest;
  if (!req) return;
  snapshot.value = {
    mode: req.mode,
    fromClearAll: req.mode === 'clear',
    gids: [...req.gids],
    targets: req.gids.map((gid) => tasks.getTask(gid)).filter((t): t is Task => !!t),
  };
  expanded.value = false;
  busy.value = false;
}, { immediate: true });

const open = computed(() => !!ui.deleteRequest && !!snapshot.value);
const count = computed(() => snapshot.value?.gids.length ?? 0);
const targets = computed(() => snapshot.value?.targets ?? []);
const allComplete = computed(() => targets.value.length > 0 && targets.value.every((t) => t.status === 'complete'));
/** 语义：delete=删文件和任务；clear=只清记录；remove=停止并移除任务，保留文件。 */
const kind = computed<'delete' | 'clear' | 'remove'>(() => {
  const mode = snapshot.value?.mode ?? 'remove';
  if (mode === 'delete') return 'delete';
  if (mode === 'clear') return 'clear';
  return allComplete.value ? 'clear' : 'remove';
});
const isClearAll = computed(() => snapshot.value?.fromClearAll === true && kind.value === 'clear');

const totalBytes = computed(() => targets.value.reduce((sum, t) => sum + (Number.isFinite(t.totalBytes) ? t.totalBytes : 0), 0));
const unfinished = computed(() => targets.value.filter((t) => t.status === 'active' || t.status === 'waiting' || t.status === 'paused').length);
const uniqueDirs = computed(() => [...new Set(targets.value.map((t) => t.dir).filter(Boolean))]);

const copy = computed(() => {
  const n = count.value;
  if (kind.value === 'delete') {
    return {
      title: tr('删除任务和文件？'),
      icon: mdiTrashCanOutline,
      lead: n > 1 ? tr('将删除 {n} 个任务，并永久删除磁盘上已下载的文件。', { n }) : tr('将删除这个任务，并永久删除磁盘上已下载的文件。'),
      irreversible: tr('此操作无法恢复。文件将从磁盘上永久删除，不会进入回收站。'),
      confirm: n > 1 ? tr('删除 {n} 个任务和文件', { n }) : tr('删除任务和文件'),
    };
  }
  if (kind.value === 'clear') {
    return {
      title: isClearAll.value ? tr('清空已完成？') : tr('清除已完成记录？'),
      icon: mdiDeleteOutline,
      lead: n > 1 ? tr('将清除列表中的 {n} 条已完成记录，不会删除文件。', { n }) : tr('将清除列表中的这条已完成记录，不会删除文件。'),
      irreversible: '',
      confirm: n > 1 ? tr('清除 {n} 条记录', { n }) : tr('清除记录'),
    };
  }
  return {
    title: tr('移除任务？'),
    icon: mdiDeleteOutline,
    lead: n > 1 ? tr('将停止并从列表中移除 {n} 个任务，已下载的文件会保留在原位置。', { n }) : tr('将停止并从列表中移除这个任务，已下载的文件会保留在原位置。'),
    irreversible: '',
    confirm: n > 1 ? tr('移除 {n} 个任务', { n }) : tr('移除任务'),
  };
});

const visibleTargets = computed(() => (expanded.value ? targets.value : targets.value.slice(0, 3)));
const hiddenCount = computed(() => Math.max(0, targets.value.length - 3));

function close(): void {
  if (busy.value) return;
  ui.closeDeleteRequest();
}

function onModel(value: boolean): void {
  if (!value) close();
}

async function confirm(): Promise<void> {
  const snap = snapshot.value;
  if (!snap || busy.value || !count.value) return;
  busy.value = true;
  try {
    await actions.executeDelete(snap.mode, [...snap.gids]);
  } catch (e) {
    ui.pushToast(errorMessage(e, tr('操作失败，请稍后重试。')), { tone: 'error' });
  } finally {
    busy.value = false;
    ui.closeDeleteRequest();
  }
}

void tasks;
void mdiCheckCircleOutline;
</script>

<template>
  <VDialog :model-value="open" width="540" max-width="calc(100vw - 24px)" :persistent="busy" @update:model-value="onModel">
    <div v-if="snapshot" class="dialog-card delete-card" data-testid="delete-dialog" role="document">
      <header class="dialog-head">
        <span class="dialog-symbol" :class="{ 'is-danger': kind === 'delete' }">
          <AppIcon :path="copy.icon" :size="21" />
        </span>
        <div class="dialog-head-text">
          <h2 class="dialog-title">{{ copy.title }}</h2>
          <p class="dialog-sub">{{ $t('共 {n} {unit}', { n: count, unit: kind === 'clear' ? $t('条记录') : $t('个任务') }) }}<template v-if="totalBytes > 0">{{ $t(' · 合计 {size}', { size: formatBytes(totalBytes) }) }}</template></p>
        </div>
        <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="busy" @click="close">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="dialog-body">
        <p class="delete-lead">{{ copy.lead }}</p>

        <div class="del-list" :class="{ 'is-expanded': expanded }">
          <div v-for="t in visibleTargets" :key="t.gid" class="del-item">
            <span class="del-icon"><AppIcon :path="iconForTask(t)" :size="16" /></span>
            <span class="del-main">
              <span class="del-name" :title="taskDisplayName(t)">{{ taskDisplayName(t) }}</span>
              <span class="del-dir" :title="t.dir">{{ t.dir }}</span>
            </span>
            <span class="del-size">{{ t.totalBytes > 0 ? formatBytes(t.totalBytes) : $t('大小未知') }}</span>
          </div>
          <div v-if="targets.length === 0" class="del-empty">{{ $t('任务信息已更新，请关闭后重试。') }}</div>
        </div>
        <button v-if="hiddenCount > 0" type="button" class="del-more" :aria-expanded="expanded" @click="expanded = !expanded">
          <AppIcon :path="expanded ? mdiChevronUp : mdiChevronDown" :size="16" />
          {{ expanded ? $t('收起') : $t('展开其余 {n} 个任务', { n: hiddenCount }) }}
        </button>

        <!-- 删除：不可恢复警告 -->
        <div v-if="kind === 'delete'" class="notice notice--danger" role="note">
          <AppIcon :path="mdiAlertOutline" :size="17" />
          <div>
            <strong>{{ copy.irreversible }}</strong>
            <p v-if="unfinished > 0">{{ $t('其中 {n} 个任务尚未结束，会先停止下载再删除；未完成的文件也会一并移除。', { n: unfinished }) }}</p>
            <p v-if="uniqueDirs.length">{{ $t('涉及目录：') }}<code v-for="d in uniqueDirs" :key="d" class="notice-dir">{{ d }}</code></p>
          </div>
        </div>

        <!-- 移除 / 清除：保留文件说明 -->
        <div v-else class="notice notice--info" role="note">
          <AppIcon :path="mdiInformationOutline" :size="17" />
          <div>
            <strong>{{ $t('已下载的文件不会被删除，只移除任务记录。') }}</strong>
            <p v-if="kind === 'clear'">{{ $t('文件保留在原位置；如需删除文件，请在对应任务上选择「删除任务和文件…」。') }}</p>
            <p v-else>{{ $t('已暂停或正在下载的任务会先停止；文件保留在原位置。') }}</p>
            <p v-if="uniqueDirs.length" class="notice-dirs">{{ $t('文件保留在：') }}<code v-for="d in uniqueDirs" :key="d" class="notice-dir">{{ d }}</code></p>
          </div>
        </div>
      </div>

      <footer class="dialog-foot">
        <button type="button" class="btn" :disabled="busy" @click="close">{{ $t('取消') }}</button>
        <button
          type="button" class="btn" :class="kind === 'delete' ? 'btn--danger' : 'btn--primary'"
          :disabled="busy || count === 0" @click="confirm"
        >
          <AppIcon v-if="busy" :path="mdiLoading" :size="16" class="icon-spin" />
          <AppIcon v-else-if="kind === 'delete'" :path="mdiTrashCanOutline" :size="16" />
          {{ busy ? $t('正在处理…') : copy.confirm }}
        </button>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.delete-card { width: 100%; max-height: min(88dvh, 760px); display: flex; flex-direction: column; overflow: hidden; }
.dialog-head { display: flex; align-items: flex-start; gap: 11px; padding: 18px 16px 12px 20px; flex: none; }
.dialog-symbol { width: 36px; height: 36px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); flex: none; margin-top: 1px; }
.dialog-symbol.is-danger { background: var(--danger-bg); border-color: var(--danger-border); color: var(--danger); }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; color: var(--text-1); letter-spacing: -0.008em; }
.dialog-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); font-variant-numeric: tabular-nums; }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -3px -2px 0 0; flex: none; }
.dialog-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 10px; overscroll-behavior: contain; }
.delete-lead { margin: 0 0 11px; font-size: 13px; line-height: 1.65; color: var(--text-2); }
.del-list { border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); overflow: hidden; }
.del-list.is-expanded { max-height: 244px; overflow-y: auto; }
.del-item { display: flex; align-items: center; gap: 8px; padding: 7px 10px; border-bottom: 1px solid var(--border-subtle); min-width: 0; }
.del-item:last-child { border-bottom: 0; }
.del-icon { width: 26px; height: 26px; border-radius: 6px; background: var(--surface); color: var(--text-2); display: inline-flex; align-items: center; justify-content: center; flex: none; }
.del-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
.del-name { font-size: 12.5px; font-weight: 550; color: var(--text-1); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.del-dir { font-size: 11px; color: var(--text-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.del-size { flex: none; font-size: 11.5px; color: var(--text-3); font-variant-numeric: tabular-nums; white-space: nowrap; }
.del-empty { padding: 12px; font-size: 12px; color: var(--text-3); text-align: center; }
.del-more { display: inline-flex; align-items: center; gap: 4px; margin: 6px 0 0 -4px; height: 28px; padding: 0 6px; border: 0; background: transparent; color: var(--text-2); font-size: 12px; font-weight: 500; cursor: pointer; border-radius: 5px; font-family: inherit; }
.del-more:hover { background: var(--hover); color: var(--text-1); }
.del-more:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.notice { display: flex; align-items: flex-start; gap: 8px; border-radius: 7px; padding: 9px 10px; margin-top: 11px; font-size: 12px; line-height: 1.55; }
.notice > .app-icon { flex: none; margin-top: 2px; }
.notice strong { font-weight: 600; }
.notice p { margin: 3px 0 0; }
.notice--danger { background: var(--danger-bg); border: 1px solid var(--danger-border); color: var(--danger-text); }
.notice--danger > .app-icon { color: var(--danger); }
.notice--info { background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); }
.notice--info > .app-icon { color: var(--text-3); }
.notice-dir { display: inline-block; font-family: var(--font-mono); font-size: 10.5px; background: var(--surface); border: 1px solid var(--border-subtle); border-radius: 4px; padding: 0 4px; margin: 2px 4px 0 0; color: var(--text-2); overflow-wrap: anywhere; }
.notice-dirs { margin-top: 4px; }
.dialog-foot { display: flex; justify-content: flex-end; gap: 8px; padding: 14px 20px 16px; flex: none; border-top: 1px solid var(--border-subtle); }
@media (max-width: 560px) {
  .dialog-head { padding: 16px 10px 10px 16px; }
  .dialog-body { padding: 0 16px 4px; }
  .dialog-foot { padding: 12px 16px 14px; }
  .dialog-foot .btn { flex: 1; justify-content: center; }
}
</style>
