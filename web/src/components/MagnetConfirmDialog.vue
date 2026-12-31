<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { mdiAlertCircleOutline, mdiClose, mdiDeleteOutline, mdiFileCheckOutline, mdiLoading } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import AppCheck from '@/components/AppCheck.vue';
import { useTasksStore } from '@/stores/tasks';
import { useUiStore } from '@/stores/ui';
import { useTaskActions } from '@/composables/useTaskActions';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import { formatBytes } from '@/utils/format';
import { fileCategory, iconForCategory } from '@/utils/icons';
import { taskDisplayName } from '@/utils/task';
import type { Task } from '@/types/api';

const ui = useUiStore();
const tasks = useTasksStore();
const actions = useTaskActions();

const busy = ref<'confirm' | 'cancel' | null>(null);
const selected = ref<number[]>([]);
const errorText = ref('');

const open = computed(() => ui.magnetConfirmGid !== null);
const task = computed<Task | undefined>(() => (ui.magnetConfirmGid ? tasks.getTask(ui.magnetConfirmGid) : undefined));
const pending = computed(() => !!task.value && task.value.awaitingConfirmation === true);
const files = computed(() => task.value?.files ?? []);
const allIndexes = computed(() => files.value.map((f) => f.index));
const selectedSet = computed(() => new Set(selected.value));
const allSelected = computed(() => allIndexes.value.length > 0 && allIndexes.value.every((i) => selectedSet.value.has(i)));
const someSelected = computed(() => !allSelected.value && allIndexes.value.some((i) => selectedSet.value.has(i)));
const selectedBytes = computed(() => files.value.filter((f) => selectedSet.value.has(f.index)).reduce((sum, f) => sum + f.length, 0));
const totalBytes = computed(() => files.value.reduce((sum, f) => sum + f.length, 0));
const blocked = computed(() => !tasks.canMutate);
const name = computed(() => (task.value ? taskDisplayName(task.value) : ''));
const canConfirm = computed(() => !!task.value && pending.value && selected.value.length > 0 && busy.value === null && !blocked.value);

let lastKey = '';
watch(
  () => [ui.magnetConfirmGid, task.value?.files.map((f) => f.index).join(','), task.value?.awaitingConfirmation] as const,
  () => {
    const nextKey = (ui.magnetConfirmGid ?? '') + '|' + allIndexes.value.join(',') + '|' + (pending.value ? 'p' : 'x');
    if (nextKey === lastKey) return;
    lastKey = nextKey;
    errorText.value = '';
    // Default: every file selected. The user can uncheck files they do not want.
    selected.value = pending.value ? [...allIndexes.value] : [];
  },
  { immediate: true },
);

watch(open, (isOpen) => {
  if (isOpen) {
    busy.value = null;
    errorText.value = '';
  }
});

// If the task disappears elsewhere (or another tab confirms it), close the dialog.
watch(
  () => [open.value, task.value, pending.value] as const,
  ([isOpen, current, isPending]) => {
    if (isOpen && current && !isPending && busy.value === null) ui.closeMagnetConfirm();
    if (isOpen && !current && busy.value === null) ui.closeMagnetConfirm();
  },
);

function toggle(index: number): void {
  if (busy.value !== null) return;
  errorText.value = '';
  selected.value = selectedSet.value.has(index) ? selected.value.filter((i) => i !== index) : [...selected.value, index];
}

function toggleAll(): void {
  if (busy.value !== null) return;
  errorText.value = '';
  selected.value = allSelected.value ? [] : [...allIndexes.value];
}

function close(): void {
  if (busy.value !== null) return;
  ui.closeMagnetConfirm();
}

function onModel(value: boolean): void {
  if (!value) close();
}

async function confirm(): Promise<void> {
  const current = task.value;
  if (!current || busy.value !== null || blocked.value) return;
  if (!selected.value.length) {
    errorText.value = tr('至少选择一个要下载的文件。');
    return;
  }
  busy.value = 'confirm';
  errorText.value = '';
  const indexes = [...selected.value].sort((a, b) => a - b);
  try {
    await tasks.confirmMagnet(current.gid, indexes);
    ui.pushToast(tr('已确认 ') + indexes.length + tr(' 个文件，开始下载'), { tone: 'success' });
    ui.closeMagnetConfirm();
  } catch (e) {
    errorText.value = errorMessage(e, tr('确认失败，请稍后重试。'));
    if (getApi().kind === 'http') await tasks.refresh();
  } finally {
    busy.value = null;
  }
}

