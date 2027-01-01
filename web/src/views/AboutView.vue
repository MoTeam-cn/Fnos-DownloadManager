<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onMounted, ref } from 'vue';
import { useRouter } from 'vue-router';
import { VDialog } from 'vuetify/components';
import {
  mdiAlertOutline, mdiCheck, mdiContentCopy, mdiDownloadOutline, mdiGithub, mdiHistory, mdiInformationOutline, mdiLoading, mdiStethoscope,
  mdiRefresh, mdiRestart, mdiShieldCheckOutline, mdiTrashCanOutline, mdiTuneVariant,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import BrandLogo from '@/components/BrandLogo.vue';
import { useAuthStore } from '@/stores/auth';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useTokensStore } from '@/stores/tokens';
import { useUiStore } from '@/stores/ui';
import { getApi } from '@/services';
import { checkForUpdate, releaseDownloadsForArch, type UpdateCheckResult } from '@/services/update';
import { CHANGELOG_ENTRIES } from '@/services/changelog';
import { errorMessage } from '@/utils/errors';
import { formatBytes, formatSmartDateTime, formatUptime } from '@/utils/format';
import { copyText } from '@/utils/clipboard';
import type { DemoScenario, SystemInfo } from '@/types/api';

const router = useRouter();
const auth = useAuthStore();
const tasks = useTasksStore();
const settings = useSettingsStore();
const tokens = useTokensStore();
const ui = useUiStore();

const api = getApi();
const isMock = computed(() => api.kind === 'mock');
const system = ref<SystemInfo | null>(null);
const loading = ref(false);
const loadError = ref('');
const updateChecking = ref(false);
const updateResult = ref<UpdateCheckResult | null>(null);
const changelogEntries = CHANGELOG_ENTRIES;
const updateDownloads = computed(() => releaseDownloadsForArch(
  updateResult.value?.latest ?? null,
  system.value?.build?.arch ?? system.value?.build?.target ?? '',
));

async function loadSystem(): Promise<void> {
  loading.value = true;
  loadError.value = '';
  try {
    system.value = await getApi().getSystem();
  } catch (e) {
    loadError.value = errorMessage(e, tr('无法读取系统信息，请稍后重试。'));
  } finally {
    loading.value = false;
  }
}

async function checkUpdate(force = false): Promise<void> {
  if (updateChecking.value) return;
  updateChecking.value = true;
  try {
    const sys = system.value ?? await getApi().getSystem();
    system.value = sys;
    updateResult.value = await checkForUpdate(sys.version, sys.build?.sha ?? '', force);
  } catch (e) {
    updateResult.value = {
      status: 'error', currentVersion: system.value?.version ?? '', currentSha: system.value?.build?.sha ?? '',
      latest: null, checkedAt: new Date().toISOString(), message: errorMessage(e, tr('检查更新失败，请稍后重试。')),
    };
  } finally {
    updateChecking.value = false;
  }
}

const version = computed(() => system.value?.version ?? '0.8.3');
const buildSha = computed(() => system.value?.build?.sha ?? '');
const buildShort = computed(() => (buildSha.value ? buildSha.value.slice(0, 12) : '—'));
const buildDate = computed(() => (system.value?.build?.date ? formatSmartDateTime(system.value.build.date) : '—'));
const engineLabel = computed(() => {
  const e = system.value?.engine;
  if (!e) return '—';
  return `${e.name} ${e.version ?? ''}`.trim();
});
const engineOk = computed(() => !!system.value?.engine?.available);
const engineStateLabel = computed(() => {
  const e = system.value?.engine;
  if (!e) return tr('未知');
  if (e.available) return tr('运行中');
  if (e.status === 'restarting' || e.restarting) return tr('重启中');
  if (e.status === 'not_configured') return tr('未配置');
  return tr('不可用');
});

// ── 诊断导出 ────────────────────────────────────────────────────────────────
function buildDiagnostics(): Record<string, unknown> {
  return {
    generatedAt: new Date().toISOString(),
    app: 'MoDL',
    version: version.value,
    build: system.value?.build ?? null,
    engine: system.value?.engine ?? null,
    startedAt: system.value?.started_at ?? null,
    uptimeSeconds: system.value?.uptime_seconds ?? null,
    apiMode: getApi().kind,
    browser: typeof navigator !== 'undefined' ? navigator.userAgent : null,
    locale: typeof navigator !== 'undefined' ? navigator.language : null,
    viewport: typeof window !== 'undefined' ? `${window.innerWidth}x${window.innerHeight}` : null,
    scene: ui.demoScenario,
    connection: tasks.connection,
    tasks: { total: tasks.tasks.length, counts: tasks.counts, engineBlocked: tasks.engineBlocked },
    settingsSummary: settings.settings
      ? {
          default_dir: settings.settings.default_dir,
          max_concurrent: settings.settings.max_concurrent,
          global_download_limit: settings.settings.global_download_limit,
          split: settings.settings.split,
          max_connection_per_server: settings.settings.max_connection_per_server,
          file_allocation: settings.settings.file_allocation,
          listen_port: settings.settings.listen_port,
          allowed_origins_count: settings.settings.allowed_origins.length,
          authorized_dirs_count: settings.authorizedDirs.length,
        }
      : null,
    credentialsSummary: { total: tokens.tokens.length, active: tokens.tokens.filter((t) => !t.disabled).length },
  };
}

