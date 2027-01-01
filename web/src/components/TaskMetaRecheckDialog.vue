<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { mdiClose, mdiContentCopy, mdiDatabaseSearchOutline, mdiDownload } from '@mdi/js';
import { t as tr } from '@/i18n';
import AppIcon from '@/components/AppIcon.vue';
import { getApi, isApiError } from '@/services';
import { useUiStore } from '@/stores/ui';
import { copyText } from '@/utils/clipboard';
import { formatUnfinishedExport } from '@/utils/unfinished';
import {
  RECHECK_PRESETS, collectRecheckEntries, recheckExportName, recheckPresetRange, recheckReasonLabel,
  toIsoFromDateTimeLocal, type RecheckPreset,
} from '@/utils/recheck';
import type { TaskMetaRecheckResult } from '@/types/api';

const props = defineProps<{ show: boolean }>();
const emit = defineEmits<{ (e: 'update:show', value: boolean): void }>();

const ui = useUiStore();
const textareaRef = ref<HTMLTextAreaElement | null>(null);
const fromInput = ref('');
const toInput = ref('');
const activePreset = ref<RecheckPreset | ''>('7d');
const checking = ref(false);
const result = ref<TaskMetaRecheckResult | null>(null);
const error = ref('');
const exportedAt = ref(new Date());
let requestSeq = 0;

const PRESET_LABELS: Record<RecheckPreset, string> = {
  today: '今天', '24h': '最近 24 小时', '7d': '最近 7 天', all: '全部时间',
};
const presetOptions = RECHECK_PRESETS.map((value) => ({ value, label: PRESET_LABELS[value] }));

function initRange(): void {
  const range = recheckPresetRange('7d');
  fromInput.value = range.from;
  toInput.value = range.to;
  activePreset.value = '7d';
}

watch(() => props.show, (shown) => {
  if (!shown) return;
  initRange();
  result.value = null;
  error.value = '';
  checking.value = false;
  requestSeq += 1;
});

function applyPreset(preset: RecheckPreset): void {
  const range = recheckPresetRange(preset);
  fromInput.value = range.from;
  toInput.value = range.to;
  activePreset.value = preset;
  error.value = '';
}

function onManualRange(): void {
  activePreset.value = '';
}

function close(): void {
  if (checking.value) return;
  emit('update:show', false);
}

function onModel(value: boolean): void {
  if (!value) close();
}

async function runCheck(): Promise<void> {
  if (checking.value) return;
  error.value = '';
  const fromRaw = fromInput.value.trim();
  const toRaw = toInput.value.trim();
  const from = fromRaw ? toIsoFromDateTimeLocal(fromRaw) : undefined;
  const to = toRaw ? toIsoFromDateTimeLocal(toRaw) : undefined;
  if ((fromRaw && !from) || (toRaw && !to)) {
    error.value = tr('时间范围格式无效，请重新选择开始和结束时间。');
    return;
  }
  if (from && to && Date.parse(from) > Date.parse(to)) {
    error.value = tr('开始时间不能晚于结束时间。');
    return;
  }
  const seq = ++requestSeq;
  checking.value = true;
  try {
    const res = await getApi().recheckTaskMeta({ from, to });
    if (seq !== requestSeq || !props.show) return;
    result.value = res;
    exportedAt.value = new Date();
    if (res.missing > 0) {
      ui.pushToast(tr('复查完成：{missing} 条任务记录的文件不在磁盘上，可复制清单到 PikPakWeb 找回', { missing: res.missing }), { tone: 'success', duration: 4000 });
    }
  } catch (e) {
    if (seq !== requestSeq || !props.show) return;
    error.value = isApiError(e) ? e.message : tr('复查任务记录失败，请稍后重试。');
  } finally {
    if (seq === requestSeq) checking.value = false;
  }
}

const collection = computed(() => (result.value
  ? collectRecheckEntries(result.value)
  : { entries: [], taskCount: 0, files: 0 }));
