<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { mdiClose, mdiContentCopy, mdiDownload, mdiTrayArrowDown } from '@mdi/js';
import { t as tr } from '@/i18n';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useUiStore } from '@/stores/ui';
import { copyText } from '@/utils/clipboard';
import { collectUnfinished, formatUnfinishedExport, unfinishedExportName } from '@/utils/unfinished';
import type { UnfinishedCollection } from '@/utils/unfinished';

const props = defineProps<{ show: boolean }>();
const emit = defineEmits<{ (e: 'update:show', value: boolean): void }>();

const tasks = useTasksStore();
const ui = useUiStore();
const textareaRef = ref<HTMLTextAreaElement | null>(null);

const EMPTY_COLLECTION: UnfinishedCollection = {
  entries: [],
  taskCount: 0,
  skippedTasks: 0,
  statusCounts: { active: 0, waiting: 0, paused: 0, error: 0 },
};

/** 打开时固定导出时间戳；任务列表变化时条目仍实时更新。 */
const exportedAt = ref(new Date());

watch(() => props.show, (shown) => {
  if (shown) exportedAt.value = new Date();
});

const collection = computed<UnfinishedCollection>(() => (props.show ? collectUnfinished(tasks.tasks) : EMPTY_COLLECTION));
const exportText = computed(() => formatUnfinishedExport(collection.value, exportedAt.value));
const hasEntries = computed(() => collection.value.entries.length > 0);

function close(): void {
  emit('update:show', false);
}

function onModel(value: boolean): void {
  if (!value) close();
}

function selectAll(): void {
  const el = textareaRef.value;
  if (!el) return;
  el.select();
  window.setTimeout(() => {
    if (document.activeElement === el && el.selectionStart === el.selectionEnd) el.select();
  }, 0);
}

async function copyList(): Promise<void> {
  if (!hasEntries.value) return;
  const ok = await copyText(exportText.value);
  if (ok) ui.pushToast(tr('已复制未完成清单，可粘贴到 PikPakWeb'), { tone: 'success' });
  else ui.pushToast(tr('复制失败，请手动选择文本复制。'), { tone: 'error' });
}