async function removePending(): Promise<void> {
  const current = task.value;
  if (!current || busy.value !== null || blocked.value) return;
  busy.value = 'cancel';
  try {
    await actions.executeDelete('remove', [current.gid]);
    ui.closeMagnetConfirm();
  } finally {
    busy.value = null;
  }
}
</script>

<template>
  <VDialog
    :model-value="open" width="620" max-width="calc(100vw - 24px)" :persistent="busy !== null"
    content-class="magnet-confirm-overlay" @update:model-value="onModel"
  >
    <div v-if="task" class="dialog-card mc-card" data-testid="magnet-confirm-dialog" role="document">
      <header class="mc-head">
        <span class="mc-symbol"><AppIcon :path="mdiFileCheckOutline" :size="21" /></span>
        <div class="mc-head-text">
          <h2 class="mc-title">{{ $t('确认要下载的文件') }}</h2>
          <p class="mc-sub" :title="name">{{ name }}</p>
        </div>
        <button type="button" class="icon-btn mc-close" :aria-label="$t('关闭')" :disabled="busy !== null" @click="close">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="mc-body">
        <p class="mc-lead">
          {{ $t('磁链元数据已解析完成。') }}<strong>{{ $t('确认前不会下载任何内容') }}</strong>{{ $t('；取消勾选的文件会跳过（aria2') }} <code>select-file</code>{{ $t('）。') }}
        </p>
        <div class="mc-dir"><span>{{ $t('保存到') }}</span><code :title="task.dir">{{ task.dir }}</code></div>

        <div v-if="!pending" class="mc-state">{{ $t('该任务已不处于待确认状态，请关闭窗口。') }}</div>
        <template v-else>
          <div class="mc-list-head">
            <AppCheck
              :model-value="allSelected" :indeterminate="someSelected" :label="allSelected ? tr('取消全选') : tr('全选')"
              :disabled="busy !== null" @update:model-value="toggleAll"
            />
            <button type="button" class="mc-select-all" :disabled="busy !== null" @click="toggleAll">
              {{ allSelected ? $t('取消全选') : $t('全选') }}
            </button>
            <span class="mc-count">{{ $t('已选 {selected} / {total} 个文件 · {size}', { selected: selected.length, total: files.length, size: formatBytes(selectedBytes) }) }}</span>
          </div>
          <div class="mc-files" role="group" :aria-label="$t('待下载文件')">
            <div
              v-for="file in files" :key="file.index" class="mc-file" :class="{ 'is-off': !selectedSet.has(file.index) }"
              :title="file.path" @click="toggle(file.index)"
            >
              <AppCheck
                :model-value="selectedSet.has(file.index)" :label="tr('下载 ') + file.name" :disabled="busy !== null"
                @update:model-value="toggle(file.index)" @click.stop
              />
              <AppIcon :path="iconForCategory(fileCategory(file.name))" :size="16" class="mc-file-icon" />
              <span class="mc-file-name">{{ file.name }}</span>
              <span class="mc-file-size">{{ formatBytes(file.length) }}</span>
            </div>
            <div v-if="!files.length" class="mc-empty">{{ $t('文件列表为空，请刷新后重试。') }}</div>
          </div>
          <p class="mc-total">
            {{ $t('共 {total} 个文件，合计 {size}；确认后开始下载已选的 {selected} 个文件。', { total: files.length, size: formatBytes(totalBytes), selected: selected.length }) }}
            <template v-if="selected.length < files.length">{{ $t('未勾选的 {n} 个文件不会下载。', { n: files.length - selected.length }) }}</template>
          </p>
        </template>

        <p v-if="errorText" class="mc-error" role="alert">
          <AppIcon :path="mdiAlertCircleOutline" :size="16" /> <span>{{ errorText }}</span>
        </p>
      </div>

      <footer class="mc-foot">
        <button type="button" class="btn mc-remove" :disabled="busy !== null || blocked" @click="removePending">
          <AppIcon :path="busy === 'cancel' ? mdiLoading : mdiDeleteOutline" :size="16" :class="{ 'icon-spin': busy === 'cancel' }" />
          {{ busy === 'cancel' ? $t('正在移除…') : $t('取消并移除任务') }}
        </button>
        <span class="mc-foot-spacer" />
        <button type="button" class="btn" :disabled="busy !== null" @click="close">{{ $t('稍后决定') }}</button>
        <button
          type="button" class="btn btn--primary" :disabled="!canConfirm" data-testid="confirm-magnet-download"
          @click="confirm"
        >
          <AppIcon :path="busy === 'confirm' ? mdiLoading : mdiFileCheckOutline" :size="16" :class="{ 'icon-spin': busy === 'confirm' }" />
          {{ busy === 'confirm' ? $t('正在开始…') : $t('确认并开始下载') }}
        </button>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.mc-card { width: 100%; max-height: min(88dvh, 760px); display: flex; flex-direction: column; }