function stamp(): string {
  const d = new Date();
  const p = (n: number): string => String(n).padStart(2, '0');
  return `${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}`;
}

function exportDiagnostics(): void {
  const text = JSON.stringify(buildDiagnostics(), null, 2);
  const blob = new Blob([text], { type: 'application/json;charset=utf-8' });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = `modl-diagnostics-${stamp()}.json`;
  document.body.appendChild(a);
  a.click();
  a.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1500);
  ui.pushToast(tr('诊断信息已导出（不含凭据与密码）'), { tone: 'success' });
}

async function copyDiagnostics(): Promise<void> {
  const ok = await copyText(JSON.stringify(buildDiagnostics(), null, 2));
  ui.pushToast(ok ? tr('已复制诊断信息（不含凭据与密码）') : tr('复制失败，请改用导出文件。'), { tone: ok ? 'success' : 'error' });
}

function openDiagnosticsCenter(): void {
  window.dispatchEvent(new Event('modl:open-diagnostics'));
}

// ── 原型演示 ────────────────────────────────────────────────────────────────
const SCENARIOS = computed<{ id: DemoScenario; label: string; hint: string }[]>(() => [
  { id: 'normal', label: tr('正常'), hint: tr('引擎运行中，任务正常推进') },
  { id: 'disconnected', label: tr('连接断开'), hint: tr('SSE 断开 → 自动重连（前两次故意失败），演示「正在重连…」') },
  { id: 'engine_restarting', label: tr('引擎重启中'), hint: tr('20 秒后自动恢复；期间暂停/新建/重试被禁用') },
  { id: 'engine_failed', label: tr('引擎不可用'), hint: tr('需要点「重试引擎」才恢复') },
  { id: 'no_dirs', label: tr('无授权目录'), hint: tr('列表提示先到 fnOS 授权目录；新建任务被禁用') },
]);
const scenario = ref<DemoScenario>(ui.demoScenario);
const scenarioBusy = ref(false);

async function applyScenario(): Promise<void> {
  if (scenarioBusy.value || scenario.value === ui.demoScenario) return;
  scenarioBusy.value = true;
  try {
    await tasks.setDemoScenario(scenario.value);
    ui.pushToast(tr('已切换到「{name}」场景', { name: SCENARIOS.value.find((s) => s.id === scenario.value)?.label ?? scenario.value }), { tone: 'success' });
    if (scenario.value === 'disconnected') void router.push('/downloads');
  } catch (e) {
    ui.pushToast(errorMessage(e, tr('切换场景失败。')), { tone: 'error' });
  } finally {
    scenarioBusy.value = false;
  }
}

async function simulateLoadFailure(): Promise<void> {
  await tasks.simulateLoadFailure();
  await router.push('/downloads');
}

interface PendingAction { title: string; body: string; confirm: string; danger?: boolean; run: () => Promise<void>; }
const pending = ref<PendingAction | null>(null);
const pendingOpen = computed({ get: () => !!pending.value, set: (v: boolean) => { if (!v && !actionBusy.value) pending.value = null; } });
const actionBusy = ref(false);
const actionError = ref('');

function ask(action: PendingAction): void { actionError.value = ''; actionBusy.value = false; pending.value = action; }

async function runPending(): Promise<void> {
  const a = pending.value;
  if (!a || actionBusy.value) return;
  actionBusy.value = true;
  actionError.value = '';
  try {
    await a.run();
    pending.value = null;
  } catch (e) {
    actionError.value = errorMessage(e, tr('操作失败，请稍后重试。'));
  } finally {
    actionBusy.value = false;
  }
}

function askClearTasks(): void {
  ask({
    title: tr('清空所有任务？'),
    body: tr('将删除 mock 中的全部任务与记录（只影响原型演示数据）。应用内的设置与 RPC 凭据不受影响。'),
    confirm: tr('清空演示任务'), danger: true,
    run: async () => {
      await api.dev?.clearTasks();
      await tasks.hardReload();
      ui.pushToast(tr('已清空演示任务'), { tone: 'success' });
    },
  });
}