function downloadTxt(): void {
  if (!hasEntries.value) return;
  const blob = new Blob([exportText.value], { type: 'text/plain;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = unfinishedExportName(new Date());
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
  ui.pushToast(tr('未完成清单已导出为 .txt 文件'), { tone: 'success' });
}
</script>

<template>
  <VDialog :model-value="show" width="600" max-width="calc(100vw - 24px)" @update:model-value="onModel">
    <div v-if="show" class="dialog-card unfinished-card" data-testid="unfinished-export-dialog" role="document">
      <header class="dialog-head">
        <span class="dialog-symbol">
          <AppIcon :path="mdiTrayArrowDown" :size="21" />
        </span>
        <div class="dialog-head-text">
          <h2 class="dialog-title">{{ $t('导出未完成清单') }}</h2>
          <p class="dialog-sub">{{ $t('未完成任务 {tasks} 个 · 未完成文件 {files} 个', { tasks: collection.taskCount, files: collection.entries.length }) }}</p>
        </div>
        <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" @click="close">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="dialog-body">
        <p class="unfinished-lead">{{ $t('把未完成任务中尚未下载完的文件导出成清单，整段粘贴到 PikPakWeb 的「按清单找回」，即可自动匹配文件并重新获取下载链接，再发送回 NAS。') }}</p>

        <div class="unfinished-status" aria-live="off">
          <span class="status-item">{{ $t('下载中') }} <b>{{ collection.statusCounts.active }}</b></span>
          <span class="status-sep" aria-hidden="true">·</span>
          <span class="status-item">{{ $t('等待中') }} <b>{{ collection.statusCounts.waiting }}</b></span>
          <span class="status-sep" aria-hidden="true">·</span>
          <span class="status-item">{{ $t('已暂停') }} <b>{{ collection.statusCounts.paused }}</b></span>
          <span class="status-sep" aria-hidden="true">·</span>
          <span class="status-item">{{ $t('失败') }} <b>{{ collection.statusCounts.error }}</b></span>
        </div>

        <div v-if="collection.skippedTasks > 0" class="unfinished-skip" role="note">
          <AppIcon :path="mdiTrayArrowDown" :size="15" />
          <span>{{ $t('另有 {n} 个任务尚无可导出的文件名，未包含在清单中。', { n: collection.skippedTasks }) }}</span>
        </div>

        <div v-if="!hasEntries" class="unfinished-empty" role="status">
          <AppIcon :path="mdiTrayArrowDown" :size="22" />
          <span>{{ $t('当前没有未完成的任务。') }}</span>
        </div>

        <textarea
          ref="textareaRef" class="unfinished-text" data-testid="unfinished-export-text"
          :value="exportText" :aria-label="$t('未完成清单文本（只读）')" :aria-readonly="true"
          readonly spellcheck="false" autocomplete="off"
          @focus="selectAll" @click="selectAll"
        />
      </div>

      <footer class="dialog-foot">
        <button type="button" class="btn" @click="close">{{ $t('关闭') }}</button>
        <button type="button" class="btn" data-testid="unfinished-export-copy" :disabled="!hasEntries" @click="copyList">
          <AppIcon :path="mdiContentCopy" :size="15" /> {{ $t('复制清单') }}
        </button>
        <button type="button" class="btn btn--primary" data-testid="unfinished-export-download" :disabled="!hasEntries" @click="downloadTxt">
          <AppIcon :path="mdiDownload" :size="16" /> {{ $t('下载 .txt') }}
        </button>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.unfinished-card { width: 100%; max-height: min(88dvh, 780px); display: flex; flex-direction: column; overflow: hidden; }
.dialog-head { display: flex; align-items: flex-start; gap: 11px; padding: 18px 16px 12px 20px; flex: none; }
.dialog-symbol { width: 36px; height: 36px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); flex: none; margin-top: 1px; }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; color: var(--text-1); letter-spacing: -0.008em; }
.dialog-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); font-variant-numeric: tabular-nums; }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -3px -2px 0 0; flex: none; }
.dialog-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 10px; overscroll-behavior: contain; }
.unfinished-lead { margin: 0 0 9px; font-size: 12.5px; line-height: 1.65; color: var(--text-2); }
.unfinished-status { display: flex; flex-wrap: wrap; align-items: center; gap: 3px 6px; margin: 0 0 10px; font-size: 12px; color: var(--text-3); font-variant-numeric: tabular-nums; }
.unfinished-status b { color: var(--text-2); font-weight: 600; }
.status-sep { color: var(--border-strong); }
.unfinished-skip { display: flex; align-items: flex-start; gap: 7px; margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--border-subtle); border-radius: 7px; background: var(--surface-subtle); color: var(--text-2); font-size: 12px; line-height: 1.55; }
.unfinished-skip > .app-icon { flex: none; margin-top: 2px; color: var(--text-3); }
.unfinished-empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; margin: 0 0 10px; padding: 26px 12px; border: 1px dashed var(--border); border-radius: 8px; background: var(--surface-subtle); color: var(--text-3); font-size: 12.5px; line-height: 1.5; text-align: center; }
.unfinished-text { display: block; width: 100%; height: 240px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); color: var(--text-1); font-family: var(--font-mono); font-size: 11.5px; line-height: 1.65; overflow: auto; resize: none; outline: none; cursor: text; transition: border-color 120ms ease, box-shadow 120ms ease; }
.unfinished-text:hover { border-color: var(--border-strong); }
.unfinished-text:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); background: var(--surface); }
.dialog-foot { display: flex; justify-content: flex-end; gap: 8px; padding: 14px 20px 16px; flex: none; border-top: 1px solid var(--border-subtle); }
@media (max-width: 560px) {
  .dialog-head { padding: 16px 10px 10px 16px; }
  .dialog-body { padding: 0 16px 4px; }
  .unfinished-text { height: 220px; }
  .dialog-foot { padding: 12px 16px 14px; flex-wrap: wrap; }
  .dialog-foot .btn { flex: 1 1 auto; justify-content: center; }
}
</style>