.mc-head { flex: none; display: flex; align-items: flex-start; gap: 11px; padding: 18px 16px 12px 20px; }
.mc-symbol {
  width: 36px; height: 36px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center;
  background: var(--primary-tint); border: 1px solid var(--primary-border); color: var(--primary-strong); flex: none; margin-top: 1px;
}
.mc-head-text { flex: 1; min-width: 0; }
.mc-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; color: var(--text-1); letter-spacing: -0.008em; }
.mc-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.mc-close { width: 32px; height: 32px; color: var(--text-3); margin: -3px -2px 0 0; flex: none; }
.mc-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.mc-body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 4px; overscroll-behavior: contain; }
.mc-lead { margin: 0 0 9px; font-size: 13px; line-height: 1.65; color: var(--text-2); }
.mc-lead strong { color: var(--text-1); font-weight: 600; }
.mc-lead code { font-family: var(--font-mono); font-size: 11px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 4px; padding: 0 4px; }
.mc-dir { display: flex; align-items: baseline; gap: 7px; margin-bottom: 11px; font-size: 12px; color: var(--text-3); min-width: 0; }
.mc-dir span { flex: none; }
.mc-dir code { font-family: var(--font-mono); font-size: 11px; color: var(--text-2); overflow-wrap: anywhere; }
.mc-list-head { display: flex; align-items: center; gap: 4px; margin-bottom: 6px; min-height: 28px; }
.mc-select-all {
  height: 26px; padding: 0 6px; border: 0; border-radius: 5px; background: transparent; color: var(--primary-strong);
  font-size: 12px; font-weight: 550; cursor: pointer; font-family: inherit;
}
.mc-select-all:hover:not(:disabled) { background: var(--primary-tint); }
.mc-select-all:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.mc-select-all:disabled { opacity: 0.5; cursor: default; }
.mc-count { margin-left: auto; font-size: 11.5px; color: var(--text-3); font-variant-numeric: tabular-nums; white-space: nowrap; }
.mc-files { border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); max-height: 296px; overflow-y: auto; }
.mc-file { display: flex; align-items: center; gap: 7px; padding: 6px 10px 6px 6px; border-bottom: 1px solid var(--border-subtle); cursor: pointer; min-width: 0; }
.mc-file:last-child { border-bottom: 0; }
.mc-file:hover { background: var(--hover); }
.mc-file.is-off .mc-file-name, .mc-file.is-off .mc-file-size, .mc-file.is-off .mc-file-icon { color: var(--text-3); opacity: 0.72; }
.mc-file-icon { color: var(--text-3); flex: none; }
.mc-file-name { flex: 1; min-width: 0; font-size: 12.5px; font-weight: 500; color: var(--text-1); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.mc-file-size { flex: none; font-size: 11.5px; color: var(--text-3); font-variant-numeric: tabular-nums; white-space: nowrap; }
.mc-empty { padding: 12px; font-size: 12px; color: var(--text-3); text-align: center; }
.mc-total { margin: 8px 0 0; font-size: 11.5px; line-height: 1.55; color: var(--text-3); }
.mc-state { padding: 12px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 7px; font-size: 12px; }
.mc-error { display: flex; align-items: flex-start; gap: 6px; margin: 10px 0 0; padding: 8px 10px; border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger-text); border-radius: 6px; font-size: 12px; line-height: 1.55; }
.mc-error .app-icon { flex: none; margin-top: 1px; color: var(--danger); }
.mc-foot { flex: none; display: flex; align-items: center; gap: 8px; padding: 14px 20px 16px; border-top: 1px solid var(--border-subtle); margin-top: 12px; flex-wrap: wrap; }
.mc-foot-spacer { flex: 1; }
.mc-remove { color: var(--danger); border-color: transparent; background: transparent; padding: 0 8px; }
.mc-remove:hover:not(:disabled) { background: var(--danger-bg); border-color: var(--danger-border); }
@media (max-width: 560px) {
  .mc-head { padding: 16px 10px 10px 16px; }
  .mc-body { padding: 0 16px 4px; }
  .mc-foot { padding: 12px 16px 14px; }
  .mc-foot .btn:not(.mc-remove) { flex: 1; justify-content: center; }
  .mc-remove { width: 100%; justify-content: center; }
  .mc-count { white-space: normal; text-align: right; }
}
</style>