function askRestoreSeed(): void {
  ask({
    title: tr('恢复初始演示数据？'),
    body: tr('会重置任务、设置、RPC 凭据与活动日志到初始演示状态。你当前修改的设置与凭据会丢失。'),
    confirm: tr('恢复初始数据'), danger: true,
    run: async () => {
      await api.dev?.restoreSeed();
      ui.setDemoScenario('normal');
      scenario.value = 'normal';
      await tasks.hardReload();
      await settings.load(true);
      await tokens.load(true);
      ui.pushToast(tr('已恢复初始演示数据'), { tone: 'success' });
    },
  });
}

function askResetSetup(): void {
  ask({
    title: tr('重置为首次安装？'),
    body: tr('将清空 mock 中的管理员、登录会话与初始化状态，并回到创建管理员密码的初始向导。所有演示任务、设置与凭据都会被重置。'),
    confirm: tr('重置并进入初始化'), danger: true,
    run: async () => {
      await auth.resetPrototype();
      await router.push('/setup');
    },
  });
}

function askLogout(): void {
  ask({
    title: tr('退出登录？'),
    body: tr('将结束当前管理端会话并回到登录页。原型环境下，退出后任意 4 位以上密码可重新登录。'),
    confirm: tr('退出登录'),
    run: async () => {
      await auth.logout();
      await router.push('/login');
    },
  });
}

onMounted(() => {
  void loadSystem().then(() => checkUpdate());
  if (!settings.loaded) void settings.load();
});
</script>

