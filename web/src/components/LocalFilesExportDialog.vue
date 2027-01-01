<script setup lang="ts">
import { computed, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { mdiClose, mdiContentCopy, mdiDownload, mdiFileSearchOutline } from '@mdi/js';
import { t as tr } from '@/i18n';
import AppIcon from '@/components/AppIcon.vue';
import { getApi, isApiError } from '@/services';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { copyText } from '@/utils/clipboard';
import { formatLocalFilesExport, localFilesExportName } from '@/utils/localFiles';
import type { LocalFilesResult } from '@/types/api';

const props = defineProps<{ show: boolean }>();
const emit = defineEmits<{ (e: 'update:show', value: boolean): void }>();

const settings = useSettingsStore();
const ui = useUiStore();
const textareaRef = ref<HTMLTextAreaElement | null>(null);
const dirInput = ref('');
const scanning = ref(false);
const result = ref<LocalFilesResult | null>(null);
const error = ref('');
const exportedAt = ref(new Date());
let requestSeq = 0;

const dirListId = 'local-files-dir-options';

function initDir(): void {
  dirInput.value = settings.defaultDir || settings.authorizedDirs[0] || '';
}

watch(() => props.show, (shown) => {
  if (!shown) return;
  requestSeq += 1;
  result.value = null;
  error.value = '';
  scanning.value = false;
  if (settings.loaded) {
    initDir();
  } else {
    dirInput.value = '';
    void settings.load().then(() => {
      if (props.show && !dirInput.value.trim()) initDir();
    });
  }
});

function close(): void {
  if (scanning.value) return;
  emit('update:show', false);
}

function onModel(value: boolean): void {
  if (!value) close();
}

function onDirInput(): void {
  if (scanning.value) return;
  result.value = null;
  error.value = '';
}

function useDir(dir: string): void {
  if (scanning.value) return;
  dirInput.value = dir;
  result.value = null;
  error.value = '';
}

async function runScan(): Promise<void> {
  if (scanning.value) return;
  error.value = '';
  const dir = dirInput.value.trim();
  if (!dir) {
    error.value = tr('请填写要扫描的本机目录。');
    return;
  }
  const seq = ++requestSeq;
  scanning.value = true;
  try {
    const res = await getApi().scanLocalFiles(dir);
    if (seq !== requestSeq || !props.show) return;
    result.value = res;
    exportedAt.value = new Date();
    if (res.total > 0) {
      ui.pushToast(tr('已扫描到 {count} 个本机文件，可复制清单到 PikPakWeb「对比本机文件」', { count: res.total }), { tone: 'success', duration: 4000 });
    }
  } catch (e) {
    if (seq !== requestSeq || !props.show) return;
    error.value = isApiError(e) ? e.message : tr('扫描本机目录失败，请稍后重试。');
  } finally {
    if (seq === requestSeq) scanning.value = false;
  }
}

const exportText = computed(() => (result.value ? formatLocalFilesExport(result.value, exportedAt.value) : ''));
const hasFiles = computed(() => (result.value?.files.length ?? 0) > 0);
const skippedDetail = computed(() => {
  const s = result.value?.skipped;
  if (!s) return '';
  const parts: string[] = [];
  if (s.hidden) parts.push(tr('隐藏 {count} 项', { count: s.hidden }));
  if (s.system) parts.push(tr('系统文件 {count} 项', { count: s.system }));
  if (s.symlink) parts.push(tr('符号链接 {count} 项', { count: s.symlink }));
  if (s.unreadable) parts.push(tr('无法读取 {count} 项', { count: s.unreadable }));
  if (s.depth) parts.push(tr('过深层级 {count} 项', { count: s.depth }));
  return parts.join('、');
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
  if (!hasFiles.value || !result.value) return;
  const ok = await copyText(exportText.value);
  if (ok) {
    ui.pushToast(tr('已复制本机文件清单（{files} 个文件），可粘贴到 PikPakWeb「对比本机文件」', { files: result.value.files.length }), { tone: 'success', duration: 4000 });
  } else {
    ui.pushToast(tr('复制失败，请手动选择文本复制。'), { tone: 'error' });
  }
}

function downloadTxt(): void {
  if (!hasFiles.value) return;
  const blob = new Blob([exportText.value], { type: 'text/plain;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = localFilesExportName(new Date());
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
  ui.pushToast(tr('本机文件清单已导出为 .txt 文件'), { tone: 'success' });
}
</script>

<template>
  <VDialog :model-value="show" width="640" max-width="calc(100vw - 24px)" @update:model-value="onModel">
    <div v-if="show" class="dialog-card local-card" data-testid="local-files-dialog" role="document">
      <header class="dialog-head">
        <span class="dialog-symbol">
          <AppIcon :path="mdiFileSearchOutline" :size="21" />
        </span>
        <div class="dialog-head-text">
          <h2 class="dialog-title">{{ $t('导出本机文件') }}</h2>
          <p class="dialog-sub">{{ $t('扫描磁盘上实际存在的文件名，导出给 PikPakWeb 与网盘对比差距') }}</p>
        </div>
        <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="scanning" @click="close">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="dialog-body">
        <p class="local-lead">{{ $t('选择一个本机目录，递归扫描这里磁盘上实际存在的文件名并生成清单；复制到 PikPakWeb「对比本机文件」后会扫描网盘，自动映射尾部 LTX 等命名差异，列出网盘有但本机没有的文件。只读扫描，不会修改或删除任何文件。') }}</p>

        <section class="local-dir-box" aria-labelledby="local-dir-title">
          <label id="local-dir-title" class="local-dir-label" for="local-files-dir-input">{{ $t('扫描目录') }}</label>
          <input
            id="local-files-dir-input" v-model="dirInput" class="local-input" type="text"
            :list="dirListId" data-testid="local-files-dir" :disabled="scanning"
            :placeholder="$t('例如 /vol1/1000/Common/美味')" autocomplete="off" spellcheck="false"
            @input="onDirInput" @keydown.enter.prevent="runScan"
          />
          <datalist :id="dirListId">
            <option v-for="dir in settings.authorizedDirs" :key="dir" :value="dir" />
          </datalist>
          <div v-if="settings.authorizedDirs.length" class="local-dir-chips">
            <span class="local-dir-chips-label">{{ $t('已授权目录：') }}</span>
            <button
              v-for="dir in settings.authorizedDirs" :key="dir" type="button" class="local-dir-chip"
              :class="{ 'is-active': dirInput.trim() === dir }" :disabled="scanning" :title="dir"
              @click="useDir(dir)"
            >{{ dir }}</button>
          </div>
          <p class="local-tip">{{ $t('只能扫描 fnOS 已授权的目录，也可以填写其下的子目录。扫描会跳过隐藏文件、Thumbs.db、desktop.ini、.aria2 控制文件和符号链接。') }}</p>
        </section>

        <div class="local-run-row">
          <button type="button" class="btn btn--primary" data-testid="local-files-start" :disabled="scanning" @click="runScan">
            <AppIcon :path="mdiFileSearchOutline" :size="16" />
            {{ scanning ? $t('正在扫描…') : $t('开始扫描') }}
          </button>
          <span class="local-run-hint">{{ $t('导出的清单以 # MODL-LOCAL-FILES-V1 开头，交给 PikPakWeb「对比本机文件」使用。') }}</span>
        </div>

        <div v-if="error" class="local-error" role="alert" data-testid="local-files-error">{{ error }}</div>

        <template v-if="result">
          <div class="local-summary" role="status" data-testid="local-files-summary">
            <span>{{ $t('扫描到 {total} 个文件', { total: result.total }) }}</span>
            <span class="local-dot">·</span>
            <span class="local-root" :title="result.root">{{ result.root }}</span>
          </div>
          <div v-if="result.truncated" class="local-warn" role="note">
            <span>{{ $t('文件数量超过上限，本次只导出了前 {limit} 个文件，请缩小扫描目录后重试。', { limit: result.total }) }}</span>
          </div>
          <div v-if="skippedDetail" class="local-skip" role="note">
            <span>{{ $t('已跳过：{detail}', { detail: skippedDetail }) }}</span>
          </div>

          <template v-if="hasFiles">
            <p class="local-result-lead">
              {{ $t('以下 {files} 个文件在当前目录及其子目录中实际存在。复制整段清单到 PikPakWeb「对比本机文件」，扫描网盘后自动对比缺失；尾部 LTX 等命名差异会自动映射。', { files: result.files.length }) }}
            </p>
            <textarea
              ref="textareaRef" class="local-text" data-testid="local-files-text"
              :value="exportText" :aria-label="$t('本机文件清单文本（只读）')" :aria-readonly="true"
              readonly spellcheck="false" autocomplete="off"
              @focus="selectAll" @click="selectAll"
            />
          </template>
          <div v-else class="local-empty" role="status" data-testid="local-files-empty">
            <AppIcon :path="mdiFileSearchOutline" :size="22" />
            <span>{{ $t('该目录下没有可导出的文件。') }}</span>
          </div>
        </template>

        <div v-else-if="!scanning" class="local-empty" role="status">
          <AppIcon :path="mdiFileSearchOutline" :size="22" />
          <span>{{ $t('选好目录后点「开始扫描」。') }}</span>
        </div>
      </div>

      <footer class="dialog-foot">
        <button type="button" class="btn" :disabled="scanning" @click="close">{{ $t('关闭') }}</button>
        <button type="button" class="btn" data-testid="local-files-copy" :disabled="!hasFiles || scanning" @click="copyList">
          <AppIcon :path="mdiContentCopy" :size="15" /> {{ $t('复制清单') }}
        </button>
        <button type="button" class="btn btn--primary" data-testid="local-files-download" :disabled="!hasFiles || scanning" @click="downloadTxt">
          <AppIcon :path="mdiDownload" :size="16" /> {{ $t('下载 .txt') }}
        </button>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.local-card { width: 100%; max-height: min(88dvh, 820px); display: flex; flex-direction: column; overflow: hidden; }
.dialog-head { display: flex; align-items: flex-start; gap: 11px; padding: 18px 16px 12px 20px; flex: none; }
.dialog-symbol { width: 36px; height: 36px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); flex: none; margin-top: 1px; }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; color: var(--text-1); letter-spacing: -0.008em; }
.dialog-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -3px -2px 0 0; flex: none; }
.dialog-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 0 20px 10px; overscroll-behavior: contain; }
.local-lead { margin: 0 0 10px; font-size: 12.5px; line-height: 1.65; color: var(--text-2); }
.local-dir-box { margin: 0 0 10px; padding: 10px 12px; border: 1px solid var(--border-subtle); border-radius: 8px; background: var(--surface-subtle); }
.local-dir-label { display: block; font-size: 12.5px; font-weight: 600; color: var(--text-1); margin-bottom: 6px; }
.local-input { width: 100%; height: 36px; padding: 0 10px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--text-1); font-size: 12.5px; font-family: var(--font-mono); outline: none; }
.local-input:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.local-input:disabled { opacity: 0.6; }
.local-dir-chips { display: flex; flex-wrap: wrap; align-items: center; gap: 4px 6px; margin-top: 8px; }
.local-dir-chips-label { font-size: 11px; color: var(--text-3); }
.local-dir-chip { max-width: 100%; height: 24px; padding: 0 8px; border: 1px solid var(--border); border-radius: 12px; background: var(--surface); color: var(--text-2); font-size: 11px; font-family: var(--font-mono); cursor: pointer; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.local-dir-chip:hover:not(:disabled) { border-color: var(--border-strong); color: var(--text-1); }
.local-dir-chip.is-active { border-color: var(--primary); color: var(--primary-strong); background: var(--primary-soft, var(--surface)); font-weight: 600; }
.local-dir-chip:disabled { opacity: 0.55; cursor: default; }
.local-tip { margin: 7px 0 0; font-size: 11px; line-height: 1.5; color: var(--text-3); }
.local-run-row { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; margin: 0 0 10px; }
.local-run-hint { flex: 1 1 200px; font-size: 11px; line-height: 1.5; color: var(--text-3); }
.local-error { margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--danger); border-radius: 7px; background: var(--danger-soft, var(--surface-subtle)); color: var(--danger); font-size: 12px; line-height: 1.55; }
.local-summary { display: flex; flex-wrap: wrap; align-items: center; gap: 3px 6px; margin: 0 0 9px; font-size: 12px; color: var(--text-2); font-variant-numeric: tabular-nums; }
.local-dot { color: var(--border-strong); }
.local-root { font-family: var(--font-mono); font-size: 11.5px; color: var(--text-3); overflow-wrap: anywhere; }
.local-warn { margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--warning, var(--border)); border-radius: 7px; background: var(--surface-subtle); color: var(--text-2); font-size: 12px; line-height: 1.55; }
.local-skip { margin: 0 0 10px; padding: 8px 10px; border: 1px solid var(--border-subtle); border-radius: 7px; background: var(--surface-subtle); color: var(--text-2); font-size: 12px; line-height: 1.55; overflow-wrap: anywhere; }
.local-result-lead { margin: 0 0 8px; font-size: 12px; line-height: 1.6; color: var(--text-2); }
.local-empty { display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 6px; margin: 0 0 10px; padding: 24px 12px; border: 1px dashed var(--border); border-radius: 8px; background: var(--surface-subtle); color: var(--text-3); font-size: 12.5px; line-height: 1.5; text-align: center; }
.local-text { display: block; width: 100%; height: 220px; padding: 10px 12px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); color: var(--text-1); font-family: var(--font-mono); font-size: 11.5px; line-height: 1.65; overflow: auto; resize: none; outline: none; cursor: text; transition: border-color 120ms ease, box-shadow 120ms ease; }
.local-text:hover { border-color: var(--border-strong); }
.local-text:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); background: var(--surface); }
.dialog-foot { display: flex; justify-content: flex-end; gap: 8px; padding: 14px 20px 16px; flex: none; border-top: 1px solid var(--border-subtle); }
@media (max-width: 560px) {
  .dialog-head { padding: 16px 10px 10px 16px; }
  .dialog-body { padding: 0 16px 4px; }
  .local-text { height: 200px; }
  .dialog-foot { padding: 12px 16px 14px; flex-wrap: wrap; }
  .dialog-foot .btn { flex: 1 1 auto; justify-content: center; }
}
</style>
