<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, nextTick, reactive, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { useDisplay } from 'vuetify';
import {
  mdiAlertCircleOutline, mdiAlertOutline, mdiCheckCircleOutline, mdiChevronDown, mdiChevronUp, mdiClose,
  mdiFileUploadOutline, mdiFolderPlusOutline, mdiLoading, mdiPlus, mdiRefresh, mdiTrayArrowDown,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { useTaskActions } from '@/composables/useTaskActions';
import { useFnosDirectoryPicker } from '@/composables/useFnosDirectoryPicker';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import { formatBytes } from '@/utils/format';
import { truncateMiddle } from '@/utils/task';
import { planUriBatches, URI_BATCH_MAX_BYTES } from '@/utils/uriChunks';
import type { AddTaskOptions, AddUriOutcome } from '@/types/api';

const { smAndDown } = useDisplay();
const ui = useUiStore();
const tasks = useTasksStore();
const settings = useSettingsStore();
const { picking: dirPicking, pickDirectory } = useFnosDirectoryPicker();
const actions = useTaskActions();

interface QueuedTorrent { id: number; file: File; name: string; size: number; error: string | null; }
interface ResultRow { key: string; label: string; ok: boolean; message: string; }
interface RejectedFile { name: string; reason: string; }

const MAX_TORRENT_BYTES = 2 * 1024 * 1024;
const ACCEPTED_TORRENT = /\.torrent$/i;

const rawText = ref('');
const torrents = ref<QueuedTorrent[]>([]);
const rejected = ref<RejectedFile[]>([]);
const addedCount = ref(0);
const formError = ref<string | null>(null);
const dir = ref('');
const showAdvanced = ref(false);
const limitKbps = ref('');
const split = ref('');
const connPerServer = ref('');
const userAgent = ref('');
const advErrors = reactive<Record<string, string>>({ limit: '', split: '', conn: '', ua: '' });
const submitting = ref(false);
const dragActive = ref(false);
const lastResults = ref<ResultRow[]>([]);
const submitNote = ref('');
const failedResults = computed(() => lastResults.value.filter((r) => !r.ok));

const textareaRef = ref<HTMLTextAreaElement | null>(null);
const fileInputRef = ref<HTMLInputElement | null>(null);
let torrentSeq = 0;
let dragDepth = 0;

const open = computed(() => ui.newTaskOpen);

function isSupportedInput(text: string): string | null {
  if (/^magnet:/i.test(text)) return /[?&]xt=urn:/i.test(text) ? null : tr('磁力链接缺少 xt 参数（info hash）');
  if (/^https?:\/\/[^\s/]+/i.test(text)) return null;
  if (/^ftp:\/\/[^\s/]+/i.test(text)) return null;
  return tr('不支持的链接格式（仅支持 http(s)、ftp、magnet）');
}

const lines = computed(() => {
  const seen = new Set<string>();
  const out: string[] = [];
  for (const raw of rawText.value.split(/\r?\n/)) {
    const text = raw.trim();
    if (!text || seen.has(text)) continue;
    seen.add(text);
    out.push(text);
  }
  return out;
});
const lineChecks = computed(() => lines.value.map((text) => ({ text, error: isSupportedInput(text) })));
const validLines = computed(() => lineChecks.value.filter((l) => !l.error).map((l) => l.text));
const invalidLines = computed(() => lineChecks.value.filter((l) => l.error));

const existingUris = computed(() => {
  const set = new Set<string>();
  for (const t of tasks.tasks) for (const u of t.uris ?? []) if (u) set.add(u);
  return set;
});
const duplicateCount = computed(() => validLines.value.filter((l) => existingUris.value.has(l)).length);
const pendingCount = computed(() => validLines.value.length + torrents.value.length);
const hasEntries = computed(() => lines.value.length > 0 || torrents.value.length > 0);
const hasMagnetInput = computed(() => validLines.value.some((line) => /^magnet:/i.test(line)));
const hasPartialFailures = computed(() => lastResults.value.some((r) => !r.ok));

const dirsAvailable = computed(() => settings.authorizedDirs.length > 0);
const dirValid = computed(() => dirsAvailable.value && settings.authorizedDirs.includes(dir.value));
const submitDisabled = computed(() => submitting.value || !hasEntries.value || !dirValid.value);
const submitLabel = computed(() => {
  if (submitting.value) return tr('正在添加…');
  if (hasPartialFailures.value) return tr('重试未添加的项');
  return tr('开始下载');
});
const duplicateHint = computed(() => {
  if (!duplicateCount.value) return '';
  return tr('其中 {n} 个链接已在任务列表中，仍会添加', { n: duplicateCount.value });
});

function chooseDefaultDir(): string {
  const dirs = settings.authorizedDirs;
  if (!dirs.length) return '';
  if (dirs.includes(settings.defaultDir)) return settings.defaultDir;
  return dirs[0] ?? '';
}

function resetForm(): void {
  rawText.value = '';
  torrents.value = [];
  rejected.value = [];
  addedCount.value = 0;
  formError.value = null;
  showAdvanced.value = false;
  limitKbps.value = '';
  split.value = '';
  connPerServer.value = '';
  userAgent.value = '';
  advErrors.limit = ''; advErrors.split = ''; advErrors.conn = ''; advErrors.ua = '';
  submitting.value = false;
  submitNote.value = '';
  dragActive.value = false;
  dragDepth = 0;
  lastResults.value = [];
  dir.value = chooseDefaultDir();
}

watch(open, async (isOpen) => {
  if (!isOpen) return;
  resetForm();
  if (!settings.loaded) await settings.load();
  if (!dirValid.value) dir.value = chooseDefaultDir();
  await nextTick();
});

function focusTextarea(): void {
  void nextTick(() => {
    const el = textareaRef.value;
    if (!el) return;
    el.focus();
    const len = el.value.length;
    try { el.setSelectionRange(len, len); } catch { /* ignore */ }
  });
}

function requestClose(): void {
  if (submitting.value) return;
  ui.closeNewTask();
}

function onModel(value: boolean): void {
  if (!value) requestClose();
}

function onTextInput(): void {
  formError.value = null;
  if (lastResults.value.length) { lastResults.value = []; addedCount.value = 0; }
}

function clearAdv(key: 'limit' | 'split' | 'conn' | 'ua'): void {
  if (advErrors[key]) advErrors[key] = '';
}

// ── .torrent 文件 ─────────────────────────────────────────────────────────────
function pickFiles(): void {
  if (submitting.value) return;
  fileInputRef.value?.click();
}

function addFiles(input: File[]): void {
  if (submitting.value) return;
  const nextRejected: RejectedFile[] = [];
  for (const file of input) {
    if (!ACCEPTED_TORRENT.test(file.name)) { nextRejected.push({ name: file.name, reason: tr('不是 .torrent 文件') }); continue; }
    if (file.size === 0) { nextRejected.push({ name: file.name, reason: tr('文件为空') }); continue; }
    if (file.size > MAX_TORRENT_BYTES) { nextRejected.push({ name: file.name, reason: tr('超过 2 MB 上限') }); continue; }
    if (torrents.value.some((t) => t.name === file.name && t.size === file.size)) continue;
    torrentSeq += 1;
    torrents.value.push({ id: torrentSeq, file, name: file.name, size: file.size, error: null });
  }
  rejected.value = nextRejected;
  formError.value = null;
}

function onFileChange(event: Event): void {
  const input = event.target as HTMLInputElement;
  if (input.files) addFiles(Array.from(input.files));
  input.value = '';
}

function removeTorrent(id: number): void {
  if (submitting.value) return;
  torrents.value = torrents.value.filter((t) => t.id !== id);
}

function onDragEnter(event: DragEvent): void {
  if (submitting.value) return;
  event.preventDefault();
  dragDepth += 1;
  dragActive.value = true;
}
function onDragOver(event: DragEvent): void {
  if (submitting.value) return;
  event.preventDefault();
  if (event.dataTransfer) event.dataTransfer.dropEffect = 'copy';
}
function onDragLeave(event: DragEvent): void {
  event.preventDefault();
  dragDepth = Math.max(0, dragDepth - 1);
  if (dragDepth === 0) dragActive.value = false;
}
function onDrop(event: DragEvent): void {
  event.preventDefault();
  dragDepth = 0;
  dragActive.value = false;
  if (submitting.value) return;
  const files = Array.from(event.dataTransfer?.files ?? []);
  if (files.length) addFiles(files);
}

async function refreshDirs(): Promise<void> {
  await settings.load(true);
  if (!settings.loaded) await settings.load();
  if (!dirValid.value) dir.value = chooseDefaultDir();
  if (dirsAvailable.value) ui.pushToast(tr('授权目录已刷新'), { tone: 'success' });
  else ui.pushToast(tr('仍未获取到授权目录：请用「从飞牛选择目录」授权，或到 fnOS 应用设置添加'), { tone: 'warning', duration: 5000 });
}

async function pickDir(): Promise<void> {
  const ok = await pickDirectory();
  if (ok) {
    if (!dirValid.value) dir.value = chooseDefaultDir();
    formError.value = null;
  }
}

// ── 提交 ─────────────────────────────────────────────────────────────────────
function collectOptions(): { ok: boolean; options: AddTaskOptions } {
  const options: AddTaskOptions = {};
  advErrors.limit = ''; advErrors.split = ''; advErrors.conn = ''; advErrors.ua = '';
  const limit = limitKbps.value.trim();
  if (limit) {
    const n = Number(limit);
    if (!/^\d+$/.test(limit) || !Number.isFinite(n) || n > 1048576) advErrors.limit = tr('请填写 0–1048576 的整数，或留空表示不限速。');
    else if (n > 0) options.max_download_limit = n;
  }
  const sp = split.value.trim();
  if (sp) {
    const n = Number(sp);
    if (!/^\d+$/.test(sp) || n < 1 || n > 16) advErrors.split = tr('单任务连接数需为 1–16 的整数。');
    else options.split = n;
  }
  const cp = connPerServer.value.trim();
  if (cp) {
    const n = Number(cp);
    if (!/^\d+$/.test(cp) || n < 1 || n > 16) advErrors.conn = tr('每服务器连接数需为 1–16 的整数。');
    else options.max_connection_per_server = n;
  }
  const ua = userAgent.value.trim();
  if (ua.length > 256) advErrors.ua = tr('User-Agent 不能超过 256 个字符。');
  else if (ua) options.user_agent = ua;
  const ok = !advErrors.limit && !advErrors.split && !advErrors.conn && !advErrors.ua;
  return { ok, options };
}

function onDialogKeydown(event: KeyboardEvent): void {
  if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
    event.preventDefault();
    void submit();
  }
}