const hasMissing = computed(() => collection.value.entries.length > 0);
const exportText = computed(() => formatUnfinishedExport(
  { entries: collection.value.entries, taskCount: collection.value.taskCount },
  exportedAt.value,
));
const uncheckedDetail = computed(() => (result.value?.uncheckedReasons ?? [])
  .filter((item) => item.count > 0)
  .map((item) => `${tr(recheckReasonLabel(item.code))} ${item.count}`)
  .join('、'));
const emptyMessage = computed(() => {
  const res = result.value;
  if (!res) return tr('选择时间范围后点「开始复查」。');
  if (res.total === 0) return tr('所选时间范围内没有任务记录。');
  if (res.unchecked === res.total) return tr('所选时间范围内的任务记录都无法判断，请查看上方的无法判断原因。');
  return tr('在所选时间范围内没有发现文件缺失的任务（任务记录里的文件都还在磁盘上）。');
});

function selectAll(): void {
  const el = textareaRef.value;
  if (!el) return;
  el.select();
  window.setTimeout(() => {
    if (document.activeElement === el && el.selectionStart === el.selectionEnd) el.select();
  }, 0);
}

async function copyList(): Promise<void> {
  if (!hasMissing.value || !result.value) return;
  const ok = await copyText(exportText.value);
  if (ok) {
    ui.pushToast(tr('已复制复查清单（{files} 个文件，{tasks} 条任务记录），可粘贴到 PikPakWeb 点「从剪贴板粘贴并查找」', {
      files: collection.value.files,
      tasks: collection.value.taskCount,
    }), { tone: 'success', duration: 4000 });
  } else {
    ui.pushToast(tr('复制失败，请手动选择文本复制。'), { tone: 'error' });
  }
}