<template>
  <div class="page about-page">
    <div class="page-inner">
      <header class="page-head">
        <div>
          <h1 class="page-title">{{ $t('关于') }}</h1>
          <p class="page-desc">{{ $t('MoDL 是一个为 fnOS 设计的自托管下载管理器：单端口 WebUI + 完整的 aria2 JSON-RPC，按凭据 scope 与目录白名单分权。') }}</p>
        </div>
        <button type="button" class="btn btn--sm" :disabled="loading" @click="loadSystem"><AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': loading }" /> {{ $t('刷新') }}</button>
      </header>

      <!-- 品牌 / 版本 -->
      <section class="hero-card panel">
        <div class="brand-mark" aria-hidden="true">
          <BrandLogo :size="40" />
        </div>
        <div class="hero-main">
          <div class="hero-title-row"><h2 class="hero-name">MoDL</h2><span class="hero-version">v{{ version }}</span><span class="hero-tag">{{ $t('原型') }}</span></div>
          <p class="hero-sub">{{ $t('飞牛 fnOS 下载器 · Vue 3 + TypeScript + Vuetify 3 · S0.5 前端原型') }}</p>
          <div class="hero-chips">
            <span class="stat-chip"><span class="chip-dot" :class="{ 'is-ok': engineOk, 'is-bad': !engineOk && !!system }" /> {{ $t('引擎：{engine} · {state}', { engine: engineLabel, state: engineStateLabel }) }}</span>
            <span class="stat-chip">{{ $t('运行时长：{uptime}', { uptime: system ? formatUptime(system.uptime_seconds) : '—' }) }}</span>
            <span class="stat-chip">{{ $t('数据源：{source}', { source: isMock ? $t('本地 Mock（原型演示）') : $t('真实 HTTP API') }) }}</span>
          </div>
        </div>
      </section>

      <div v-if="loadError" class="inline-alert" role="alert"><AppIcon :path="mdiAlertOutline" :size="16" /><span>{{ loadError }}</span><button type="button" class="link-btn" @click="loadSystem">{{ $t('重试') }}</button></div>

      <!-- 检查更新 -->
      <section class="info-card panel update-card" aria-live="polite">
        <div class="update-head">
          <div>
            <h2 class="card-title"><AppIcon :path="mdiDownloadOutline" :size="17" /> {{ $t('检查更新') }}</h2>
            <p class="card-desc">{{ $t('通过 GitHub API 查看最新 Release；只做检查，不会自动下载或安装。') }}</p>
          </div>
          <button type="button" class="btn btn--sm" data-testid="check-update" :disabled="updateChecking" @click="checkUpdate(true)">
            <AppIcon :path="updateChecking ? mdiLoading : mdiRefresh" :size="15" :class="{ 'icon-spin': updateChecking }" /> {{ updateChecking ? $t('正在检查…') : $t('检查更新') }}
          </button>
        </div>
        <template v-if="updateResult">
        <div class="update-body">
          <template v-if="updateResult.status === 'available'">
            <span class="update-badge is-available">{{ $t('发现新版本') }}</span>
            <span class="update-text">{{ $t('最新版本') }} <strong>{{ updateResult.latest?.tag }}</strong>{{ $t('，当前 v{current}（构建 {build}）。', { current: updateResult.currentVersion, build: buildShort }) }}</span>
            <a v-if="updateResult.latest?.htmlUrl" class="ext-link update-link" :href="updateResult.latest.htmlUrl" target="_blank" rel="noopener noreferrer">{{ $t('查看 Release 与下载 ↗') }}</a>
          </template>
          <template v-else-if="updateResult.status === 'latest'">
            <span class="update-badge is-latest"><AppIcon :path="mdiCheck" :size="13" /> {{ $t('已是最新') }}</span>
            <span class="update-text">{{ $t('当前 v{current}（构建 {build}）对应最新 Release', { current: updateResult.currentVersion, build: buildShort }) }} <strong>{{ updateResult.latest?.tag }}</strong>{{ $t('。') }}</span>
            <a v-if="updateResult.latest?.htmlUrl" class="ext-link update-link" :href="updateResult.latest.htmlUrl" target="_blank" rel="noopener noreferrer">{{ $t('查看 Release ↗') }}</a>
          </template>
          <template v-else-if="updateResult.status === 'ahead'">
            <span class="update-badge is-ahead">{{ $t('开发版') }}</span>
            <span class="update-text">{{ updateResult.message }}</span>
            <a v-if="updateResult.latest?.htmlUrl" class="ext-link update-link" :href="updateResult.latest.htmlUrl" target="_blank" rel="noopener noreferrer">{{ $t('查看 Release ↗') }}</a>
          </template>
          <template v-else>
            <span class="update-badge is-error">{{ updateResult.status === 'no_release' ? $t('尚无 Release') : $t('检查失败') }}</span>
            <span class="update-text">{{ updateResult.message }}</span>
            <button v-if="updateResult.status === 'error'" type="button" class="link-btn" @click="checkUpdate(true)">{{ $t('重试') }}</button>
          </template>
        </div>
        <div v-if="updateResult?.latest && updateDownloads?.fpk" class="update-downloads">
          <span class="update-download-label">{{ $t('{arch} 安装包', { arch: updateDownloads.arch === 'aarch64' ? 'ARM64' : 'x86_64' }) }}</span>
          <a class="btn btn--sm btn--primary" :href="updateDownloads.fpk.downloadUrl" target="_blank" rel="noopener noreferrer"><AppIcon :path="mdiDownloadOutline" :size="15" /> {{ $t('下载 FPK') }}</a>
          <a v-if="updateDownloads.sha256" class="ext-link update-link" :href="updateDownloads.sha256.downloadUrl" target="_blank" rel="noopener noreferrer">SHA256</a>
          <a v-if="updateDownloads.checksums" class="ext-link update-link" :href="updateDownloads.checksums.downloadUrl" target="_blank" rel="noopener noreferrer">SHA256SUMS.txt</a>
        </div>
        </template>
        <p v-else-if="updateChecking" class="update-meta">{{ $t('正在通过 GitHub API 检查最新版本…') }}</p>
        <p v-else class="update-meta">{{ $t('尚未检查。') }}</p>
        <p class="update-meta">{{ $t('当前版本 v{version} · 构建 {build}', { version, build: buildShort }) }}<template v-if="updateResult">{{ $t(' · 上次检查 {time}', { time: formatSmartDateTime(updateResult.checkedAt) }) }}</template></p>
      </section>

      <!-- 更新日志 -->
      <section v-if="changelogEntries.length" class="info-card panel changelog-card">
        <div class="changelog-head">
          <h2 class="card-title"><AppIcon :path="mdiHistory" :size="17" /> {{ $t('更新日志') }}</h2>
          <span class="changelog-hint">{{ $t('最近 {n} 个版本', { n: changelogEntries.length }) }}</span>
        </div>
        <div v-for="entry in changelogEntries" :key="entry.version" class="changelog-entry">
          <div class="changelog-version-line">
            <strong>v{{ entry.version }}</strong>
            <span v-if="entry.date" class="changelog-date">{{ entry.date }}</span>
            <span v-if="entry.version === version" class="changelog-current">{{ $t('当前') }}</span>
          </div>
          <div v-for="section in entry.sections" :key="entry.version + section.title" class="changelog-section">
            <div class="changelog-section-title">{{ section.title }}</div>
            <ul class="changelog-list">
              <li v-for="(item, idx) in section.items" :key="idx">{{ item }}</li>
            </ul>
          </div>
        </div>
      </section>

      <!-- 系统信息 -->
      <section class="info-card panel">
        <h2 class="card-title">{{ $t('系统信息') }}</h2>
        <dl class="kv-grid">
          <div class="kv"><dt>{{ $t('版本') }}</dt><dd>v{{ version }}</dd></div>
          <div class="kv"><dt>{{ $t('构建') }}</dt><dd :title="buildSha || undefined">{{ buildShort }}<template v-if="system?.build?.profile"> · {{ system.build.profile }}</template></dd></div>
          <div class="kv"><dt>{{ $t('构建时间') }}</dt><dd :title="system?.build?.date || undefined">{{ buildDate }}</dd></div>
          <div class="kv"><dt>{{ $t('引擎') }}</dt><dd>{{ system?.engine ? `${system.engine.name} ${system.engine.version ?? ''}` : '—' }}<span v-if="system && !engineOk" class="kv-danger">{{ $t('（{state}）', { state: engineStateLabel }) }}</span></dd></div>
          <div class="kv"><dt>{{ $t('累计运行') }}</dt><dd>{{ system ? formatUptime(system.uptime_seconds) : '—' }}</dd></div>
          <div class="kv"><dt>{{ $t('启动时间') }}</dt><dd :title="system?.started_at || undefined">{{ system ? formatSmartDateTime(system.started_at) : '—' }}</dd></div>
          <div class="kv"><dt>{{ $t('监听端口') }}</dt><dd>{{ settings.effective?.listen_port ?? '—' }} <span class="kv-muted">{{ $t('· 单端口 WebUI / API / RPC') }}</span></dd></div>
          <div class="kv"><dt>{{ $t('任务统计') }}</dt><dd>{{ $t('{downloads} 个活动 · {completed} 已完成 · {failed} 失败 · 共 {size}', { downloads: tasks.counts.downloads, completed: tasks.counts.completed, failed: tasks.counts.failed, size: formatBytes(tasks.tasks.reduce((s, t) => s + (t.totalBytes || 0), 0)) }) }}</dd></div>
        </dl>
      </section>

      <!-- 许可证与链接 -->
      <section class="info-card panel">
        <h2 class="card-title"><AppIcon :path="mdiShieldCheckOutline" :size="17" /> {{ $t('开源许可') }}</h2>
        <p class="license-text">{{ $t('MoDL 以') }} <strong>GPL-2.0-only</strong>{{ $t('（GNU General Public License v2.0）许可证开源。你可以在许可证条款下使用、修改与分发本软件；本软件不提供任何担保。') }}</p>
        <div class="link-row">
          <a class="ext-link" href="https://github.com/MoTeam-cn/Fnos-DownloadManager" target="_blank" rel="noopener noreferrer"><AppIcon :path="mdiGithub" :size="17" /> github.com/MoTeam-cn/Fnos-DownloadManager</a>
          <a class="ext-link" href="https://www.gnu.org/licenses/old-licenses/gpl-2.0.html" target="_blank" rel="noopener noreferrer">{{ $t('GPL-2.0 许可证全文 ↗') }}</a>
        </div>
        <div class="license-third">
          <p class="license-text"><strong>{{ $t('随附组件：Aria2 Next 3.1.5') }}</strong> {{ $t('— MoDL 内置的下载引擎（sidecar），以') }} <strong>GPL-2.0</strong> {{ $t('许可发布，版权归 Aria2 Next 作者所有。对应版本的源码：') }}</p>
          <div class="link-row">
            <a class="ext-link" href="https://github.com/AnInsomniacy/aria2-next/tree/v3.1.5" target="_blank" rel="noopener noreferrer">{{ $t('AnInsomniacy/aria2-next · v3.1.5 源码 ↗') }}</a>
          </div>
        </div>
      </section>

      <!-- 诊断 -->
      <section class="info-card panel">
        <h2 class="card-title"><AppIcon :path="mdiDownloadOutline" :size="17" /> {{ $t('诊断信息') }}</h2>
        <p class="card-desc">{{ $t('导出版本、构建、引擎、运行状态、任务统计与设置摘要，便于反馈问题。不包含密码、refresh token 或任何 RPC 凭据明文。') }}</p>
        <div class="diag-actions">
          <button type="button" class="btn btn--primary" data-testid="export-diagnostics" @click="openDiagnosticsCenter"><AppIcon :path="mdiStethoscope" :size="16" /> {{ $t('打开诊断中心') }}</button>
          <button type="button" class="btn" @click="copyDiagnostics"><AppIcon :path="mdiContentCopy" :size="16" /> {{ $t('复制诊断信息') }}</button>
          <span class="diag-meta">v{{ version }} · {{ buildShort }} · {{ isMock ? 'mock' : 'http' }}</span>
        </div>
      </section>

      <!-- 原型演示（仅 mock） -->
      <section v-if="isMock" class="info-card panel demo-card">
        <div class="demo-head">
          <div>
            <h2 class="card-title"><AppIcon :path="mdiTuneVariant" :size="17" /> {{ $t('原型演示工具') }}</h2>
            <p class="card-desc">{{ $t('仅开发用的内置 mock 环境显示。用来检查连接断开、引擎重启、加载失败等各类状态。') }}</p>
          </div>
          <span class="demo-badge">{{ $t('仅 Mock') }}</span>
        </div>

        <div class="demo-block">
          <div class="demo-label">{{ $t('演示场景') }}</div>
          <div class="demo-row">
            <select v-model="scenario" class="select demo-select" :aria-label="$t('演示场景')">
              <option v-for="s in SCENARIOS" :key="s.id" :value="s.id">{{ s.label }} — {{ s.hint }}</option>
            </select>
            <button type="button" class="btn btn--primary btn--sm" :disabled="scenarioBusy || scenario === ui.demoScenario" @click="applyScenario">
              <AppIcon :path="scenarioBusy ? mdiLoading : mdiCheck" :size="15" :class="{ 'icon-spin': scenarioBusy }" /> {{ $t('应用场景') }}
            </button>
          </div>
          <p class="demo-note">{{ $t('当前场景：') }}<code>{{ ui.demoScenario }}</code>{{ $t('。切换「连接断开」后会跳到下载页，可看到顶部「正在重连…」横幅与自动重试；点「立即重连」可立刻恢复。切回「正常」也可恢复。') }}</p>
        </div>

        <div class="demo-block">
          <div class="demo-label">{{ $t('状态与错误') }}</div>
          <div class="demo-buttons">
            <button type="button" class="btn btn--sm" @click="simulateLoadFailure"><AppIcon :path="mdiAlertOutline" :size="15" /> {{ $t('模拟任务列表加载失败') }}</button>
            <button type="button" class="btn btn--sm" @click="askClearTasks"><AppIcon :path="mdiTrashCanOutline" :size="15" /> {{ $t('清空所有任务') }}</button>
            <button type="button" class="btn btn--sm" @click="askRestoreSeed"><AppIcon :path="mdiRestart" :size="15" /> {{ $t('恢复初始演示数据') }}</button>
          </div>
        </div>

        <div class="demo-block">
          <div class="demo-label">{{ $t('安装与登录') }}</div>
          <div class="demo-buttons">
            <button type="button" class="btn btn--sm" @click="askLogout"><AppIcon :path="mdiRefresh" :size="15" /> {{ $t('退出登录 / 体验登录页') }}</button>
            <button type="button" class="btn btn--sm btn--danger-outline" @click="askResetSetup"><AppIcon :path="mdiRestart" :size="15" /> {{ $t('重置为首次安装') }}</button>
          </div>
          <p class="demo-note">{{ $t('重置为首次安装会回到创建管理员密码的向导；之后用新密码登录，演示数据重新生成。') }}</p>
        </div>
      </section>

      <p class="about-foot">{{ $t('MoDL · S0.5 前端原型 · 界面中的任务、速度与凭据均为 mock 数据') }}</p>
    </div>

    <!-- 确认弹窗 -->
    <VDialog v-model="pendingOpen" width="480" max-width="calc(100vw - 24px)" :persistent="actionBusy" content-class="app-dialog-overlay">
      <div v-if="pending" class="dialog-card about-confirm" role="alertdialog" aria-labelledby="about-confirm-title">
        <header class="dialog-head">
          <span class="dialog-symbol" :class="{ 'is-danger': pending.danger }"><AppIcon :path="pending.danger ? mdiAlertOutline : mdiInformationOutline" :size="20" /></span>
          <div class="dialog-head-text">
            <h2 id="about-confirm-title" class="dialog-title">{{ pending.title }}</h2>
            <p class="dialog-sub">{{ $t('原型演示数据') }}</p>
          </div>
          <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="actionBusy" @click="pendingOpen = false"><AppIcon :path="mdiRefresh" :size="0" /></button>
        </header>
        <div class="dialog-body"><p class="confirm-body">{{ pending.body }}</p><p v-if="actionError" class="confirm-error" role="alert">{{ actionError }}</p></div>
        <footer class="dialog-foot">
          <button type="button" class="btn" :disabled="actionBusy" @click="pendingOpen = false">{{ $t('取消') }}</button>
          <button type="button" class="btn" :class="pending.danger ? 'btn--danger' : 'btn--primary'" :disabled="actionBusy" @click="runPending">
            <AppIcon v-if="actionBusy" :path="mdiLoading" :size="16" class="icon-spin" /> {{ actionBusy ? $t('正在处理…') : pending.confirm }}
          </button>
        </footer>
      </div>
    </VDialog>
  </div>