let submitLock = false;
async function submit(): Promise<void> {
  if (submitLock || submitting.value) return;
  if (!hasEntries.value) return;
  if (!dirValid.value) { formError.value = tr('请选择一个可用的保存目录；如果列表为空，请先点「从飞牛选择目录」授权。'); return; }
  const adv = collectOptions();
  if (!adv.ok) { showAdvanced.value = true; return; }

  submitLock = true;
  submitting.value = true;
  formError.value = null;
  lastResults.value = [];
  addedCount.value = 0;

  const checks = lineChecks.value.map((c) => ({ ...c }));
  const pendingTorrents = torrents.value.map((t) => ({ ...t, error: null as string | null }));
  const results: ResultRow[] = [];
  const addedGids: string[] = [];
  let added = 0;
  const saveDir = dir.value;
  const validTexts = checks.filter((c) => !c.error).map((c) => c.text);
  const uriPlan = planUriBatches(validTexts, saveDir, adv.options);
  const byInput = new Map<string, AddUriOutcome>();
  const uriFailureByInput = new Map<string, string>();
  for (const over of uriPlan.oversized) {
    uriFailureByInput.set(
      over.url,
      tr('单条链接过长：请求体约 ') + Math.ceil(over.bytes / 1024) + tr(' KiB，超过单批 ') + Math.round(URI_BATCH_MAX_BYTES / 1024) + tr(' KiB 的发送上限。请缩短链接后重试。'),
    );
  }

  try {
    // 服务端 ApiJson 全局上限 64 KiB：按「≤100 条且 JSON body ≤48 KiB」分批发送，避免数百条 URL 一次 413。
    const totalBatches = uriPlan.batches.length;
    for (let i = 0; i < totalBatches; i += 1) {
      const batch = uriPlan.batches[i] ?? [];
      submitNote.value = tr('正在添加链接（第 ') + (i + 1) + '/' + totalBatches + tr(' 批）…');
      try {
        const batchOutcomes = await getApi().addUris({ urls: batch, dir: saveDir, options: adv.options });
        for (const o of batchOutcomes) byInput.set(o.input, o);
      } catch (e) {
        // 只把这一批记失败并保留输入；其他批次已经成功的任务不受影响。
        const message = errorMessage(e, tr('添加链接失败，请检查网络后重试。'));
        for (const url of batch) if (!uriFailureByInput.has(url)) uriFailureByInput.set(url, message);
      }
    }
    submitNote.value = '';

    for (const c of checks) {
      if (c.error) {
        results.push({ key: 'invalid:' + c.text, label: c.text, ok: false, message: c.error });
        continue;
      }
      const out = byInput.get(c.text);
      if (out?.ok) {
        added += 1;
        if (out.gid) addedGids.push(out.gid);
        results.push({ key: 'uri:' + c.text, label: c.text, ok: true, message: tr('已添加') });
      } else {
        results.push({
          key: 'uri:' + c.text,
          label: c.text,
          ok: false,
          message: out?.error?.message ?? uriFailureByInput.get(c.text) ?? tr('未收到服务器结果，请重试'),
        });
      }
    }

    // 逐个上传 .torrent（保留每个文件自己的结果）
    const failedTorrents: QueuedTorrent[] = [];
    let torrentIndex = 0;
    for (const t of pendingTorrents) {
      torrentIndex += 1;
      submitNote.value = tr('正在上传种子文件（') + torrentIndex + '/' + pendingTorrents.length + tr('）…');
      let ok = false;
      let message = tr('种子添加失败');
      let gid: string | undefined;
      try {
        const out = await getApi().addTorrent({ file: t.file, dir: saveDir, options: adv.options });
        ok = out.ok;
        gid = out.gid;
        if (!ok) message = out.error?.message ?? tr('种子添加失败');
      } catch (e) {
        message = errorMessage(e, tr('种子添加失败，请检查网络后重试。'));
      }
      if (ok) {
        added += 1;
        if (gid) addedGids.push(gid);
        results.push({ key: `torrent:${t.id}`, label: t.name, ok: true, message: tr('已加入队列') });
      } else {
        failedTorrents.push({ ...t, error: message });
        results.push({ key: `torrent:${t.id}`, label: t.name, ok: false, message });
      }
    }
    torrents.value = failedTorrents;
    submitNote.value = '';

    const failedTexts: string[] = [];
    for (const c of checks) {
      const result = results.find((r) => r.key === `invalid:${c.text}` || r.key === `uri:${c.text}`);
      if (result && !result.ok) failedTexts.push(c.text);
    }
    rawText.value = failedTexts.join('\n');

    addedCount.value = added;
    lastResults.value = results;
    const failures = results.filter((r) => !r.ok).length;

    if (failures === 0 && added > 0) {
      // 全部成功：关闭对话框 + toast + 切到下载并滚动到新任务
      submitLock = false;
      submitting.value = false;
      const magnetPending = checks.some((c) => !c.error && /^magnet:/i.test(c.text));
      await actions.notifyTasksAdded(addedGids, { magnetPending });
      return;
    }
    if (failures === 0 && added === 0) {
      // 没有可提交项（理论上按钮已禁用）
      formError.value = tr('没有可添加的链接或种子文件。');
    }
  } finally {
    submitting.value = false;
    submitLock = false;
    submitNote.value = '';
  }
}