function downloadTxt(): void {
  if (!hasMissing.value) return;
  const blob = new Blob([exportText.value], { type: 'text/plain;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = recheckExportName(new Date());
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
  ui.pushToast(tr('复查清单已导出为 .txt 文件'), { tone: 'success' });
}
</script>

<template>
  <VDialog :model-value="show" width="640" max-width="calc(100vw - 24px)" @update:model-value="onModel">
    <div v-if="show" class="dialog-card recheck-card" data-testid="meta-recheck-dialog" role="document">
      <header class="dialog-head">
        <span class="dialog-symbol">
          <AppIcon :path="mdiDatabaseSearchOutline" :size="21" />
        </span>
        <div class="dialog-head-text">
          <h2 class="dialog-title">{{ $t('复查任务记录') }}</h2>
          <p class="dialog-sub">{{ $t('按任务创建时间核对数据库任务记录中的文件是否仍在磁盘') }}</p>
        </div>
        <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="checking" @click="close">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="dialog-body">
        <p class="recheck-lead">{{ $t('从数据库的任务记录里找出文件已不在磁盘上的任务（视为失败），生成可复制到 PikPakWeb「按清单找回」的清单。只读检查，不会删除任何文件。') }}</p>

        <section class="recheck-range" aria-labelledby="recheck-range-title">
          <div class="recheck-range-head">
            <span id="recheck-range-title" class="recheck-range-title">{{ $t('任务创建时间范围') }}</span>
            <div class="recheck-presets" role="group" :aria-label="$t('快捷时间范围')">
              <button
                v-for="option in presetOptions" :key="option.value" type="button"
                class="recheck-preset" :class="{ 'is-active': activePreset === option.value }"
                :disabled="checking" @click="applyPreset(option.value)"
              >
                {{ $t(option.label) }}
              </button>
            </div>
          </div>
          <div class="recheck-inputs">
            <label class="recheck-field">
              <span>{{ $t('开始') }}</span>
              <input
                v-model="fromInput" class="recheck-input" type="datetime-local" step="1"
                data-testid="meta-recheck-from" :disabled="checking" @input="onManualRange"
              />
            </label>
            <span class="recheck-sep">{{ $t('至') }}</span>
            <label class="recheck-field">
              <span>{{ $t('结束') }}</span>
              <input
                v-model="toInput" class="recheck-input" type="datetime-local" step="1"
                data-testid="meta-recheck-to" :disabled="checking" @input="onManualRange"
              />
            </label>
          </div>
          <p class="recheck-tip">{{ $t('留空表示不限；按任务记录的添加时间（added_at）筛选，避免早期已下载的文件干扰。') }}</p>
        </section>

        <div class="recheck-run-row">
          <button type="button" class="btn btn--primary" data-testid="meta-recheck-start" :disabled="checking" @click="runCheck">
            <AppIcon :path="mdiDatabaseSearchOutline" :size="16" />
            {{ checking ? $t('正在复查…') : $t('开始复查') }}
          </button>
          <span class="recheck-run-hint">{{ $t('只读检查 task_meta 记录对应的文件是否存在；文件名尾部带 LTX 时也会匹配去掉 LTX 的同名文件；未授权或无法判断的记录不会计为缺失。') }}</span>
        </div>

        <div v-if="error" class="recheck-error" role="alert" data-testid="meta-recheck-error">{{ error }}</div>

        <template v-if="result">
          <div class="recheck-summary" role="status" data-testid="meta-recheck-summary">
            <span>{{ $t('任务记录 {total} 条', { total: result.total }) }}</span>
            <span class="recheck-dot">·</span>
            <span>{{ $t('仍在磁盘 {present}', { present: result.present }) }}</span>
            <span class="recheck-dot">·</span>
            <span class="recheck-missing">{{ $t('缺失 {missing}', { missing: result.missing }) }}</span>
            <span class="recheck-dot">·</span>
            <span>{{ $t('无法判断 {unchecked}', { unchecked: result.unchecked }) }}</span>
          </div>

          <div v-if="uncheckedDetail" class="recheck-skip" role="note">
            <span>{{ $t('无法判断原因：{reasons}', { reasons: uncheckedDetail }) }}</span>
          </div>

          <template v-if="hasMissing">
            <p class="recheck-result-lead">
              {{ $t('以下 {files} 个文件不在磁盘上（来自 {tasks} 条任务记录）。整段粘贴到 PikPakWeb「按清单找回」即可重新获取下载链接并发送回 NAS。', { files: collection.files, tasks: collection.taskCount }) }}
            </p>
            <textarea
              ref="textareaRef" class="recheck-text" data-testid="meta-recheck-text"
              :value="exportText" :aria-label="$t('复查找回清单文本（只读）')" :aria-readonly="true"
              readonly spellcheck="false" autocomplete="off"
              @focus="selectAll" @click="selectAll"
            />
          </template>
          <div v-else class="recheck-empty" role="status" data-testid="meta-recheck-empty">
            <AppIcon :path="mdiDatabaseSearchOutline" :size="22" />
            <span>{{ emptyMessage }}</span>
          </div>
        </template>

        <div v-else-if="!checking" class="recheck-empty" role="status">
          <AppIcon :path="mdiDatabaseSearchOutline" :size="22" />
          <span>{{ emptyMessage }}</span>
        </div>
      </div>

      <footer class="dialog-foot">
        <button type="button" class="btn" :disabled="checking" @click="close">{{ $t('关闭') }}</button>
        <button type="button" class="btn" data-testid="meta-recheck-copy" :disabled="!hasMissing || checking" @click="copyList">
          <AppIcon :path="mdiContentCopy" :size="15" /> {{ $t('复制清单') }}
        </button>
        <button type="button" class="btn btn--primary" data-testid="meta-recheck-download" :disabled="!hasMissing || checking" @click="downloadTxt">
          <AppIcon :path="mdiDownload" :size="16" /> {{ $t('下载 .txt') }}
        </button>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.recheck-card { width: 100%; max-height: min(88dvh, 820px); display: flex; flex-direction: column; overflow: hidden; }
.dialog-head { display: flex; align-items: flex-start; gap: 11px; padding: 18px 16px 12px 20px; flex: none; }
.dialog-symbol { width: 36px; height: 36px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); flex: none; margin-top: 1px; }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; color: var(--text-1); letter-spacing: -0.008em; }
.dialog-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -3px -2px 0 0; flex: none; }
.dialog-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 10px; overscroll-behavior: contain; }
.recheck-lead { margin: 0 0 10px; font-size: 12.5px; line-height: 1.65; color: var(--text-2); }
.recheck-range { margin: 0 0 10px; padding: 10px 12px; border: 1px solid var(--border-subtle); border-radius: 8px; background: var(--surface-subtle); }
.recheck-range-head { display: flex; flex-wrap: wrap; align-items: center; justify-content: space-between; gap: 6px 10px; }
.recheck-range-title { font-size: 12.5px; font-weight: 600; color: var(--text-1); }
.recheck-presets { display: flex; flex-wrap: wrap; gap: 4px; }
.recheck-preset { height: 26px; padding: 0 9px; border: 1px solid var(--border); border-radius: 13px; background: var(--surface); color: var(--text-2); font-size: 11.5px; line-height: 24px; cursor: pointer; }
.recheck-preset:hover:not(:disabled) { border-color: var(--border-strong); color: var(--text-1); }
.recheck-preset.is-active { border-color: var(--primary); color: var(--primary-strong); background: var(--primary-soft, var(--surface)); font-weight: 600; }
.recheck-preset:disabled { opacity: 0.55; cursor: default; }
.recheck-inputs { display: flex; flex-wrap: wrap; align-items: flex-end; gap: 6px 8px; margin-top: 9px; }
.recheck-field { display: flex; flex-direction: column; gap: 3px; flex: 1 1 190px; min-width: 0; font-size: 11.5px; color: var(--text-3); }
.recheck-input { width: 100%; height: 34px; padding: 0 8px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--text-1); font-size: 12px; font-family: var(--font-mono); outline: none; }
.recheck-input:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.recheck-input:disabled { opacity: 0.6; }
.recheck-sep { font-size: 11.5px; color: var(--text-3); padding-bottom: 9px; }
.recheck-tip { margin: 7px 0 0; font-size: 11px; line-height: 1.5; color: var(--text-3); }
.recheck-run-row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; margin: 0 0 10px; }
.recheck-run-hint { flex: 1 1 200px; font-size: 11px; line-height: 1.5; color: var(--text-3); }
.recheck-error { margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--danger); border-radius: 7px; background: var(--danger-soft, var(--surface-subtle)); color: var(--danger); font-size: 12px; line-height: 1.55; }
.recheck-summary { display: flex; flex-wrap: wrap; align-items: center; gap: 3px 6px; margin: 0 0 9px; font-size: 12px; color: var(--text-2); font-variant-numeric: tabular-nums; }
.recheck-dot { color: var(--border-strong); }
.recheck-missing { color: var(--danger); font-weight: 600; }
.recheck-skip { margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--border-subtle); border-radius: 7px; background: var(--surface-subtle); color: var(--text-2); font-size: 12px; line-height: 1.55; overflow-wrap: anywhere; }
.recheck-result-lead { margin: 0 0 8px; font-size: 12px; line-height: 1.6; color: var(--text-2); }
.recheck-empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; margin: 0 0 10px; padding: 24px 12px; border: 1px dashed var(--border); border-radius: 8px; background: var(--surface-subtle); color: var(--text-3); font-size: 12.5px; line-height: 1.5; text-align: center; }
.recheck-text { display: block; width: 100%; height: 220px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); color: var(--text-1); font-family: var(--font-mono); font-size: 11.5px; line-height: 1.65; overflow: auto; resize: none; outline: none; cursor: text; transition: border-color 120ms ease, box-shadow 120ms ease; }
.recheck-text:hover { border-color: var(--border-strong); }
.recheck-text:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); background: var(--surface); }
.dialog-foot { display: flex; justify-content: flex-end; gap: 8px; padding: 14px 20px 16px; flex: none; border-top: 1px solid var(--border-subtle); }
@media (max-width: 560px) {
  .dialog-head { padding: 16px 10px 10px 16px; }
  .dialog-body { padding: 0 16px 4px; }
  .recheck-text { height: 200px; }
  .dialog-foot { padding: 12px 16px 14px; flex-wrap: wrap; }
  .dialog-foot .btn { flex: 1 1 auto; justify-content: center; }
}
</style>
