<script setup lang="ts">
import { locale, setLocale, t as tr } from '@/i18n';
import { computed, onMounted, reactive, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import {
  mdiAlertOutline, mdiCheck, mdiClose, mdiFolderOutline, mdiFolderPlusOutline, mdiInformationOutline, mdiLoading, mdiPaletteOutline,
  mdiPlus, mdiRefresh, mdiTranslate, mdiTuneVariant, mdiUndoVariant, mdiWeb, mdiWeatherNight, mdiWhiteBalanceSunny,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { useFnosDirectoryPicker } from '@/composables/useFnosDirectoryPicker';
import type { ThemePref, Density } from '@/stores/ui';
import type { AppSettings, FileAllocation } from '@/types/api';

type Tab = 'download' | 'network' | 'appearance' | 'shortcuts';
type Num = number | string;
interface DraftForm {
  default_dir: string;
  max_concurrent: Num;
  global_download_limit: Num;
  split: Num;
  max_connection_per_server: Num;
  file_allocation: FileAllocation;
  listen_port: Num;
  allowed_origins: string[];
}

const TABS = computed<{ id: Tab; label: string }[]>(() => [
  { id: 'download', label: tr('下载') },
  { id: 'network', label: tr('网络') },
  { id: 'appearance', label: tr('外观') },
  { id: 'shortcuts', label: tr('快捷键') },
]);

const route = useRoute();
const router = useRouter();
const settings = useSettingsStore();
const ui = useUiStore();
const { picking: dirPicking, pickDirectory } = useFnosDirectoryPicker();

function parseTab(raw: unknown): Tab {
  return TABS.value.some((t) => t.id === raw) ? (raw as Tab) : 'download';
}
const tab = ref<Tab>(parseTab(route.query.tab));

function setTab(next: Tab): void {
  if (tab.value === next) return;
  tab.value = next;
  void router.replace({ query: { ...route.query, tab: next } });
}

const draft = reactive<DraftForm>({
  default_dir: '', max_concurrent: 2, global_download_limit: 0, split: 5, max_connection_per_server: 5,
  file_allocation: 'falloc', listen_port: 16800, allowed_origins: [],
});
const baseline = ref<AppSettings | null>(null);
const limitEnabled = ref(false);
const touched = reactive<Record<string, boolean>>({});
const attempted = ref(false);
const originInput = ref('');
const originsError = ref('');

function clone(s: AppSettings): AppSettings { return JSON.parse(JSON.stringify(s)) as AppSettings; }

/** 基线按与 normalize 相同的字段顺序与兜底值重建：无授权目录时 default_dir 为空串（避免假的未保存状态），
 *  旧后端缺少 file_allocation 时按默认 falloc 处理。 */
function baselineOf(s: AppSettings): AppSettings {
  return {
    default_dir: settings.authorizedDirs.length ? s.default_dir : '',
    max_concurrent: s.max_concurrent,
    global_download_limit: s.global_download_limit,
    split: s.split,
    max_connection_per_server: s.max_connection_per_server,
    file_allocation: s.file_allocation === 'none' ? 'none' : 'falloc',
    listen_port: s.listen_port,
    allowed_origins: [...s.allowed_origins],
  };
}

function assignDraft(s: AppSettings): void {
  draft.default_dir = settings.authorizedDirs.length ? s.default_dir : '';
  draft.max_concurrent = s.max_concurrent;
  draft.global_download_limit = s.global_download_limit;
  draft.split = s.split;
  draft.max_connection_per_server = s.max_connection_per_server;
  draft.file_allocation = s.file_allocation === 'none' ? 'none' : 'falloc';
  draft.listen_port = s.listen_port;
  draft.allowed_origins = [...s.allowed_origins];
  limitEnabled.value = s.global_download_limit > 0;
}

function normalize(form: DraftForm): AppSettings {
  return {
    default_dir: settings.authorizedDirs.length ? form.default_dir : '',
    max_concurrent: Number(form.max_concurrent) || 0,
    global_download_limit: limitEnabled.value ? Number(form.global_download_limit) || 0 : 0,
    split: Number(form.split) || 0,
    max_connection_per_server: Number(form.max_connection_per_server) || 0,
    file_allocation: form.file_allocation === 'none' ? 'none' : 'falloc',
    listen_port: Number(form.listen_port) || 0,
    allowed_origins: [...form.allowed_origins],
  };
}

const dirty = computed(() => {
  if (!baseline.value) return false;
  return JSON.stringify(normalize(draft)) !== JSON.stringify(baseline.value);
});

function isInt(v: Num, min: number, max: number): boolean {
  if (v === '' || v === null || v === undefined) return false;
  const n = Number(v);
  return Number.isInteger(n) && n >= min && n <= max;
}

const localErrors = computed<Record<string, string>>(() => {
  const e: Record<string, string> = {};
  // 全新安装时还没有授权目录：server 允许 default_dir 为空串，此时跳过必填校验，其他设置仍可保存。
  if (settings.authorizedDirs.length > 0) {
    if (!draft.default_dir) e.default_dir = tr('请选择一个保存目录。');
    else if (!settings.authorizedDirs.includes(draft.default_dir)) e.default_dir = tr('该目录不在 fnOS 授权目录中，请重新选择。');
  }
  if (!isInt(draft.max_concurrent, 1, 5)) e.max_concurrent = tr('请输入 1–5 的整数。');
  if (limitEnabled.value && !isInt(draft.global_download_limit, 1, 1048576)) e.global_download_limit = tr('请输入 1–1048576 的整数（KiB/s）；不限速请关闭开关。');
  if (!isInt(draft.split, 1, 16)) e.split = tr('请输入 1–16 的整数。');
  if (!isInt(draft.max_connection_per_server, 1, 16)) e.max_connection_per_server = tr('请输入 1–16 的整数。');
  if (draft.file_allocation !== 'falloc' && draft.file_allocation !== 'none') e.file_allocation = tr('请选择文件空间分配方式。');
  if (!isInt(draft.listen_port, 1024, 65535)) e.listen_port = tr('请输入 1024–65535 之间的端口号。');
  if (originsError.value) e.allowed_origins = originsError.value;
  return e;
});

const errors = computed<Record<string, string>>(() => {
  const out: Record<string, string> = {};
  for (const [key, msg] of Object.entries(localErrors.value)) {
    if (settings.fieldErrors[key]) continue;
    if (attempted.value || touched[key] || key === 'allowed_origins') out[key] = msg;
  }
  for (const [key, msg] of Object.entries(settings.fieldErrors)) out[key] = msg;
  return out;
});

const hasBlockingError = computed(() => Object.keys(localErrors.value).length > 0);
const generalError = computed(() => (settings.error && !Object.keys(settings.fieldErrors).length ? settings.error : ''));
const effective = computed(() => settings.effective ?? settings.settings);

const allocationOptions = computed<{ id: FileAllocation; label: string; hint: string }[]>(() => [
  { id: 'falloc', label: tr('预占空间（falloc，默认）'), hint: tr('开始下载前一次性预留完整文件空间，类似 Motrix，机械盘更友好；会立即占用整份文件大小。') },
  { id: 'none', label: tr('边下边占（none）'), hint: tr('写到哪占到哪，未下完占用较少；机械盘可能产生碎片。') },
]);
const effectiveAllocationLabel = computed(() => (effective.value?.file_allocation === 'none' ? tr('边下边占（none）') : tr('预占空间（falloc）')));
function setAllocation(next: FileAllocation): void {
  draft.file_allocation = next;
  clearErr('file_allocation');
}

function touch(key: string): void { touched[key] = true; }
function clearErr(key: string): void {
  if (touched[key]) touched[key] = false;
  if (settings.fieldErrors[key]) settings.clearFieldError(key);
  if (key === 'allowed_origins' && originsError.value) originsError.value = '';
}

function onLimitToggle(): void {
  if (limitEnabled.value) {
    if (!draft.global_download_limit || Number(draft.global_download_limit) <= 0) draft.global_download_limit = 1024;
  } else {
    draft.global_download_limit = 0;
  }
  clearErr('global_download_limit');
}

function addOrigin(): void {
  const raw = originInput.value.trim().replace(/\/+$/, '');
  if (!raw) return;
  if (draft.allowed_origins.includes(raw)) { originsError.value = tr('这个来源已经在列表中。'); return; }
  let url: URL;
  try { url = new URL(raw); } catch { originsError.value = tr('请输入合法的来源地址，例如 https://pikpak.example.com'); return; }
  if (url.protocol !== 'http:' && url.protocol !== 'https:') { originsError.value = tr('只支持 http(s) 来源。'); return; }
  if (url.origin !== raw) { originsError.value = tr('请只填写来源（协议 + 主机 + 端口），不要带路径、查询参数或末尾的斜杠。'); return; }
  if (draft.allowed_origins.length >= 20) { originsError.value = tr('最多允许 20 个来源。'); return; }
  draft.allowed_origins.push(raw);
  originInput.value = '';
  originsError.value = '';
  clearErr('allowed_origins');
}

function removeOrigin(index: number): void {
  draft.allowed_origins.splice(index, 1);
  clearErr('allowed_origins');
}

function discard(): void {
  if (!baseline.value) return;
  assignDraft(baseline.value);
  attempted.value = false;
  originInput.value = '';
  originsError.value = '';
  for (const key of Object.keys(touched)) touched[key] = false;
  for (const key of Object.keys(settings.fieldErrors)) settings.clearFieldError(key);
  ui.pushToast(tr('已放弃未保存的更改'), { duration: 1800 });
}

async function save(): Promise<void> {
  if (settings.saving) return;
  attempted.value = true;
  if (hasBlockingError.value) {
    ui.pushToast(tr('请先修正标出的字段，再保存。'), { tone: 'warning' });
    return;
  }
  const res = await settings.apply(normalize(draft));
  if (res.ok && settings.settings) {
    baseline.value = baselineOf(settings.settings);
    assignDraft(settings.settings);
    attempted.value = false;
    for (const key of Object.keys(touched)) touched[key] = false;
    ui.pushToast(tr('设置已应用'), { tone: 'success' });
  } else if (res.ok) {
    ui.pushToast(tr('设置已应用'), { tone: 'success' });
  } else {
    ui.pushToast(res.message ?? tr('保存失败，请稍后重试。'), { tone: 'error' });
  }
}

async function refreshDirs(): Promise<void> {
  const wasDirty = dirty.value;
  await settings.load(true);
  if (!wasDirty && settings.settings) {
    baseline.value = baselineOf(settings.settings);
    assignDraft(settings.settings);
  }
  if (settings.hasDirs) ui.pushToast(tr('授权目录已刷新'), { tone: 'success' });
  else ui.pushToast(tr('仍未获取到授权目录：请用「从飞牛选择目录」授权，或到 fnOS 应用设置添加'), { tone: 'warning', duration: 5000 });
}

async function pickDir(): Promise<void> {
  const ok = await pickDirectory();
  if (ok && !dirty.value && settings.settings) {
    baseline.value = baselineOf(settings.settings);
    assignDraft(settings.settings);
  }
}

watch(() => settings.settings, (s) => {
  if (s && !baseline.value) { baseline.value = baselineOf(s); assignDraft(s); }
}, { immediate: true });

onMounted(() => { void settings.load(); });

// 外观（本机偏好，立即生效，无需保存）
const themeOptions = computed<{ id: ThemePref; label: string; hint: string; icon: string }[]>(() => [
  { id: 'system', label: tr('跟随系统'), hint: tr('跟随操作系统的深浅色设置'), icon: mdiWhiteBalanceSunny },
  { id: 'light', label: tr('浅色'), hint: tr('明亮的界面'), icon: mdiWhiteBalanceSunny },
  { id: 'dark', label: tr('深色'), hint: tr('适合夜间使用'), icon: mdiWeatherNight },
]);
const languageOptions = computed<{ id: 'zh' | 'en'; label: string; hint: string }[]>(() => [
  { id: 'zh', label: '中文', hint: tr('简体中文界面') },
  { id: 'en', label: 'English', hint: tr('英文界面') },
]);
const densityOptions = computed<{ id: Density; label: string; hint: string }[]>(() => [
  { id: 'comfortable', label: tr('舒适'), hint: tr('每行 64px，信息更舒展') },
  { id: 'compact', label: tr('紧凑'), hint: tr('每行 52px，同屏显示更多任务') },
]);
function setTheme(id: ThemePref): void { ui.setThemePref(id); }
function setDensity(id: Density): void { ui.setDensity(id); }

const shortcutGroups = computed<{ title: string; rows: { keys: string[]; label: string }[] }[]>(() => [
  { title: tr('全局'), rows: [
    { keys: ['N'], label: tr('新建任务') },
    { keys: ['/'], label: tr('聚焦搜索框') },
    { keys: ['Esc'], label: tr('关闭弹窗或详情抽屉；没有弹窗时清除选择、让输入框失焦') },
  ] },
  { title: tr('任务列表'), rows: [
    { keys: ['Enter'], label: tr('在任务行上打开任务详情') },
    { keys: ['Space'], label: tr('在任务行上暂停 / 继续') },
    { keys: ['Delete'], label: tr('在任务行上移除任务（会先确认）') },
    { keys: ['Ctrl', 'A'], label: tr('选择当前列表的全部任务（macOS 用 ⌘）') },
    { keys: ['Shift', tr('点击')], label: tr('选择连续范围') },
    { keys: ['Ctrl', tr('点击')], label: tr('追加或取消单个选择（macOS 用 ⌘）') },
  ] },
  { title: tr('新建任务对话框'), rows: [
    { keys: ['Ctrl', 'Enter'], label: tr('提交链接与种子（macOS 用 ⌘）') },
  ] },
]);
</script>

<template>
  <div class="page settings-page">
    <div class="page-inner">
      <header class="page-head">
        <div>
          <h1 class="page-title">{{ $t('设置') }}</h1>
          <p class="page-desc">{{ $t('服务端设置保存后立即生效，部分网络设置需要重启 MoDL；外观偏好只保存在本机浏览器。') }}</p>
        </div>
        <button type="button" class="btn btn--sm" :disabled="settings.loading" :title="$t('重新读取设置')" @click="refreshDirs">
          <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': settings.loading }" /> {{ $t('重新读取') }}
        </button>
      </header>

      <div class="tabs" role="tablist" :aria-label="$t('设置分类')">
        <button
          v-for="t in TABS" :key="t.id" type="button" class="tab" role="tab" :aria-selected="tab === t.id"
          :class="{ 'is-active': tab === t.id }" @click="setTab(t.id)"
        >{{ t.label }}</button>
      </div>

      <!-- 加载中 / 加载失败 -->
      <div v-if="!settings.loaded && settings.loading" class="set-skeleton" aria-busy="true">
        <div class="sk-card" /><div class="sk-card" />
      </div>
      <div v-else-if="!settings.loaded && settings.error" class="state-card" role="alert">
        <span class="state-icon state-icon--danger"><AppIcon :path="mdiAlertOutline" :size="22" /></span>
        <h2>{{ $t('无法读取设置') }}</h2>
        <p>{{ settings.error }}</p>
        <button type="button" class="btn btn--primary" @click="settings.load(true)"><AppIcon :path="mdiRefresh" :size="16" /> {{ $t('重试') }}</button>
      </div>

      <template v-else-if="settings.settings">
        <!-- ── 下载 ── -->
        <div v-if="tab === 'download'" role="tabpanel" :aria-label="$t('下载设置')">
          <div v-if="generalError" class="form-alert" role="alert"><AppIcon :path="mdiAlertOutline" :size="16" /><span>{{ generalError }}</span></div>

          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiFolderOutline" :size="17" /> {{ $t('保存位置') }}</h2>
              <p class="card-desc">{{ $t('新任务默认保存到该目录；只能选择飞牛已授权的目录。点「从飞牛选择目录」会打开 fnOS 原生弹窗授权，无需再去应用设置。') }}</p>
            </div>
            <div v-if="settings.authorizedDirs.length" class="field">
              <label for="set-default-dir" class="field-label">{{ $t('默认下载目录') }}</label>
              <select id="set-default-dir" v-model="draft.default_dir" class="select" :class="{ 'is-invalid': !!errors.default_dir }" :aria-invalid="!!errors.default_dir" @change="clearErr('default_dir')">
                <option v-for="d in settings.authorizedDirs" :key="d" :value="d">{{ d }}</option>
              </select>
              <p v-if="errors.default_dir" class="field-error">{{ errors.default_dir }}</p>
              <p v-else class="field-help">{{ $t('当前生效：') }}<code>{{ effective?.default_dir }}</code>{{ $t('。目录来自 fnOS 授权（应用内选择或应用设置），MoDL 无权读取其他路径。') }}</p>
            </div>
            <div v-else class="dirs-empty">
              <AppIcon :path="mdiInformationOutline" :size="18" />
              <div>
                <strong>{{ $t('还没有可用的授权目录') }}</strong>
                <p>{{ $t('点「从飞牛选择目录」打开系统弹窗授权；也可以到 fnOS「应用设置 → 授权目录」添加后刷新。没有授权目录时仍可保存其他设置，但无法新建下载任务。') }}</p>
              </div>
              <div class="dir-actions">
                <button type="button" class="btn btn--primary btn--sm" :disabled="dirPicking || settings.loading" @click="pickDir"><AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="15" :class="{ 'icon-spin': dirPicking }" /> {{ dirPicking ? $t('等待飞牛弹窗…') : $t('从飞牛选择目录') }}</button>
                <button type="button" class="btn btn--sm" :disabled="settings.loading" @click="refreshDirs"><AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': settings.loading }" /> {{ $t('刷新授权目录') }}</button>
              </div>
            </div>
            <div class="dir-list">
              <div class="dir-list-head">
                <span>{{ $t('已授权目录') }}</span>
                <div class="dir-actions">
                  <button type="button" class="btn btn--primary btn--sm" :disabled="dirPicking || settings.loading" @click="pickDir">
                    <AppIcon :path="dirPicking ? mdiLoading : mdiFolderPlusOutline" :size="14" :class="{ 'icon-spin': dirPicking }" /> {{ dirPicking ? $t('等待飞牛弹窗…') : $t('从飞牛选择目录') }}
                  </button>
                  <button type="button" class="btn btn--ghost btn--sm" :disabled="settings.loading" @click="refreshDirs">
                    <AppIcon :path="mdiRefresh" :size="14" :class="{ 'icon-spin': settings.loading }" /> {{ $t('刷新') }}
                  </button>
                </div>
              </div>
              <ul v-if="settings.authorizedDirs.length" class="dirs">
                <li v-for="d in settings.authorizedDirs" :key="d">
                  <AppIcon :path="mdiFolderOutline" :size="15" />
                  <code>{{ d }}</code>
                  <span v-if="d === settings.settings.default_dir" class="mini-tag">{{ $t('当前默认') }}</span>
                </li>
              </ul>
              <p v-else class="dirs-none">{{ $t('尚未获取到授权目录。') }}</p>
              <p class="field-help">{{ $t('列表来自 fnOS 的授权配置；可在应用内用系统弹窗新增，或到 fnOS 应用设置增删后点「刷新」。') }}</p>
            </div>
          </section>

          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiTuneVariant" :size="17" /> {{ $t('下载性能') }}</h2>
              <p class="card-desc">{{ $t('控制并发与带宽。下方是待保存的新值；每项会标出当前生效值。') }}</p>
            </div>
            <div class="form-grid">
              <div class="field">
                <label for="set-max-concurrent" class="field-label">{{ $t('同时下载任务数（队列）') }}</label>
                <input id="set-max-concurrent" v-model="draft.max_concurrent" class="input" type="text" inputmode="numeric" :placeholder="$t('1–5，默认 2')" :aria-invalid="!!errors.max_concurrent" @input="clearErr('max_concurrent')" @blur="touch('max_concurrent')" />
                <p v-if="errors.max_concurrent" class="field-error">{{ errors.max_concurrent }}</p>
                <p v-else class="field-help">{{ $t('1–5，默认 2。超出的任务进入「等待中」队列；PikPak 等限流网盘建议设为 2。当前生效：{n}', { n: effective?.max_concurrent ?? '—' }) }}</p>
              </div>
              <div class="field">
                <label for="set-split" class="field-label">{{ $t('单任务连接数（split）') }}</label>
                <input id="set-split" v-model="draft.split" class="input" type="text" inputmode="numeric" :aria-invalid="!!errors.split" @input="clearErr('split')" @blur="touch('split')" />
                <p v-if="errors.split" class="field-error">{{ errors.split }}</p>
                <p v-else class="field-help">{{ $t('1–16，仅对 http(s)/ftp 生效。aria2 的 split 是单任务总连接数，与「每服务器连接数」取较小值而不是相乘（16 / 16 只开 16 路，不是 256 路）。当前生效：{n}', { n: effective?.split ?? '—' }) }}</p>
              </div>
              <div class="field">
                <label for="set-conn" class="field-label">{{ $t('每服务器连接数') }}</label>
                <input id="set-conn" v-model="draft.max_connection_per_server" class="input" type="text" inputmode="numeric" :aria-invalid="!!errors.max_connection_per_server" @input="clearErr('max_connection_per_server')" @blur="touch('max_connection_per_server')" />
                <p v-if="errors.max_connection_per_server" class="field-error">{{ errors.max_connection_per_server }}</p>
                <p v-else class="field-help">{{ $t('1–16，对同一服务器的最大连接数。当前生效：{n}', { n: effective?.max_connection_per_server ?? '—' }) }}</p>
              </div>
              <div class="field field--span">
                <div class="alloc-head">
                  <span id="set-allocation-label" class="field-label">{{ $t('文件空间分配') }}</span>
                  <span class="alloc-effective">{{ $t('当前生效：') }}<b>{{ effectiveAllocationLabel }}</b></span>
                </div>
                <div class="choice-grid choice-grid--2 alloc-grid" role="radiogroup" aria-labelledby="set-allocation-label">
                  <button
                    v-for="opt in allocationOptions" :key="opt.id" type="button" role="radio"
                    :aria-checked="draft.file_allocation === opt.id" class="choice-card choice-card--alloc"
                    :class="{ 'is-active': draft.file_allocation === opt.id }" @click="setAllocation(opt.id)"
                  >
                    <span class="choice-body">
                      <span class="choice-title">
                        {{ opt.label }}
                        <span v-if="draft.file_allocation === opt.id" class="choice-check"><AppIcon :path="mdiCheck" :size="12" /></span>
                      </span>
                      <span class="choice-hint">{{ opt.hint }}</span>
                    </span>
                  </button>
                </div>
                <p v-if="errors.file_allocation" class="field-error">{{ errors.file_allocation }}</p>
                <p v-else class="field-help">{{ $t('默认使用「预占空间（falloc）」，保存后按现有设置流程写入 aria2 的') }} <code>file-allocation</code>{{ $t('。') }}</p>
              </div>
              <div class="field field--span">
                <div class="limit-row">
                  <div>
                    <label class="field-label" for="set-limit">{{ $t('全局限速') }}</label>
                    <p class="field-help limit-hint">{{ $t('对所有任务合计限速，单位 KiB/s（1 MiB/s = 1024 KiB/s）。') }}</p>
                  </div>
                  <button
                    type="button" role="switch" :aria-checked="limitEnabled" class="switch" :class="{ 'is-on': limitEnabled }"
                    :aria-label="$t('启用全局限速')" @click="limitEnabled = !limitEnabled; onLimitToggle()"
                  ><span class="switch-knob" /></button>
                </div>
                <div v-if="limitEnabled" class="limit-input-row">
                  <input id="set-limit" v-model="draft.global_download_limit" class="input limit-input" type="text" inputmode="numeric" :aria-invalid="!!errors.global_download_limit" @input="clearErr('global_download_limit')" @blur="touch('global_download_limit')" />
                  <span class="unit">KiB/s</span>
                </div>
                <p v-if="errors.global_download_limit" class="field-error">{{ errors.global_download_limit }}</p>
                <p v-else class="field-help">{{ $t('当前生效：{value}', { value: effective?.global_download_limit ? `${effective?.global_download_limit} KiB/s` : $t('不限速') }) }}</p>
              </div>
            </div>
          </section>
        </div>

        <!-- ── 网络 ── -->
        <div v-else-if="tab === 'network'" role="tabpanel" :aria-label="$t('网络设置')">
          <div v-if="generalError" class="form-alert" role="alert"><AppIcon :path="mdiAlertOutline" :size="16" /><span>{{ generalError }}</span></div>
          <div v-if="settings.restartRequired" class="form-alert form-alert--warn" role="status">
            <AppIcon :path="mdiInformationOutline" :size="16" />
            <span>{{ $t('有已保存的设置需要重启 MoDL 才能生效。重启不会丢失任务与下载进度。') }}</span>
          </div>

          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiWeb" :size="17" /> {{ $t('监听端口与跨域来源') }}</h2>
              <p class="card-desc">{{ $t('MoDL 的管理界面、API 与 aria2 JSON-RPC 共用同一个端口。') }}</p>
            </div>
            <div class="field field--narrow">
              <label for="set-port" class="field-label">{{ $t('监听端口') }}</label>
              <input id="set-port" v-model="draft.listen_port" class="input" type="text" inputmode="numeric" :aria-invalid="!!errors.listen_port" @input="clearErr('listen_port')" @blur="touch('listen_port')" />
              <p v-if="errors.listen_port" class="field-error">{{ errors.listen_port }}</p>
              <p v-else class="field-help">{{ $t('1024–65535。修改后需重启 MoDL 才生效；当前生效：') }}<code>{{ effective?.listen_port }}</code>{{ $t('。若端口被占用，保存时会提示。') }}</p>
            </div>

            <div class="field">
              <div class="field-label">{{ $t('允许的跨域来源（CORS）') }}</div>
              <p class="field-help origins-hint">{{ $t('给 PikPakWeb 这类在不同域名下调用 MoDL JSON-RPC 的前端使用。只填写来源（协议 + 主机 + 端口），不带路径；同源访问无需添加。留空则只允许同源。') }}</p>
              <ul v-if="draft.allowed_origins.length" class="origin-list">
                <li v-for="(o, i) in draft.allowed_origins" :key="o" class="origin-item">
                  <code>{{ o }}</code>
                  <button type="button" class="icon-btn origin-remove" :aria-label="$t('移除来源 {origin}', { origin: o })" :title="$t('移除')" @click="removeOrigin(i)"><AppIcon :path="mdiClose" :size="15" /></button>
                </li>
              </ul>
              <p v-else class="origins-empty">{{ $t('没有任何跨域来源，仅接受同源请求。') }}</p>
              <div class="origin-add">
                <input id="set-origin" v-model="originInput" class="input input--mono" type="url" placeholder="https://pikpak-web-8dq.pages.dev" :aria-invalid="!!errors.allowed_origins" :aria-label="$t('添加跨域来源')" @keydown.enter.prevent="addOrigin" @input="clearErr('allowed_origins')" />
                <button type="button" class="btn btn--sm" @click="addOrigin"><AppIcon :path="mdiPlus" :size="15" /> {{ $t('添加') }}</button>
              </div>
              <p v-if="errors.allowed_origins" class="field-error">{{ errors.allowed_origins }}</p>
              <p v-else class="field-help">{{ $t('示例：') }}<code>https://pikpak-web-8dq.pages.dev</code>{{ $t('。保存后立即生效，无需重启。') }}</p>
            </div>
          </section>
        </div>

        <!-- ── 外观 ── -->
        <div v-else-if="tab === 'appearance'" role="tabpanel" :aria-label="$t('外观设置')">
          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiPaletteOutline" :size="17" /> {{ $t('主题') }}</h2>
              <p class="card-desc">{{ $t('选择后立即生效，只保存在这台设备的浏览器里，不影响其他设备。') }}</p>
            </div>
            <div class="choice-grid choice-grid--3" role="radiogroup" :aria-label="$t('主题')">
              <button
                v-for="opt in themeOptions" :key="opt.id" type="button" role="radio" :aria-checked="ui.themePref === opt.id"
                class="choice-card" :class="{ 'is-active': ui.themePref === opt.id }" @click="setTheme(opt.id)"
              >
                <span class="choice-preview" :class="`preview-${opt.id}`" aria-hidden="true">
                  <span class="pv-side" /><span class="pv-main"><span class="pv-bar" /><span class="pv-bar pv-bar--short" /></span>
                </span>
                <span class="choice-body">
                  <span class="choice-title"><AppIcon :path="opt.icon" :size="16" /> {{ opt.label }}
                    <span v-if="ui.themePref === opt.id" class="choice-check"><AppIcon :path="mdiCheck" :size="12" /></span>
                  </span>
                  <span class="choice-hint">{{ opt.hint }}</span>
                </span>
              </button>
            </div>
          </section>
          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiTranslate" :size="17" /> {{ $t('语言') }}</h2>
              <p class="card-desc">{{ $t('选择界面显示语言；立即生效并只保存在这台设备的浏览器里。') }}</p>
            </div>
            <div class="choice-grid choice-grid--2" role="radiogroup" :aria-label="$t('语言')">
              <button
                v-for="opt in languageOptions" :key="opt.id" type="button" role="radio" :aria-checked="locale === opt.id"
                class="choice-card choice-card--density" :class="{ 'is-active': locale === opt.id }" @click="setLocale(opt.id)"
              >
                <span class="choice-body">
                  <span class="choice-title">{{ opt.label }}
                    <span v-if="locale === opt.id" class="choice-check"><AppIcon :path="mdiCheck" :size="12" /></span>
                  </span>
                  <span class="choice-hint">{{ opt.hint }}</span>
                </span>
              </button>
            </div>
          </section>
          <section class="set-card panel">
            <div class="card-head">
              <h2 class="card-title"><AppIcon :path="mdiTuneVariant" :size="17" /> {{ $t('列表密度') }}</h2>
              <p class="card-desc">{{ $t('只影响任务列表每行的高度，立即生效。') }}</p>
            </div>
            <div class="choice-grid choice-grid--2" role="radiogroup" :aria-label="$t('列表密度')">
              <button
                v-for="opt in densityOptions" :key="opt.id" type="button" role="radio" :aria-checked="ui.density === opt.id"
                class="choice-card choice-card--density" :class="{ 'is-active': ui.density === opt.id }" @click="setDensity(opt.id)"
              >
                <span class="density-preview" :class="`density-${opt.id}`" aria-hidden="true"><span /><span /><span /></span>
                <span class="choice-body">
                  <span class="choice-title">{{ opt.label }}
                    <span v-if="ui.density === opt.id" class="choice-check"><AppIcon :path="mdiCheck" :size="12" /></span>
                  </span>
                  <span class="choice-hint">{{ opt.hint }}</span>
                </span>
              </button>
            </div>
          </section>
        </div>

        <!-- ── 快捷键 ── -->
        <div v-else role="tabpanel" :aria-label="$t('快捷键')">
          <div v-for="group in shortcutGroups" :key="group.title" class="set-card panel shortcut-card">
            <h2 class="card-title shortcut-title">{{ group.title }}</h2>
            <ul class="shortcut-list">
              <li v-for="row in group.rows" :key="row.label" class="shortcut-row">
                <span class="shortcut-keys">
                  <template v-for="(k, i) in row.keys" :key="`${k}-${i}`">
                    <kbd class="key">{{ k }}</kbd><span v-if="i < row.keys.length - 1" class="key-plus">+</span>
                  </template>
                </span>
                <span class="shortcut-label">{{ row.label }}</span>
              </li>
            </ul>
          </div>
          <p class="shortcut-foot">{{ $t('在输入框内打字时，单键快捷键不会触发；') }}<kbd class="key">Ctrl</kbd> + <kbd class="key">A</kbd> {{ $t('在输入框内是选中全部文本。') }}</p>
        </div>

        <!-- 未保存更改条 -->
        <div v-if="dirty && (tab === 'download' || tab === 'network')" class="unsaved-bar" role="region" :aria-label="$t('未保存的更改')">
          <span class="unsaved-dot" aria-hidden="true" />
          <span class="unsaved-text">{{ $t('有未保存的更改') }}</span>
          <span class="unsaved-spacer" />
          <button type="button" class="btn btn--sm" :disabled="settings.saving" @click="discard"><AppIcon :path="mdiUndoVariant" :size="15" /> {{ $t('放弃更改') }}</button>
          <button type="button" class="btn btn--primary btn--sm" :disabled="settings.saving" data-testid="save-settings" @click="save">
            <AppIcon :path="settings.saving ? mdiLoading : mdiCheck" :size="15" :class="{ 'icon-spin': settings.saving }" />
            {{ settings.saving ? $t('保存中…') : $t('保存更改') }}
          </button>
        </div>
      </template>
    </div>
  </div>
</template>

<style scoped lang="scss">
.settings-page { padding-bottom: 26px; }
.settings-page .page-inner { max-width: 880px; }
.tabs { display: flex; align-items: center; gap: 2px; border-bottom: 1px solid var(--border); margin-bottom: 14px; overflow-x: auto; flex: none; }
.tab { position: relative; height: 38px; padding: 0 12px; border: 0; background: transparent; color: var(--text-2); font-size: 13px; font-weight: 500; cursor: pointer; font-family: inherit; white-space: nowrap; border-radius: 5px 5px 0 0; }
.tab:hover { color: var(--text-1); background: var(--hover); }
.tab.is-active { color: var(--primary-strong); font-weight: 600; }
.tab.is-active::after { content: ''; position: absolute; left: 10px; right: 10px; bottom: -1px; height: 2px; border-radius: 2px; background: var(--primary); }
.tab:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.set-card { padding: 15px 18px 17px; margin-bottom: 12px; }
.card-head { margin-bottom: 12px; }
.card-title { display: flex; align-items: center; gap: 6px; margin: 0; font-size: 13.5px; font-weight: 620; color: var(--text-1); letter-spacing: -0.005em; }
.card-title .app-icon { color: var(--text-3); }
.card-desc { margin: 3px 0 0; font-size: 12px; line-height: 1.55; color: var(--text-3); }
.field { min-width: 0; }
.form-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 14px 16px; }
.field--span { grid-column: 1 / -1; }
.field--narrow { max-width: 260px; }
.input.is-invalid { border-color: var(--danger); }
.field-help code, .dirs code { font-size: 11px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 4px; padding: 0 4px; color: var(--text-2); overflow-wrap: anywhere; }
.limit-row { display: flex; align-items: center; justify-content: space-between; gap: 14px; }
.limit-hint { margin-top: 0; }
.limit-input-row { display: flex; align-items: center; gap: 7px; margin-top: 8px; max-width: 220px; }
.limit-input { max-width: 150px; }
.unit { font-size: 11.5px; color: var(--text-3); white-space: nowrap; }
.switch { width: 36px; height: 21px; padding: 2px; border-radius: 99px; border: 1px solid var(--border-strong); background: var(--surface-subtle); cursor: pointer; flex: none; display: inline-flex; align-items: center; transition: background-color 130ms ease, border-color 130ms ease; }
.switch-knob { width: 15px; height: 15px; border-radius: 50%; background: var(--text-3); transition: transform 140ms ease, background-color 130ms ease; }
.switch.is-on { background: var(--primary); border-color: var(--primary); }
.switch.is-on .switch-knob { transform: translateX(15px); background: var(--on-primary); }
.switch:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.dirs-empty { display: flex; align-items: flex-start; gap: 9px; flex-wrap: wrap; padding: 10px 12px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 7px; font-size: 12px; line-height: 1.55; margin-bottom: 12px; }
.dirs-empty > .app-icon { flex: none; margin-top: 2px; }
.dirs-empty strong { font-weight: 600; }
.dirs-empty p { margin: 2px 0 0; }
.dirs-empty > div { flex: 1; min-width: 200px; }
.dirs-empty .btn { background: var(--surface); flex: none; }
.dirs-empty > .dir-actions { flex: none; min-width: 0; }
.dir-actions { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; }
.dir-list { margin-top: 4px; border-top: 1px solid var(--border-subtle); padding-top: 11px; }
.dir-list-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; font-size: 12px; font-weight: 550; color: var(--text-2); margin-bottom: 4px; }
.dirs { list-style: none; margin: 0 0 4px; padding: 0; display: flex; flex-direction: column; gap: 4px; }
.dirs li { display: flex; align-items: center; gap: 6px; font-size: 12px; color: var(--text-2); padding: 4px 0; min-width: 0; }
.dirs li .app-icon { color: var(--text-3); flex: none; }
.dirs li code { font-size: 11.5px; background: transparent; border: 0; padding: 0; color: var(--text-2); overflow-wrap: anywhere; }
.mini-tag { font-size: 10.5px; color: var(--primary-strong); background: var(--primary-tint); border: 1px solid var(--primary-border); border-radius: 99px; padding: 0 6px; line-height: 17px; white-space: nowrap; flex: none; }
.dirs-none { margin: 4px 0; font-size: 12px; color: var(--text-3); }
.origins-hint { margin-bottom: 8px; max-width: 620px; }
.origin-list { list-style: none; margin: 0 0 8px; padding: 0; display: flex; flex-direction: column; gap: 4px; }
.origin-item { display: flex; align-items: center; gap: 6px; padding: 3px 4px 3px 9px; border: 1px solid var(--border-subtle); border-radius: 6px; background: var(--surface-subtle); min-width: 0; }
.origin-item code { flex: 1; min-width: 0; font-size: 11.5px; color: var(--text-2); overflow-wrap: anywhere; }
.origin-remove { width: 26px; height: 26px; color: var(--text-3); }
.origin-remove:hover { color: var(--danger); background: var(--danger-bg); }
.origins-empty { margin: 0 0 8px; font-size: 12px; color: var(--text-3); }
.origin-add { display: flex; align-items: center; gap: 6px; }
.origin-add .input { flex: 1; height: 34px; max-width: 420px; }
.origin-add .btn { height: 34px; }
.form-alert { display: flex; align-items: flex-start; gap: 6px; padding: 8px 10px; margin-bottom: 11px; border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger-text); border-radius: 6px; font-size: 12px; line-height: 1.55; }
.form-alert .app-icon { flex: none; margin-top: 1px; color: var(--danger); }
.form-alert--warn { border-color: var(--warn-border); background: var(--warn-bg); color: var(--warn-text); }
.form-alert--warn .app-icon { color: var(--warning); }