void mdiAlertCircleOutline;
void mdiAlertOutline;
void mdiCheckCircleOutline;
void mdiPlus;
void mdiTrayArrowDown;
void truncateMiddle;
</script>

<template>
  <VDialog
    :model-value="open" :fullscreen="smAndDown" width="660" max-width="calc(100vw - 24px)"
    :persistent="submitting" content-class="newtask-overlay" @update:model-value="onModel" @after-enter="focusTextarea"
  >
    <div class="dialog-card newtask-card" data-testid="new-task-dialog" role="document" @keydown="onDialogKeydown">
      <header class="dialog-head">
        <div class="dialog-head-text">
          <h2 id="newtask-title" class="dialog-title">{{ $t('新建任务') }}</h2>
          <p class="dialog-sub">{{ $t('粘贴链接或拖入 .torrent 文件；每个链接一行。') }}</p>
        </div>
        <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭新建任务')" :disabled="submitting" @click="requestClose">
          <AppIcon :path="mdiClose" :size="20" />
        </button>
      </header>

      <div class="newtask-body">
        <p v-if="formError" class="form-alert" role="alert">
          <AppIcon :path="mdiAlertCircleOutline" :size="17" />
          <span>{{ formError }}</span>
        </p>

        <!-- 链接输入 -->
        <div class="field">
          <div class="field-label-row">
            <label for="newtask-urls" class="field-label">{{ $t('链接') }}</label>
            <span class="field-hint">{{ $t('支持 http(s):// · ftp:// · magnet: · 自动去空行、去重') }}</span>
          </div>
          <textarea
            id="newtask-urls" ref="textareaRef" v-model="rawText" class="textarea url-input"
            :class="{ 'has-error': failedResults.length > 0 || invalidLines.length > 0 }"
            rows="5" :disabled="submitting" spellcheck="false" autocomplete="off" autocapitalize="off"
            :aria-describedby="failedResults.length ? 'newtask-result-hint' : undefined"
            :placeholder="$t('粘贴 URL 或 magnet，一行一个\nhttps://example.com/file.mkv\nmagnet:?xt=urn:btih:…')"
            @input="onTextInput"
          />
          <div class="input-meta">
            <span class="add-count" :class="{ 'is-zero': pendingCount === 0 }">{{ $t('将添加') }} <b>{{ pendingCount }}</b> {{ $t('个任务') }}</span>
            <span v-if="duplicateHint" class="input-warn"><AppIcon :path="mdiAlertOutline" :size="14" /> {{ duplicateHint }}</span>
            <span v-if="invalidLines.length" class="input-warn"><AppIcon :path="mdiAlertOutline" :size="14" /> {{ $t('{n} 行格式无法识别，提交后会单独说明', { n: invalidLines.length }) }}</span>
          </div>
          <p v-if="hasMagnetInput" class="magnet-hint">
            <AppIcon :path="mdiAlertOutline" :size="14" />
            <span>{{ $t('磁链会先获取元数据；解析完成后需在任务列表中确认要下载的文件，确认前不会开始下载内容。') }}</span>
          </p>
        </div>

        <!-- .torrent 拖放 -->
        <div class="field">
          <div class="field-label-row">
            <span class="field-label">{{ $t('种子文件') }}</span>
            <span class="field-hint">{{ $t('.torrent · 可多选 · 单个文件 ≤ 2 MB') }}</span>
          </div>
          <div
            class="torrent-drop" :class="{ 'is-drag': dragActive, 'is-disabled': submitting }"
            role="button" tabindex="0" :aria-label="tr('拖入或选择 .torrent 文件')"
            @click="pickFiles" @keydown.enter.prevent="pickFiles" @keydown.space.prevent="pickFiles"
            @dragenter="onDragEnter" @dragover="onDragOver" @dragleave="onDragLeave" @drop="onDrop"
          >
            <input ref="fileInputRef" type="file" class="visually-hidden" accept=".torrent,application/x-bittorrent" multiple tabindex="-1" @change="onFileChange" />
            <span class="drop-icon"><AppIcon :path="mdiFileUploadOutline" :size="19" /></span>
            <span class="drop-text">
              <template v-if="dragActive">{{ $t('松开鼠标，添加 .torrent 文件') }}</template>
              <template v-else>{{ $t('拖入 .torrent 文件，或') }} <span class="drop-link">{{ $t('选择文件') }}</span></template>
            </span>
          </div>
          <ul v-if="rejected.length" class="rejected-list" role="alert">
            <li v-for="(r, i) in rejected" :key="`${r.name}-${i}`">
              <AppIcon :path="mdiAlertOutline" :size="14" /> <span class="rejected-name">{{ r.name }}</span>{{ $t('：') }}{{ r.reason }}
            </li>
          </ul>
          <div v-if="torrents.length" class="torrent-list">
            <div v-for="t in torrents" :key="t.id" class="torrent-item" :class="{ 'is-error': !!t.error }">
              <span class="torrent-icon"><AppIcon :path="mdiTrayArrowDown" :size="16" /></span>
              <span class="torrent-main">
                <span class="torrent-name" :title="t.name">{{ t.name }}</span>
                <span class="torrent-meta">{{ formatBytes(t.size) }}<template v-if="t.error"> · <span class="torrent-error">{{ t.error }}</span></template></span>
              </span>
              <button type="button" class="icon-btn torrent-remove" :aria-label="$t('移除 {name}', { name: t.name })" :disabled="submitting" @click.stop="removeTorrent(t.id)">
                <AppIcon :path="mdiClose" :size="15" />
              </button>
            </div>
          </div>
        </div>

        <!-- 保存到 -->
        <div class="field">
          <div class="field-label-row">
            <label for="newtask-dir" class="field-label">{{ $t('保存到') }}</label>
            <span class="field-hint">{{ $t('只能选择飞牛已授权的目录') }}</span>
          </div>
          <template v-if="dirsAvailable">
            <select id="newtask-dir" v-model="dir" class="select" :disabled="submitting">
              <option v-for="d in settings.authorizedDirs" :key="d" :value="d">{{ d }}{{ d === settings.defaultDir ? $t('（默认）') : '' }}</option>
            </select>
            <div class="dir-pick-row">
              <button type="button" class="btn btn--ghost btn--sm" :disabled="dirPicking || submitting" @click="pickDir">
                <AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="14" :class="{ 'icon-spin': dirPicking }" /> {{ dirPicking ? $t('等待飞牛弹窗…') : $t('从飞牛选择新目录') }}
              </button>
              <span class="field-hint">{{ $t('会打开 fnOS 原生目录弹窗并自动授权') }}</span>
            </div>
          </template>
          <div v-else class="dirs-empty-inline">
            <p><strong>{{ $t('还没有可用的授权目录。') }}</strong> {{ $t('点「从飞牛选择目录」打开系统弹窗授权新目录，也可以到 fnOS 应用设置添加后刷新。') }}</p>
            <button type="button" class="btn btn--primary btn--sm" :disabled="dirPicking || settings.loading" @click="pickDir">
              <AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="15" :class="{ 'icon-spin': dirPicking }" /> {{ dirPicking ? $t('等待飞牛弹窗…') : $t('从飞牛选择目录') }}
            </button>
            <button type="button" class="btn btn--sm" :disabled="settings.loading" @click="refreshDirs">
              <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': settings.loading }" /> {{ $t('刷新授权目录') }}
            </button>
          </div>
        </div>

        <!-- 高级选项 -->
        <div class="advanced">
          <button type="button" class="adv-toggle" :aria-expanded="showAdvanced" aria-controls="newtask-advanced" @click="showAdvanced = !showAdvanced">
            <AppIcon :path="showAdvanced ? mdiChevronUp : mdiChevronDown" :size="17" />
            {{ $t('高级选项') }} <span class="adv-hint">{{ $t('限速、连接数、User-Agent（可选）') }}</span>
          </button>
          <div v-show="showAdvanced" id="newtask-advanced" class="adv-grid">
            <div class="adv-field">
              <label for="adv-limit" class="adv-label">{{ $t('单任务限速') }}</label>
              <div class="input-affix">
                <input id="adv-limit" v-model="limitKbps" class="input" type="text" inputmode="numeric" :placeholder="$t('不限')" :disabled="submitting" :aria-invalid="!!advErrors.limit" aria-describedby="adv-limit-help" @input="clearAdv('limit')" />
                <span class="affix">KiB/s</span>
              </div>
              <p v-if="advErrors.limit" class="field-error">{{ advErrors.limit }}</p>
              <p v-else id="adv-limit-help" class="adv-help">{{ $t('留空或 0 = 不限速') }}</p>
            </div>
            <div class="adv-field">
              <label for="adv-split" class="adv-label">{{ $t('单任务连接数（split）') }}</label>
              <input id="adv-split" v-model="split" class="input" type="text" inputmode="numeric" :placeholder="$t('默认（{n}）', { n: settings.effective?.split ?? 5 })" :disabled="submitting" :aria-invalid="!!advErrors.split" @input="clearAdv('split')" />
              <p v-if="advErrors.split" class="field-error">{{ advErrors.split }}</p>
              <p v-else class="adv-help">{{ $t('1–16，aria2 split 是单任务总连接数（与每服务器连接数取较小值，不是相乘）') }}</p>
            </div>
            <div class="adv-field">
              <label for="adv-conn" class="adv-label">{{ $t('每服务器连接数') }}</label>
              <input id="adv-conn" v-model="connPerServer" class="input" type="text" inputmode="numeric" :placeholder="$t('默认（{n}）', { n: settings.effective?.max_connection_per_server ?? 5 })" :disabled="submitting" :aria-invalid="!!advErrors.conn" @input="clearAdv('conn')" />
              <p v-if="advErrors.conn" class="field-error">{{ advErrors.conn }}</p>
              <p v-else class="adv-help">{{ $t('1–16，对同一服务器的最大连接数；与单任务连接数取较小值') }}</p>
            </div>
            <div class="adv-field adv-field--wide">
              <label for="adv-ua" class="adv-label">User-Agent</label>
              <input id="adv-ua" v-model="userAgent" class="input" type="text" :placeholder="$t('留空使用 aria2 默认值')" :disabled="submitting" :aria-invalid="!!advErrors.ua" @input="clearAdv('ua')" />
              <p v-if="advErrors.ua" class="field-error">{{ advErrors.ua }}</p>
              <p v-else class="adv-help">{{ $t('少数下载源会校验 User-Agent') }}</p>
            </div>
          </div>
        </div>

        <!-- 逐条结果 -->
        <section v-if="lastResults.length" class="result-block" aria-live="polite" id="newtask-result-hint">
          <div class="result-head">
            <template v-if="addedCount > 0">
              <AppIcon :path="mdiCheckCircleOutline" :size="17" class="ok-icon" />
              <strong>{{ $t('已添加 {n} 个任务', { n: addedCount }) }}</strong>
            </template>
            <template v-if="failedResults.length">
              <AppIcon :path="mdiAlertOutline" :size="17" class="fail-icon" />
              <span><strong>{{ $t('{n} 项未添加', { n: failedResults.length }) }}</strong>{{ addedCount > 0 ? $t('，已保留在输入框中') : $t('，请查看原因后重试') }}</span>
            </template>
          </div>
          <ul class="result-list">
            <li v-for="r in lastResults" :key="r.key" :class="r.ok ? 'is-ok' : 'is-fail'">
              <AppIcon :path="r.ok ? mdiCheckCircleOutline : mdiAlertCircleOutline" :size="15" />
              <span class="result-label" :title="r.label">{{ truncateMiddle(r.label, 78) }}</span>
              <span class="result-msg">{{ r.message }}</span>
            </li>
          </ul>
        </section>
      </div>

      <footer class="dialog-foot newtask-foot">
        <span class="foot-hint">
          <template v-if="submitting"><AppIcon :path="mdiLoading" :size="14" class="icon-spin" /> {{ submitNote || $t('正在逐个添加，请稍候…') }}</template>
          <template v-else><kbd class="kbd">Ctrl</kbd> + <kbd class="kbd">Enter</kbd> {{ $t('提交') }}</template>
        </span>
        <div class="foot-actions">
          <button type="button" class="btn" :disabled="submitting" @click="requestClose">{{ $t('取消') }}</button>
          <button type="button" class="btn btn--primary" :disabled="submitDisabled" data-testid="submit-new-task" @click="submit">
            <AppIcon v-if="submitting" :path="mdiLoading" :size="16" class="icon-spin" />
            {{ submitLabel }}
          </button>
        </div>
      </footer>
    </div>
  </VDialog>