</template>

<style scoped lang="scss">
.about-page .page-inner { max-width: 880px; }
.hero-card { display: flex; gap: 14px; padding: 18px 20px; margin-bottom: 12px; }
.brand-mark { color: var(--primary); flex: none; margin-top: 2px; }
.hero-main { min-width: 0; }
.hero-title-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; }
.hero-name { margin: 0; font-size: 20px; line-height: 26px; font-weight: 680; letter-spacing: -0.02em; }
.hero-version { font-family: var(--font-mono); font-size: 11.5px; color: var(--text-2); background: var(--surface-subtle); border: 1px solid var(--border-subtle); padding: 1px 5px; border-radius: 4px; }
.hero-tag { font-size: 10.5px; color: var(--primary-strong); background: var(--primary-tint); border: 1px solid var(--primary-border); border-radius: 99px; padding: 1px 7px; }
.hero-sub { margin: 4px 0 8px; font-size: 12.5px; line-height: 1.55; color: var(--text-2); }
.hero-chips { display: flex; flex-wrap: wrap; gap: 5px; }
.stat-chip { display: inline-flex; align-items: center; gap: 4px; height: 24px; padding: 0 8px; border: 1px solid var(--border-subtle); border-radius: 5px; background: var(--surface-subtle); font-size: 11.5px; color: var(--text-2); white-space: nowrap; }
.chip-dot { width: 6px; height: 6px; border-radius: 50%; background: var(--text-3); }
.chip-dot.is-ok { background: var(--success); }
.chip-dot.is-bad { background: var(--danger); }
.inline-alert { display: flex; align-items: center; gap: 6px; padding: 8px 11px; margin-bottom: 12px; border: 1px solid var(--danger-border); background: var(--danger-bg); border-radius: 7px; color: var(--danger-text); font-size: 12px; }
.inline-alert .app-icon { flex: none; }
.info-card { padding: 15px 18px 16px; margin-bottom: 12px; }
.card-title { display: flex; align-items: center; gap: 6px; margin: 0 0 9px; font-size: 13.5px; font-weight: 620; color: var(--text-1); }
.card-title .app-icon { color: var(--text-3); }
.card-desc { margin: -3px 0 9px; font-size: 12px; line-height: 1.6; color: var(--text-3); max-width: 620px; }
.kv-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 0 24px; margin: 0; }
.kv { display: grid; grid-template-columns: 78px minmax(0, 1fr); gap: 8px; padding: 7px 0; border-top: 1px solid var(--border-subtle); font-size: 12.5px; line-height: 1.55; align-items: baseline; }
.kv dt { color: var(--text-3); }
.kv dd { margin: 0; color: var(--text-2); font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
.kv-muted { color: var(--text-3); font-size: 11px; }
.kv-danger { color: var(--danger); }
.license-text { margin: 0 0 9px; font-size: 12.5px; line-height: 1.7; color: var(--text-2); }
.license-text strong { font-weight: 600; color: var(--text-1); }
.license-third { margin-top: 11px; padding-top: 10px; border-top: 1px solid var(--border-subtle); }
.license-third .license-text { margin-bottom: 7px; }
.link-row { display: flex; align-items: center; gap: 14px; flex-wrap: wrap; }
.ext-link { display: inline-flex; align-items: center; gap: 5px; font-size: 12.5px; font-weight: 550; color: var(--primary-strong); text-decoration: none; border-radius: 4px; }
.ext-link:hover { text-decoration: underline; text-underline-offset: 2px; }
.ext-link:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.diag-actions { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; }
.diag-actions .btn { height: 32px; font-size: 12px; }
.diag-meta { font-family: var(--font-mono); font-size: 10.5px; color: var(--text-3); margin-left: 4px; }
.update-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 12px; flex-wrap: wrap; }
.update-head .card-desc { margin-bottom: 0; }
.update-head .btn { flex: none; height: 32px; font-size: 12px; }
.update-body { display: flex; align-items: center; flex-wrap: wrap; gap: 7px 9px; margin-top: 10px; font-size: 12.5px; line-height: 1.6; }
.update-text { color: var(--text-2); }
.update-text strong { color: var(--text-1); font-weight: 600; }
.update-badge { display: inline-flex; align-items: center; gap: 3px; height: 22px; padding: 0 7px; border: 1px solid var(--border-subtle); border-radius: 99px; font-size: 11px; font-weight: 600; white-space: nowrap; }
.update-badge.is-available { color: var(--primary-strong); background: var(--primary-tint); border-color: var(--primary-border); }
.update-badge.is-latest { color: var(--success-text); background: var(--success-bg); border-color: var(--success-border); }
.update-badge.is-ahead { color: var(--warn-text); background: var(--warn-bg); border-color: var(--warn-border); }
.update-badge.is-error { color: var(--danger-text); background: var(--danger-bg); border-color: var(--danger-border); }
.update-link { font-size: 12px; }
.update-meta { margin: 8px 0 0; font-size: 11px; line-height: 1.6; color: var(--text-3); font-variant-numeric: tabular-nums; }
.update-body + .update-meta { margin-top: 7px; }
.update-downloads { display: flex; align-items: center; flex-wrap: wrap; gap: 7px 9px; margin-top: 9px; padding-top: 9px; border-top: 1px solid var(--border-subtle); }
.update-download-label { font-size: 11px; color: var(--text-3); }
.update-downloads .btn { height: 30px; font-size: 12px; }
.changelog-head { display: flex; align-items: center; justify-content: space-between; gap: 8px; }
.changelog-head .card-title { margin-bottom: 0; }
.changelog-hint { font-size: 11px; color: var(--text-3); }
.changelog-entry { margin-top: 12px; padding-top: 10px; border-top: 1px solid var(--border-subtle); }
.changelog-version-line { display: flex; align-items: center; gap: 7px; flex-wrap: wrap; font-size: 13px; }
.changelog-version-line strong { font-weight: 650; color: var(--text-1); }
.changelog-date { font-size: 11px; color: var(--text-3); font-variant-numeric: tabular-nums; }
.changelog-current { font-size: 10px; color: var(--primary-strong); background: var(--primary-tint); border: 1px solid var(--primary-border); border-radius: 99px; padding: 0 6px; }
.changelog-section { margin-top: 8px; }
.changelog-section-title { font-size: 11px; font-weight: 600; color: var(--text-2); margin-bottom: 3px; }
.changelog-list { margin: 0; padding-left: 18px; }
.changelog-list li { font-size: 12px; line-height: 1.65; color: var(--text-2); }
.demo-card { border-style: dashed; background: var(--surface-subtle); }
.demo-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 10px; }
.demo-badge { flex: none; font-size: 10px; padding: 1px 6px; border-radius: 99px; background: var(--warn-bg); color: var(--warn-text); border: 1px solid var(--warn-border); white-space: nowrap; }
.demo-block { border-top: 1px solid var(--border-subtle); padding-top: 10px; margin-top: 8px; }
.demo-label { font-size: 11.5px; font-weight: 600; color: var(--text-2); margin-bottom: 6px; }
.demo-row { display: flex; gap: 7px; flex-wrap: wrap; }
.demo-select { flex: 1 1 300px; height: 34px; font-size: 12px; }
.demo-buttons { display: flex; gap: 6px; flex-wrap: wrap; }
.demo-buttons .btn { height: 32px; font-size: 12px; background: var(--surface); }
.btn--danger-outline { color: var(--danger); border-color: var(--danger-border); }
.btn--danger-outline:hover:not(:disabled) { background: var(--danger-bg); border-color: var(--danger-border); }
.demo-note { margin: 7px 0 0; font-size: 11.5px; line-height: 1.65; color: var(--text-3); }
.demo-note code { font-size: 10.5px; background: var(--surface); border: 1px solid var(--border-subtle); padding: 0 4px; border-radius: 3px; }
.about-foot { margin: 14px 0 0; text-align: center; font-size: 11px; color: var(--text-3); }
.about-confirm { width: 100%; }
.dialog-head { display: flex; align-items: flex-start; gap: 10px; padding: 17px 14px 10px 20px; }
.dialog-symbol { width: 34px; height: 34px; border-radius: 8px; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); flex: none; margin-top: 1px; }
.dialog-symbol.is-danger { background: var(--danger-bg); border-color: var(--danger-border); color: var(--danger); }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16px; line-height: 23px; font-weight: 650; }
.dialog-sub { margin: 3px 0 0; font-size: 11.5px; color: var(--text-3); }
.dialog-close { width: 30px; height: 30px; color: var(--text-3); }
.dialog-body { padding: 0 20px 4px; }
.confirm-body { margin: 0; font-size: 13px; line-height: 1.65; color: var(--text-2); }
.confirm-error { margin: 8px 0 0; font-size: 12px; color: var(--danger); }
.dialog-foot { display: flex; justify-content: flex-end; gap: 8px; padding: 13px 20px 15px; }
@media (max-width: 700px) {
  .kv-grid { grid-template-columns: 1fr; }
  .hero-card { padding: 14px; gap: 10px; }
  .info-card { padding: 13px 14px; }
  .dialog-head { padding: 14px 8px 8px 16px; }
  .dialog-body { padding: 0 16px 4px; }
  .dialog-foot { padding: 10px 16px 12px; }
  .dialog-foot .btn { flex: 1; justify-content: center; }
}
</style>