/* 外观 */
.choice-grid { display: grid; gap: 9px; }
.choice-grid--3 { grid-template-columns: repeat(3, minmax(0, 1fr)); }
.choice-grid--2 { grid-template-columns: repeat(2, minmax(0, 1fr)); }
.choice-card { text-align: left; display: flex; flex-direction: column; gap: 8px; padding: 9px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); color: var(--text-1); cursor: pointer; font-family: inherit; transition: border-color 120ms ease, background-color 120ms ease; }
.choice-card:hover { border-color: var(--border-strong); background: var(--surface-subtle); }
.choice-card.is-active { border-color: var(--primary); box-shadow: 0 0 0 2px var(--focus-ring); }
.choice-card:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.choice-preview { display: flex; height: 62px; border-radius: 5px; overflow: hidden; border: 1px solid var(--border); background: #f6f7f8; }
.pv-side { width: 24%; background: #fbfbfc; border-right: 1px solid #e5e8ea; }
.pv-main { flex: 1; padding: 9px 8px; display: flex; flex-direction: column; gap: 7px; }
.pv-bar { height: 7px; border-radius: 3px; background: #dfe4e7; width: 82%; }
.pv-bar--short { width: 54%; }
.preview-dark { background: #0f1114; border-color: #2a3038; }
.preview-dark .pv-side { background: #12151a; border-right-color: #232830; }
.preview-dark .pv-bar { background: #2c343d; }
.preview-system { position: relative; background: #f6f7f8; }
.preview-system::after { content: ''; position: absolute; right: 0; top: 0; bottom: 0; width: 46%; background: #0f1114; opacity: 0.92; }
.choice-body { display: flex; flex-direction: column; gap: 2px; padding: 0 2px 2px; min-width: 0; }
.choice-title { display: flex; align-items: center; gap: 5px; font-size: 12.5px; font-weight: 600; color: var(--text-1); }
.choice-title .app-icon { color: var(--text-2); }
.choice-check { width: 16px; height: 16px; border-radius: 50%; background: var(--primary); color: var(--on-primary); display: inline-flex; align-items: center; justify-content: center; margin-left: auto; flex: none; }
.choice-hint { font-size: 11px; line-height: 1.45; color: var(--text-3); }
.choice-card--density { flex-direction: row; align-items: center; gap: 12px; padding: 11px; }
.density-preview { width: 70px; height: 50px; flex: none; border: 1px solid var(--border); border-radius: 5px; background: var(--surface-subtle); display: flex; flex-direction: column; justify-content: center; gap: 4px; padding: 0 7px; }
.density-preview span { display: block; height: 5px; border-radius: 2px; background: var(--border-strong); opacity: 0.65; }
.density-comfortable span:nth-child(1), .density-comfortable span:nth-child(3) { margin-bottom: 6px; }
.density-compact { gap: 2px; }
.density-compact span { height: 4px; }
.alloc-head { display: flex; align-items: baseline; justify-content: space-between; gap: 8px 12px; flex-wrap: wrap; }
.alloc-head .field-label { margin-bottom: 5px; }
.alloc-effective { font-size: 11.5px; color: var(--text-3); white-space: nowrap; }
.alloc-effective b { color: var(--text-2); font-weight: 600; }
.alloc-grid { margin-top: 1px; }
.choice-card--alloc { gap: 0; padding: 10px 12px; }
.choice-card--alloc .choice-body { gap: 3px; padding: 0; }
.choice-card--alloc .choice-hint { font-size: 11.5px; line-height: 1.55; }

/* 快捷键 */
.shortcut-card { padding-bottom: 8px; }
.shortcut-title { margin-bottom: 6px; }
.shortcut-list { list-style: none; margin: 0; padding: 0; }
.shortcut-row { display: flex; align-items: center; gap: 12px; padding: 7px 0; border-top: 1px solid var(--border-subtle); font-size: 12.5px; }
.shortcut-keys { display: flex; align-items: center; gap: 3px; width: 122px; flex: none; flex-wrap: wrap; }
.key { display: inline-flex; align-items: center; justify-content: center; min-width: 22px; height: 22px; padding: 0 6px; border: 1px solid var(--border); border-bottom-width: 2px; border-radius: 4px; background: var(--surface-subtle); font-family: var(--font-mono); font-size: 10.5px; color: var(--text-2); white-space: nowrap; }
.key-plus { font-size: 10.5px; color: var(--text-3); }
.shortcut-label { color: var(--text-2); min-width: 0; line-height: 1.5; }
.shortcut-foot { margin: 4px 2px 0; font-size: 11.5px; line-height: 1.7; color: var(--text-3); }

/* 未保存条 */
.unsaved-bar { position: sticky; bottom: 0; z-index: 6; display: flex; align-items: center; gap: 7px; flex-wrap: wrap; margin-top: 4px; padding: 8px 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); box-shadow: 0 -4px 20px rgba(15, 25, 35, 0.09), 0 1px 2px rgba(15, 25, 35, 0.05); }
.unsaved-dot { width: 7px; height: 7px; border-radius: 50%; background: var(--warning); flex: none; }
.unsaved-text { font-size: 12.5px; font-weight: 550; color: var(--text-1); }
.unsaved-spacer { flex: 1; }

/* 加载/错误 */
.set-skeleton { display: flex; flex-direction: column; gap: 12px; }
.sk-card { height: 132px; border-radius: 8px; background: var(--skeleton); animation: sk-pulse 1.5s ease-in-out infinite; }
@keyframes sk-pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.5; } }
.state-card { display: flex; flex-direction: column; align-items: center; text-align: center; gap: 6px; padding: 44px 20px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); }
.state-icon { width: 42px; height: 42px; border-radius: 50%; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); color: var(--text-3); }
.state-icon--danger { background: var(--danger-bg); color: var(--danger); }
.state-card h2 { margin: 2px 0 0; font-size: 14px; font-weight: 600; }
.state-card p { margin: 0 0 6px; font-size: 12.5px; color: var(--text-3); }

@media (max-width: 720px) {
  .form-grid { grid-template-columns: 1fr; gap: 13px; }
  .choice-grid--3 { grid-template-columns: 1fr; }
  .choice-card { flex-direction: row; align-items: center; gap: 10px; }
  .choice-preview { width: 104px; height: 54px; flex: none; }
  .choice-body { flex: 1; }
  .choice-card--density { flex-direction: row; }
  .shortcut-row { align-items: flex-start; }
  .shortcut-keys { width: 98px; padding-top: 1px; }
  .unsaved-bar { position: fixed; left: 10px; right: 10px; bottom: calc(64px + env(safe-area-inset-bottom)); box-shadow: 0 -4px 24px rgba(15, 25, 35, 0.16); }
  .settings-page.has-unsaved { padding-bottom: 80px; }
}
@media (max-width: 480px) {
  .choice-grid--2 { grid-template-columns: 1fr; }
  .origin-add { flex-wrap: wrap; }
  .origin-add .input { max-width: none; flex-basis: 100%; }
}
</style>