</template>

<style scoped lang="scss">
.newtask-card { width: 100%; max-height: min(88dvh, 860px); display: flex; flex-direction: column; }
.dialog-head { flex: none; display: flex; align-items: flex-start; gap: 10px; padding: 17px 14px 10px 22px; }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 17px; line-height: 24px; font-weight: 650; letter-spacing: -0.01em; color: var(--text-1); }
.dialog-sub { margin: 3px 0 0; font-size: 12.5px; line-height: 1.5; color: var(--text-3); }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -2px 0 0 0; flex: none; }
.dialog-close:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.newtask-body { flex: 1; min-height: 0; overflow-y: auto; padding: 6px 22px 6px; overscroll-behavior: contain; }
.field { margin-bottom: 14px; }
.field-label-row { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; margin-bottom: 6px; flex-wrap: wrap; }
.field-label { font-size: 12.5px; font-weight: 600; color: var(--text-1); }
.field-hint { font-size: 11.5px; color: var(--text-3); }
.dir-pick-row { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; margin-top: 6px; }
.dir-pick-row .btn { height: 28px; font-size: 11.5px; }
.textarea { display: block; width: 100%; resize: vertical; min-height: 112px; max-height: 260px; padding: 9px 11px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--text-1); font-family: var(--font-mono); font-size: 12px; line-height: 1.65; outline: none; transition: border-color 120ms ease, box-shadow 120ms ease; }
.textarea::placeholder { color: var(--text-3); opacity: 0.85; }
.textarea:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.textarea.has-error { border-color: var(--danger-border); }
.textarea:disabled { opacity: 0.65; background: var(--surface-subtle); }
.input-meta { display: flex; align-items: center; flex-wrap: wrap; gap: 4px 12px; margin-top: 6px; min-height: 18px; font-size: 12px; color: var(--text-3); }
.add-count { color: var(--text-2); font-variant-numeric: tabular-nums; }
.add-count b { font-weight: 650; color: var(--text-1); }
.add-count.is-zero { color: var(--text-3); }
.add-count.is-zero b { color: var(--text-2); }
.input-warn { display: inline-flex; align-items: center; gap: 3px; color: var(--warn-text); font-size: 11.5px; }
.magnet-hint { display: flex; align-items: flex-start; gap: 5px; margin: 7px 0 0; padding: 6px 8px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 6px; font-size: 11.5px; line-height: 1.5; }
.magnet-hint .app-icon { flex: none; margin-top: 1px; }
.torrent-drop { display: flex; align-items: center; justify-content: center; gap: 7px; min-height: 44px; padding: 8px 12px; border: 1px dashed var(--border-strong); border-radius: 6px; background: var(--surface-subtle); color: var(--text-2); font-size: 12.5px; cursor: pointer; transition: border-color 120ms ease, background-color 120ms ease; text-align: center; }
.torrent-drop:hover { border-color: var(--primary); background: var(--primary-tint); }
.torrent-drop:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.torrent-drop.is-drag { border-color: var(--primary); border-style: solid; background: var(--primary-tint); color: var(--primary-strong); }
.torrent-drop.is-disabled { opacity: 0.6; cursor: default; }
.drop-icon { color: var(--text-3); display: inline-flex; }
.torrent-drop.is-drag .drop-icon { color: var(--primary-strong); }
.drop-link { color: var(--primary-strong); font-weight: 600; text-decoration: underline; text-underline-offset: 2px; }
.rejected-list { list-style: none; margin: 6px 0 0; padding: 0; font-size: 11.5px; line-height: 1.55; color: var(--danger); }
.rejected-list li { display: flex; align-items: flex-start; gap: 4px; padding: 1px 0; }
.rejected-list .app-icon { flex: none; margin-top: 2px; }
.rejected-name { overflow-wrap: anywhere; }
.torrent-list { margin-top: 7px; display: flex; flex-direction: column; gap: 4px; }
.torrent-item { display: flex; align-items: center; gap: 7px; padding: 5px 5px 5px 8px; border: 1px solid var(--border-subtle); border-radius: 6px; background: var(--surface); min-width: 0; }
.torrent-item.is-error { border-color: var(--danger-border); background: var(--danger-bg); }
.torrent-icon { width: 26px; height: 26px; display: inline-flex; align-items: center; justify-content: center; border-radius: 5px; background: var(--primary-tint); color: var(--primary-strong); flex: none; }
.torrent-main { flex: 1; min-width: 0; display: flex; flex-direction: column; gap: 1px; }
.torrent-name { font-size: 12.5px; font-weight: 550; color: var(--text-1); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.torrent-meta { font-size: 11px; color: var(--text-3); white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.torrent-error { color: var(--danger); }
.torrent-remove { width: 26px; height: 26px; color: var(--text-3); flex: none; }
.torrent-remove:hover:not(:disabled) { color: var(--text-1); background: var(--hover); }
.select { width: 100%; height: 38px; padding: 0 30px 0 10px; border: 1px solid var(--border); border-radius: 6px; background-color: var(--surface); color: var(--text-1); font-size: 12.5px; font-family: var(--font-mono); outline: none; appearance: none; -webkit-appearance: none; cursor: pointer; background-image: url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='16' height='16' viewBox='0 0 24 24'%3E%3Cpath fill='%23708089' d='M7.41 8.58 12 13.17l4.59-4.59L18 10l-6 6-6-6z'/%3E%3C/svg%3E"); background-repeat: no-repeat; background-position: right 8px center; }
.select:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.select:disabled { opacity: 0.65; }
.dirs-empty-inline { display: flex; align-items: center; gap: 10px; flex-wrap: wrap; padding: 9px 11px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 7px; font-size: 12px; line-height: 1.55; }
.dirs-empty-inline p { margin: 0; flex: 1; min-width: 180px; }
.dirs-empty-inline .btn { flex: none; background: var(--surface); }
.advanced { border-top: 1px solid var(--border-subtle); padding-top: 8px; margin-top: 2px; }
.adv-toggle { display: inline-flex; align-items: center; gap: 3px; height: 30px; padding: 0 5px; margin-left: -5px; border: 0; background: transparent; color: var(--text-2); font-size: 12.5px; font-weight: 550; cursor: pointer; border-radius: 5px; font-family: inherit; }
.adv-toggle:hover { color: var(--text-1); background: var(--hover); }
.adv-toggle:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.adv-hint { font-weight: 400; color: var(--text-3); font-size: 11.5px; margin-left: 3px; }
.adv-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 11px 10px; padding: 6px 0 4px; }
.adv-field { min-width: 0; }
.adv-field--wide { grid-column: 1 / -1; }
.adv-label { display: block; margin-bottom: 4px; font-size: 11.5px; font-weight: 550; color: var(--text-2); }
.input { width: 100%; height: 36px; padding: 0 9px; border: 1px solid var(--border); border-radius: 5px; background: var(--surface); color: var(--text-1); font-size: 12.5px; font-family: inherit; outline: none; }
.input::placeholder { color: var(--text-3); }
.input:focus { border-color: var(--primary); box-shadow: 0 0 0 3px var(--focus-ring); }
.input:disabled { opacity: 0.65; }
.input[aria-invalid='true'] { border-color: var(--danger); }
.input-affix { display: flex; align-items: center; gap: 5px; }
.input-affix .input { flex: 1; min-width: 0; }
.affix { font-size: 11px; color: var(--text-3); flex: none; }
.adv-help { margin: 3px 0 0; font-size: 10.5px; line-height: 1.45; color: var(--text-3); }
.field-error { margin: 3px 0 0; font-size: 11px; line-height: 1.45; color: var(--danger); }
.form-alert { display: flex; align-items: flex-start; gap: 6px; margin: 4px 0 10px; padding: 8px 10px; border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger-text); border-radius: 6px; font-size: 12px; line-height: 1.55; }
.form-alert .app-icon { flex: none; margin-top: 1px; color: var(--danger); }
.result-block { margin: 4px 0 10px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); padding: 8px 10px 6px; }
.result-head { display: flex; align-items: center; gap: 5px; flex-wrap: wrap; font-size: 12.5px; color: var(--text-2); margin-bottom: 4px; }
.result-head strong { font-weight: 600; color: var(--text-1); }
.ok-icon { color: var(--success); }
.fail-icon { color: var(--danger); }
.result-list { list-style: none; margin: 0; padding: 0; max-height: 156px; overflow-y: auto; }
.result-list li { display: flex; align-items: flex-start; gap: 6px; padding: 3px 0; font-size: 11.5px; line-height: 1.5; min-width: 0; }
.result-list li .app-icon { flex: none; margin-top: 2px; }
.result-list li.is-ok .app-icon { color: var(--success); }
.result-list li.is-fail .app-icon { color: var(--danger); }
.result-label { flex: 1 1 40%; min-width: 0; color: var(--text-2); overflow-wrap: anywhere; }
.result-msg { flex: 0 1 auto; color: var(--text-3); text-align: right; overflow-wrap: anywhere; }
.result-list li.is-fail .result-msg { color: var(--danger); }
.newtask-foot { flex: none; display: flex; align-items: center; justify-content: space-between; gap: 10px; padding: 11px 22px 14px; border-top: 1px solid var(--border-subtle); }
.foot-hint { display: inline-flex; align-items: center; gap: 4px; font-size: 11.5px; color: var(--text-3); white-space: nowrap; }
.kbd { display: inline-flex; align-items: center; justify-content: center; height: 19px; padding: 0 5px; border: 1px solid var(--border); border-bottom-width: 2px; border-radius: 4px; background: var(--surface-subtle); font-family: var(--font-mono); font-size: 10px; color: var(--text-2); }
.foot-actions { display: flex; gap: 8px; margin-left: auto; }

@media (max-width: 640px) {
  .newtask-card { max-height: none; height: 100%; border-radius: 0; border: 0; }
  .newtask-body { padding: 4px 16px 8px; }
  .dialog-head { padding: 14px 8px 8px 16px; }
  .newtask-foot { padding: 10px 16px calc(12px + env(safe-area-inset-bottom)); }
  .foot-hint { display: none; }
  .foot-actions { width: 100%; }
  .foot-actions .btn { flex: 1; justify-content: center; height: 40px; }
  .adv-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .adv-field--wide { grid-column: 1 / -1; }
  .textarea { font-size: 16px; }
  .select, .input { font-size: 16px; }
}
</style>
