<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onMounted, reactive, ref, watch } from 'vue';
import { VDialog } from 'vuetify/components';
import { useDisplay } from 'vuetify';
import {
  mdiAlertOutline, mdiCheck, mdiCheckCircleOutline, mdiChevronDown, mdiChevronUp, mdiClose, mdiContentCopy,
  mdiDeleteOutline, mdiHistory, mdiInformationOutline, mdiKeyOutline, mdiLoading, mdiLockOpenOutline, mdiLockOutline,
  mdiPlus, mdiRefresh, mdiRotateRight, mdiWeb,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import AppCheck from '@/components/AppCheck.vue';
import { useTokensStore } from '@/stores/tokens';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { getApi } from '@/services';
import { isApiError } from '@/services/contract';
import { errorMessage } from '@/utils/errors';
import { formatDate, formatFullDateTime, formatRelative, formatSmartDateTime } from '@/utils/format';
import { copyText } from '@/utils/clipboard';
import { basename } from '@/utils/task';
import {
  ALL_SCOPES, SCOPE_INFO, TOKEN_FILTER_LABELS, TOKEN_TEMPLATES, activityOutcomeLabel, countTokenFilters, expiryFromPreset,
  filterTokens, isTokenStale, lastUsedSummary, scopeSummary, tokenStatus, TOKEN_STATUS_LABELS,
} from '@/utils/tokens';
import type { ApiToken, RpcScope } from '@/types/api';
import type { ExpiryPreset, TokenFilter, TokenTemplate } from '@/utils/tokens';

const { smAndDown } = useDisplay();
const tokens = useTokensStore();
const settings = useSettingsStore();
const ui = useUiStore();

const nowTick = ref(Date.now());
let tickTimer: ReturnType<typeof setInterval> | undefined;

const filter = ref<TokenFilter>('all');
const TOKEN_FILTERS: TokenFilter[] = ['all', 'active', 'disabled', 'expired', 'stale'];
const counts = computed(() => countTokenFilters(tokens.tokens, nowTick.value));
const visibleTokens = computed(() => filterTokens(tokens.tokens, filter.value, nowTick.value));
const hasFilter = computed(() => filter.value !== 'all');

const rpcUrl = computed(() => `${window.location.origin}/jsonrpc`);
const isMock = computed(() => getApi().kind === 'mock');

function toast(message: string, tone: 'default' | 'success' | 'error' | 'warning' = 'default'): void {
  ui.pushToast(message, { tone });
}

async function copy(text: string, okMessage: string): Promise<void> {
  const ok = await copyText(text);
  toast(ok ? okMessage : tr('复制失败，请手动选择文本复制。'), ok ? 'success' : 'error');
}

function resetFilter(): void { filter.value = 'all'; }

function statusLabel(t: ApiToken): string { return TOKEN_STATUS_LABELS[tokenStatus(t, nowTick.value)]; }
function statusTone(t: ApiToken): string { return tokenStatus(t, nowTick.value); }

function expiryText(t: ApiToken): string {
  if (!t.expires_at) return tr('永不过期');
  const ts = new Date(t.expires_at).getTime();
  if (ts <= nowTick.value) return tr('已于 {date} 过期', { date: formatDate(t.expires_at) });
  return tr('{date} 到期', { date: formatDate(t.expires_at) });
}

function dirsSummary(t: ApiToken): string[] {
  if (!t.allowed_dirs.length) return [];
  if (t.allowed_dirs.length === settings.authorizedDirs.length && settings.authorizedDirs.every((d) => t.allowed_dirs.includes(d))) return [tr('全部授权目录')];
  return t.allowed_dirs.map((d) => basename(d) || d);
}

async function reload(): Promise<void> {
  const wasLoaded = tokens.loaded;
  await tokens.load(true);
  if (tokens.loaded) toast(wasLoaded ? tr('凭据列表已刷新') : tr('已加载'), 'success');
}

// ── 新建 ────────────────────────────────────────────────────────────────────
type TemplateId = TokenTemplate['id'];
const createOpen = ref(false);
const creating = ref(false);
const createError = ref('');
const createForm = reactive({
  name: '',
  template: 'pikpak' as TemplateId,
  scopes: ['read', 'add'] as RpcScope[],
  dirs: [] as string[],
  expiry: 'never' as ExpiryPreset,
  customDate: '',
});
const createErrors = reactive<Record<string, string>>({ name: '', scopes: '', expiry: '' });

function resetCreate(): void {
  createForm.name = '';
  createForm.template = 'pikpak';
  createForm.scopes = ['read', 'add'];
  createForm.dirs = [...settings.authorizedDirs];
  createForm.expiry = 'never';
  createForm.customDate = '';
  createErrors.name = ''; createErrors.scopes = ''; createErrors.expiry = '';
  createError.value = '';
  creating.value = false;
}

function openCreate(): void {
  resetCreate();
  createOpen.value = true;
}

function selectTemplate(tpl: TokenTemplate): void {
  createForm.template = tpl.id;
  if (tpl.id !== 'custom') createForm.scopes = [...tpl.scopes];
  createErrors.scopes = '';
}

function toggleScope(scope: RpcScope): void {
  const i = createForm.scopes.indexOf(scope);
  if (i >= 0) createForm.scopes.splice(i, 1);
  else createForm.scopes.push(scope);
  createForm.template = 'custom';
  createErrors.scopes = '';
}

function toggleDir(dir: string): void {
  const i = createForm.dirs.indexOf(dir);
  if (i >= 0) createForm.dirs.splice(i, 1);
  else createForm.dirs.push(dir);
}

function setAllDirs(all: boolean): void { createForm.dirs = all ? [...settings.authorizedDirs] : []; }

const customExpiryPreview = computed(() => {
  if (createForm.expiry !== 'custom' || !createForm.customDate) return '';
  const d = new Date(`${createForm.customDate}T23:59:59`);
  return Number.isNaN(d.getTime()) ? '' : d.toISOString();
});

function validateCreate(): boolean {
  createErrors.name = ''; createErrors.scopes = ''; createErrors.expiry = '';
  const name = createForm.name.trim();
  if (!name) createErrors.name = tr('请填写凭据名称，方便日后识别。');
  else if (name.length > 40) createErrors.name = tr('名称不能超过 40 个字符。');
  if (!createForm.scopes.length) createErrors.scopes = tr('至少选择一个 scope；只有 read 的凭据只能查看。');
  if (createForm.expiry === 'custom') {
    if (!createForm.customDate) createErrors.expiry = tr('请选择到期日期。');
    else {
      const d = new Date(`${createForm.customDate}T23:59:59`);
      if (Number.isNaN(d.getTime())) createErrors.expiry = tr('到期日期格式不正确。');
      else if (d.getTime() <= Date.now()) createErrors.expiry = tr('到期时间必须晚于现在。');
    }
  }
  return !createErrors.name && !createErrors.scopes && !createErrors.expiry;
}

async function submitCreate(): Promise<void> {
  if (creating.value) return;
  if (!validateCreate()) return;
  creating.value = true;
  createError.value = '';
  try {
    const res = await getApi().createToken({
      name: createForm.name.trim(),
      scopes: ALL_SCOPES.filter((s) => createForm.scopes.includes(s)),
      allowed_dirs: [...createForm.dirs],
      expires_at: expiryFromPreset(createForm.expiry, createForm.customDate),
    });
    createOpen.value = false;
    secret.value = { token: res.token, plain: res.secret, mode: 'create' };
    void tokens.load(true);
  } catch (e) {
    if (isApiError(e) && e.fields) {
      for (const [k, v] of Object.entries(e.fields)) {
        if (k in createErrors) createErrors[k] = v;
      }
    }
    createError.value = errorMessage(e, tr('创建凭据失败，请稍后重试。'));
  } finally {
    creating.value = false;
  }
}

// ── 明文弹窗（创建 / 轮换共用） ─────────────────────────────────────────────
const secret = ref<{ token: ApiToken; plain: string; mode: 'create' | 'rotate' } | null>(null);
const secretOpen = computed({
  get: () => !!secret.value,
  set: (v: boolean) => { if (!v) secret.value = null; },
});
function closeSecret(): void { secret.value = null; }

// ── 确认弹窗（轮换 / 禁用 / 删除） ────────────────────────────────────────────
type ConfirmKind = 'rotate' | 'disable' | 'delete';
const confirmRef = ref<{ kind: ConfirmKind; token: ApiToken } | null>(null);
const confirmOpen = computed({ get: () => !!confirmRef.value, set: (v: boolean) => { if (!v && !confirmBusy.value) confirmRef.value = null; } });
const confirmBusy = ref(false);
const confirmError = ref('');

const confirmCopy = computed(() => {
  const c = confirmRef.value;
  if (!c) return { title: '', body: '', hint: '', confirm: '', danger: false };
  const name = c.token.name;
  if (c.kind === 'rotate') {
    const expired = tokenStatus(c.token, nowTick.value) === 'expired';
    return {
      title: tr('轮换凭据？'),
      body: tr('将为「{name}」生成新的明文 token，旧 token 立即失效；正在使用旧凭据的客户端需要更新为新明文。', { name }),
      hint: expired ? tr('该凭据已过期；轮换后会重新获得 30 天有效期。') : tr('scope 与允许目录保持不变；到期时间会按当前有效期重新计算。'),
      confirm: tr('轮换并生成新明文'),
      danger: false,
    };
  }
  if (c.kind === 'disable') {
    return {
      title: tr('禁用凭据？'),
      body: tr('禁用「{name}」后，使用它的客户端会立即收到 401 拒绝；凭据本身会保留，可随时重新启用。', { name }),
      hint: '', confirm: tr('禁用凭据'), danger: false,
    };
  }
  return {
    title: tr('删除凭据？'),
    body: tr('将永久删除「{name}」及其权限配置，使用它的客户端会立即失效。此操作无法恢复。', { name }),
    hint: '', confirm: tr('删除凭据'), danger: true,
  };
});

function askConfirm(kind: ConfirmKind, token: ApiToken): void {
  confirmError.value = '';
  confirmBusy.value = false;
  confirmRef.value = { kind, token };
}

async function runConfirm(): Promise<void> {
  const c = confirmRef.value;
  if (!c || confirmBusy.value) return;
  confirmBusy.value = true;
  confirmError.value = '';
  try {
    if (c.kind === 'rotate') {
      const res = await getApi().rotateToken(c.token.id);
      confirmRef.value = null;
      secret.value = { token: res.token, plain: res.secret, mode: 'rotate' };
      void tokens.load(true);
    } else if (c.kind === 'disable') {
      await getApi().setTokenDisabled(c.token.id, true);
      confirmRef.value = null;
      toast(tr('已禁用「{name}」', { name: c.token.name }), 'success');
      await tokens.load(true);
    } else {
      await getApi().deleteToken(c.token.id);
      confirmRef.value = null;
      toast(tr('已删除凭据「{name}」', { name: c.token.name }), 'success');
      await tokens.load(true);
    }
  } catch (e) {
    confirmError.value = errorMessage(e, tr('操作失败，请稍后重试。'));
  } finally {
    confirmBusy.value = false;
  }
}

const togglingId = ref<string | null>(null);
async function enableToken(t: ApiToken): Promise<void> {
  if (togglingId.value) return;
  togglingId.value = t.id;
  try {
    await getApi().setTokenDisabled(t.id, false);
    toast(tr('已启用「{name}」', { name: t.name }), 'success');
    await tokens.load(true);
  } catch (e) {
    toast(errorMessage(e, tr('启用失败，请稍后重试。')), 'error');
  } finally {
    togglingId.value = null;
  }
}

// 活动日志
const activityOpen = ref(false);
const activitySorted = computed(() => [...tokens.activity].sort((a, b) => new Date(b.at).getTime() - new Date(a.at).getTime()));
const activityShown = computed(() => (activityOpen.value ? activitySorted.value.slice(0, 20) : activitySorted.value.slice(0, 5)));

function activityKind(kind: string): string { return kind === 'rpc' ? 'RPC' : kind === 'token' ? tr('凭据') : tr('登录'); }
function activityRowClass(e: { outcome: string }): string { return e.outcome === 'ok' ? 'is-ok' : e.outcome === 'denied' ? 'is-denied' : 'is-error'; }

watch(() => settings.authorizedDirs, () => {
  if (!createOpen.value) return;
}, { deep: true });

onMounted(() => {
  void tokens.load();
  if (!settings.loaded) void settings.load();
  tickTimer = setInterval(() => { nowTick.value = Date.now(); }, 30000);
});

import { onBeforeUnmount } from 'vue';
onBeforeUnmount(() => { if (tickTimer) clearInterval(tickTimer); });

void formatRelative; void formatSmartDateTime; void formatFullDateTime; void scopeSummary;
</script>

<template>
  <div class="page rpc-page">
    <div class="page-inner">
      <header class="page-head">
        <div>
          <h1 class="page-title">{{ $t('RPC 凭据') }}</h1>
          <p class="page-desc">{{ $t('给 PikPakWeb 等外部客户端调用 MoDL 的 JSON-RPC。凭据按 scope 与目录白名单授权，明文只在创建或轮换时显示一次。') }}</p>
        </div>
        <button type="button" class="btn btn--primary" data-testid="new-token" @click="openCreate">
          <AppIcon :path="mdiPlus" :size="17" /> {{ $t('新建凭据') }}
        </button>
      </header>

      <!-- RPC 入口 -->
      <section class="rpc-entry panel" :aria-label="$t('RPC 入口')">
        <div class="entry-main">
          <div class="entry-label"><AppIcon :path="mdiWeb" :size="15" /> {{ $t('JSON-RPC 入口') }}</div>
          <div class="entry-url-row">
            <code class="entry-url">{{ rpcUrl }}</code>
            <button type="button" class="icon-btn entry-copy" :aria-label="$t('复制 RPC 地址')" :title="$t('复制 RPC 地址')" @click="copy(rpcUrl, tr('已复制 RPC 地址'))"><AppIcon :path="mdiContentCopy" :size="16" /></button>
          </div>
          <p class="entry-hint">
            <code>POST</code> {{ $t('请求，认证二选一：') }}<code>Authorization: Bearer &lt;token&gt;</code>{{ $t('，或把') }} <code>token:&lt;token&gt;</code> {{ $t('放在 JSON-RPC') }} <code>params</code> {{ $t('的第一项。') }}
            <template v-if="isMock"> {{ $t('原型环境为当前页面域名；正式部署后为') }} <code>{{ $t('http://<NAS 地址>:') }}{{ settings.effective?.listen_port ?? 16800 }}/jsonrpc</code>{{ $t('。') }}</template>
          </p>
        </div>
        <div class="entry-scope">
          <div class="entry-label">{{ $t('scope 速查') }}</div>
          <div class="scope-quick">
            <span v-for="s in ALL_SCOPES" :key="s" class="scope-chip" :title="SCOPE_INFO[s].description">{{ s }}</span>
          </div>
        </div>
      </section>

      <!-- 筛选 -->
      <div class="list-toolbar">
        <div class="filter-chips" role="group" :aria-label="$t('按状态筛选凭据')">
          <button
            v-for="f in TOKEN_FILTERS" :key="f" type="button" class="chip" :class="{ 'is-active': filter === f }"
            :aria-pressed="filter === f" @click="filter = f"
          >{{ TOKEN_FILTER_LABELS[f] }} <span class="chip-count">{{ counts[f] }}</span></button>
        </div>
        <button type="button" class="btn btn--ghost btn--sm" :disabled="tokens.loading" :title="$t('刷新凭据列表')" @click="reload">
          <AppIcon :path="mdiRefresh" :size="15" :class="{ 'icon-spin': tokens.loading }" /> {{ $t('刷新') }}
        </button>
      </div>

      <!-- 加载失败 -->
      <div v-if="tokens.error && !tokens.loaded" class="state-card panel" role="alert">
        <span class="state-icon state-icon--danger"><AppIcon :path="mdiAlertOutline" :size="22" /></span>
        <h2>{{ $t('无法加载 RPC 凭据') }}</h2>
        <p>{{ tokens.error }}</p>
        <button type="button" class="btn btn--primary" @click="tokens.load(true)"><AppIcon :path="mdiRefresh" :size="16" /> {{ $t('重试') }}</button>
      </div>

      <!-- 首次加载 -->
      <div v-else-if="!tokens.loaded && tokens.loading" class="token-skeleton" aria-busy="true">
        <div v-for="i in 3" :key="i" class="sk-row panel" />
      </div>

      <!-- 空：无凭据 -->
      <div v-else-if="!tokens.tokens.length" class="state-card panel">
        <span class="state-icon"><AppIcon :path="mdiKeyOutline" :size="24" /></span>
        <h2>{{ $t('还没有 RPC 凭据') }}</h2>
        <p>{{ $t('创建一个凭据，交给 PikPakWeb 或你自己的脚本使用。建议按用途分别创建，并只授予必要的 scope 与目录。') }}</p>
        <button type="button" class="btn btn--primary" @click="openCreate"><AppIcon :path="mdiPlus" :size="16" /> {{ $t('新建第一个凭据') }}</button>
      </div>

      <!-- 空：筛选无结果 -->
      <div v-else-if="!visibleTokens.length" class="state-card panel">
        <span class="state-icon"><AppIcon :path="mdiKeyOutline" :size="22" /></span>
        <h2>{{ $t('没有符合条件的凭据') }}</h2>
        <p>{{ $t('当前筛选「{filter}」下没有凭据。', { filter: TOKEN_FILTER_LABELS[filter] }) }}</p>
        <button type="button" class="btn" @click="resetFilter">{{ $t('清空筛选') }}</button>
      </div>

      <!-- 凭据列表 -->
      <div v-else class="token-list">
        <article v-for="t in visibleTokens" :key="t.id" class="token-card panel" :class="{ 'is-disabled': statusTone(t) === 'disabled', 'is-expired': statusTone(t) === 'expired' }">
          <div class="token-head">
            <div class="token-title-row">
              <span class="token-key"><AppIcon :path="mdiKeyOutline" :size="16" /></span>
              <h2 class="token-name">{{ t.name }}</h2>
              <span class="status-tag" :class="`tone-${statusTone(t)}`"><span class="tag-dot" />{{ statusLabel(t) }}</span>
              <span v-if="isTokenStale(t)" class="stale-tag">{{ $t('超过 7 天未使用') }}</span>
            </div>
            <div class="token-actions">
              <button type="button" class="btn btn--sm" :disabled="confirmBusy" :title="$t('轮换：旧 token 立即失效')" @click="askConfirm('rotate', t)">
                <AppIcon :path="mdiRotateRight" :size="15" /> {{ $t('轮换') }}
              </button>
              <button v-if="statusTone(t) === 'disabled'" type="button" class="btn btn--sm" :disabled="togglingId === t.id" @click="enableToken(t)">
                <AppIcon :path="togglingId === t.id ? mdiLoading : mdiLockOpenOutline" :size="15" :class="{ 'icon-spin': togglingId === t.id }" /> {{ $t('启用') }}
              </button>
              <button v-else type="button" class="btn btn--sm" @click="askConfirm('disable', t)">
                <AppIcon :path="mdiLockOutline" :size="15" /> {{ $t('禁用') }}
              </button>
              <button type="button" class="icon-btn token-delete" :aria-label="$t('删除凭据')" :title="$t('删除 {name}', { name: t.name })" @click="askConfirm('delete', t)">
                <AppIcon :path="mdiDeleteOutline" :size="18" />
              </button>
            </div>
          </div>

          <div class="token-prefix-row">
            <code class="token-prefix">{{ t.token_prefix }}<span class="prefix-ellipsis">••••••••</span></code>
            <span class="prefix-note">{{ $t('只显示前缀；完整明文不再可查') }}</span>
          </div>

          <div class="token-grid">
            <div class="tfield tfield--wide">
              <span class="tlabel">{{ $t('权限 scope') }}</span>
              <div class="scope-chips">
                <span v-for="s in t.scopes" :key="s" class="scope-chip" :class="`scope-${s}`" :title="SCOPE_INFO[s].description">{{ s }}</span>
                <span v-if="!t.scopes.length" class="muted">{{ $t('无权限') }}</span>
              </div>
            </div>
            <div class="tfield tfield--wide">
              <span class="tlabel">{{ $t('允许目录') }}</span>
              <div class="dir-chips">
                <span v-for="d in dirsSummary(t)" :key="d" class="dir-chip" :title="d === tr('全部授权目录') ? settings.authorizedDirs.join('\n') : t.allowed_dirs.find((x) => basename(x) === d) ?? d">{{ d }}</span>
                <span v-if="!t.allowed_dirs.length" class="muted">{{ $t('无（不能添加或访问文件）') }}</span>
              </div>
            </div>
            <div class="tfield">
              <span class="tlabel">{{ $t('最近使用') }}</span>
              <span class="tvalue" :title="t.last_used_at ? formatFullDateTime(t.last_used_at) : undefined">
                {{ lastUsedSummary(t, nowTick) }}<template v-if="t.last_used_ip"> <span class="ip">· {{ t.last_used_ip }}</span></template>
              </span>
            </div>
            <div class="tfield">
              <span class="tlabel">{{ $t('有效期') }}</span>
              <span class="tvalue" :class="{ 'is-danger': statusTone(t) === 'expired' }" :title="t.expires_at ? formatFullDateTime(t.expires_at) : undefined">{{ expiryText(t) }}</span>
            </div>
            <div class="tfield">
              <span class="tlabel">{{ $t('创建时间') }}</span>
              <span class="tvalue" :title="formatFullDateTime(t.created_at)">{{ formatDate(t.created_at) }}</span>
            </div>
            <div class="tfield">
              <span class="tlabel">{{ $t('scope 说明') }}</span>
              <span class="tvalue tvalue--muted">{{ scopeSummary(t.scopes) }}</span>
            </div>
          </div>
        </article>
      </div>

      <!-- 活动日志 -->
      <section v-if="tokens.loaded && tokens.activity.length" class="activity panel" :aria-label="$t('最近活动')">
        <button type="button" class="activity-toggle" :aria-expanded="activityOpen" @click="activityOpen = !activityOpen">
          <AppIcon :path="mdiHistory" :size="17" />
          <span class="activity-title">{{ $t('最近活动') }}</span>
          <span class="activity-count">{{ $t('{n} 条', { n: tokens.activity.length }) }}</span>
          <span class="activity-spacer" />
          <span class="activity-more">{{ activityOpen ? $t('收起') : $t('展开') }}</span>
          <AppIcon :path="activityOpen ? mdiChevronUp : mdiChevronDown" :size="16" />
        </button>
        <div v-if="activityOpen" class="activity-body">
          <div class="activity-head"><span>{{ $t('时间') }}</span><span>{{ $t('类型') }}</span><span>{{ $t('操作') }}</span><span>{{ $t('凭据') }}</span><span>{{ $t('来源 IP') }}</span><span>{{ $t('结果') }}</span></div>
          <div v-for="e in activityShown" :key="e.id" class="activity-row">
            <span class="act-time" :title="formatFullDateTime(e.at)">{{ formatSmartDateTime(e.at) }}</span>
            <span><span class="kind-tag">{{ activityKind(e.kind) }}</span></span>
            <span class="act-method" :title="e.note || e.method">{{ e.method }}<template v-if="e.note"> · {{ e.note }}</template></span>
            <span class="act-token">{{ e.token_name ?? '—' }}</span>
            <span class="act-ip">{{ e.ip }}</span>
            <span class="act-outcome" :class="activityRowClass(e)">{{ activityOutcomeLabel(e) }}</span>
          </div>
          <p v-if="activitySorted.length > activityShown.length" class="activity-foot">{{ $t('仅显示最近 {shown} 条，共 {total} 条。', { shown: activityShown.length, total: activitySorted.length }) }}</p>
        </div>
      </section>
    </div>

    <!-- ══ 新建凭据 ══ -->
    <VDialog v-model="createOpen" width="620" max-width="calc(100vw - 24px)" :fullscreen="smAndDown" :persistent="creating" content-class="app-dialog-overlay">
      <div class="dialog-card token-dialog" role="document" aria-labelledby="token-create-title">
        <header class="dialog-head">
          <div>
            <h2 id="token-create-title" class="dialog-title">{{ $t('新建 RPC 凭据') }}</h2>
            <p class="dialog-sub">{{ $t('按用途单独创建；只授予客户端真正需要的权限。') }}</p>
          </div>
          <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="creating" @click="createOpen = false"><AppIcon :path="mdiClose" :size="20" /></button>
        </header>
        <div class="dialog-body">
          <p v-if="createError" class="form-alert" role="alert"><AppIcon :path="mdiAlertOutline" :size="16" /><span>{{ createError }}</span></p>
          <div class="field">
            <label for="token-name" class="field-label">{{ $t('名称') }}</label>
            <input id="token-name" v-model="createForm.name" class="input" type="text" maxlength="40" :placeholder="$t('例如：PikPakWeb 推送')" :aria-invalid="!!createErrors.name" autocomplete="off" @input="createErrors.name = ''" />
            <p v-if="createErrors.name" class="field-error">{{ createErrors.name }}</p>
            <p v-else class="field-help">{{ $t('用于在列表和日志里识别，例如「PikPakWeb 推送」「家里树莓派」。') }}</p>
          </div>

          <div class="field">
            <div class="field-label">{{ $t('权限模板') }}</div>
            <div class="template-grid" role="radiogroup" :aria-label="$t('权限模板')">
              <button
                v-for="tpl in TOKEN_TEMPLATES" :key="tpl.id" type="button" class="template-card" role="radio"
                :aria-checked="createForm.template === tpl.id" :class="{ 'is-active': createForm.template === tpl.id }"
                @click="selectTemplate(tpl)"
              >
                <span class="template-top"><span class="template-name">{{ tpl.name }}</span>
                  <span v-if="tpl.recommended" class="rec-tag">{{ $t('推荐') }}</span>
                  <span v-if="createForm.template === tpl.id" class="choice-check"><AppIcon :path="mdiCheck" :size="12" /></span>
                </span>
                <span class="template-hint">{{ tpl.hint }}</span>
                <span v-if="tpl.scopes.length" class="template-scopes"><span v-for="s in tpl.scopes" :key="s" class="scope-chip">{{ s }}</span></span>
              </button>
            </div>
          </div>

          <div class="field">
            <div class="field-label">{{ $t('scope 权限') }}</div>
            <div class="scope-options">
              <label v-for="s in ALL_SCOPES" :key="s" class="check-row" :class="{ 'is-checked': createForm.scopes.includes(s) }">
                <AppCheck :model-value="createForm.scopes.includes(s)" :label="$t('{s} 权限', { s })" @update:model-value="toggleScope(s)" />
                <span class="check-text"><code class="scope-code">{{ s }}</code><span class="check-desc">{{ SCOPE_INFO[s].description }}</span></span>
              </label>
            </div>
            <p v-if="createErrors.scopes" class="field-error">{{ createErrors.scopes }}</p>
            <p v-else class="field-help">{{ $t('PikPakWeb 只需要') }} <code>read</code> + <code>add</code>{{ $t('；') }}<code>control</code> {{ $t('与') }} <code>manage</code> {{ $t('请只授予可信客户端。') }}</p>
          </div>

          <div class="field">
            <div class="field-label-row">
              <span class="field-label">{{ $t('允许目录') }}</span>
              <span class="dir-bulk">
                <button type="button" class="link-btn" @click="setAllDirs(true)">{{ $t('全选') }}</button>
                <button type="button" class="link-btn" @click="setAllDirs(false)">{{ $t('清空') }}</button>
              </span>
            </div>
            <div v-if="settings.authorizedDirs.length" class="dir-options">
              <label v-for="d in settings.authorizedDirs" :key="d" class="check-row check-row--dir" :class="{ 'is-checked': createForm.dirs.includes(d) }">
                <AppCheck :model-value="createForm.dirs.includes(d)" :label="$t('允许目录 {dir}', { dir: d })" @update:model-value="toggleDir(d)" />
                <code class="dir-path">{{ d }}</code>
              </label>
            </div>
            <p v-else class="field-help">{{ $t('目前没有授权目录。凭据仍可创建，但在 fnOS 添加授权目录前无法用它添加下载。') }}</p>
            <p class="field-help">{{ $t('只允许该凭据向勾选的目录添加或管理任务；不勾选任何目录时只能查看（read）。') }}</p>
          </div>

          <div class="field">
            <div class="field-label">{{ $t('有效期') }}</div>
            <div class="expiry-row" role="radiogroup" :aria-label="$t('有效期')">
              <button v-for="opt in ([['never', tr('永不过期')], ['30', tr('30 天')], ['90', tr('90 天')], ['365', tr('365 天')], ['custom', tr('自定义')]] as [ExpiryPreset, string][])" :key="opt[0]" type="button" class="expiry-opt" role="radio" :aria-checked="createForm.expiry === opt[0]" :class="{ 'is-active': createForm.expiry === opt[0] }" @click="createForm.expiry = opt[0]; createErrors.expiry = ''">{{ opt[1] }}</button>
            </div>
            <div v-if="createForm.expiry === 'custom'" class="custom-expiry">
              <input v-model="createForm.customDate" type="date" class="input custom-date" :aria-label="$t('到期日期')" @input="createErrors.expiry = ''" />
              <span class="field-help">{{ $t('当天 23:59 到期；到期后凭据立即失效。') }}</span>
            </div>
            <p v-if="createErrors.expiry" class="field-error">{{ createErrors.expiry }}</p>
            <p v-else class="field-help">{{ $t('到期后凭据立即失效；可在列表里轮换过期凭据重新获得有效期。') }}</p>
          </div>
        </div>
        <footer class="dialog-foot">
          <button type="button" class="btn" :disabled="creating" @click="createOpen = false">{{ $t('取消') }}</button>
          <button type="button" class="btn btn--primary" :disabled="creating" data-testid="submit-create-token" @click="submitCreate">
            <AppIcon v-if="creating" :path="mdiLoading" :size="16" class="icon-spin" /> {{ creating ? $t('正在创建…') : $t('创建凭据') }}
          </button>
        </footer>
      </div>
    </VDialog>

    <!-- ══ 一次性明文 ══ -->
    <VDialog v-model="secretOpen" width="560" max-width="calc(100vw - 24px)" :fullscreen="smAndDown" persistent content-class="app-dialog-overlay">
      <div v-if="secret" class="dialog-card secret-dialog" role="document" aria-labelledby="token-secret-title">
        <header class="dialog-head">
          <span class="secret-icon"><AppIcon :path="mdiCheckCircleOutline" :size="21" /></span>
          <div class="dialog-head-text">
            <h2 id="token-secret-title" class="dialog-title">{{ secret.mode === 'create' ? $t('凭据已创建') : $t('凭据已轮换') }}</h2>
            <p class="dialog-sub">{{ secret.token.name }} · {{ scopeSummary(secret.token.scopes) }}</p>
          </div>
        </header>
        <div class="dialog-body">
          <div class="secret-warning" role="alert">
            <AppIcon :path="mdiAlertOutline" :size="17" />
            <span><strong>{{ $t('明文只显示这一次。') }}</strong> {{ $t('关闭后将无法再次查看，只能重新轮换。请立即复制并保存到安全的地方。') }}</span>
          </div>
          <div class="secret-box">
            <code class="secret-value" data-testid="token-secret">{{ secret.plain }}</code>
            <button type="button" class="btn btn--sm secret-copy" @click="copy(secret.plain, tr('已复制凭据明文'))"><AppIcon :path="mdiContentCopy" :size="15" /> {{ $t('复制') }}</button>
          </div>
          <div class="secret-usage">
            <div class="usage-title">{{ $t('在 PikPakWeb 中使用') }}</div>
            <ol class="usage-steps">
              <li>{{ $t('打开 PikPakWeb → 设置 → 下载器，选择') }} <strong>aria2 / MoDL JSON-RPC</strong>{{ $t('。') }}</li>
              <li>{{ $t('RPC 地址填') }} <code>{{ rpcUrl }}</code>{{ $t('。') }}</li>
              <li>{{ $t('Token / RPC Secret 填上面这段明文（客户端会按') }} <code>token:&lt;token&gt;</code> {{ $t('或') }} <code>Authorization: Bearer</code> {{ $t('发送）。') }}</li>
            </ol>
            <p class="usage-note">{{ $t('此凭据的 scope：{scopes}；允许目录：{dirs}。', { scopes: scopeSummary(secret.token.scopes), dirs: secret.token.allowed_dirs.length ? secret.token.allowed_dirs.join($t('、')) : $t('无') }) }}</p>
          </div>
        </div>
        <footer class="dialog-foot">
          <button type="button" class="btn btn--primary" data-testid="secret-done" @click="closeSecret"><AppIcon :path="mdiCheck" :size="16" /> {{ $t('我已保存，关闭') }}</button>
        </footer>
      </div>
    </VDialog>

    <!-- ══ 轮换 / 禁用 / 删除 确认 ══ -->
    <VDialog v-model="confirmOpen" width="480" max-width="calc(100vw - 24px)" :persistent="confirmBusy" content-class="app-dialog-overlay">
      <div v-if="confirmRef" class="dialog-card confirm-dialog" role="alertdialog" aria-labelledby="token-confirm-title">
        <header class="dialog-head">
          <span class="dialog-symbol" :class="{ 'is-danger': confirmCopy.danger, 'is-warn': confirmCopy.danger === false && confirmRef.kind === 'disable' }">
            <AppIcon :path="confirmRef.kind === 'rotate' ? mdiRotateRight : confirmRef.kind === 'delete' ? mdiDeleteOutline : mdiLockOutline" :size="20" />
          </span>
          <div class="dialog-head-text">
            <h2 id="token-confirm-title" class="dialog-title">{{ confirmCopy.title }}</h2>
            <p class="dialog-sub">{{ confirmRef.token.name }} · {{ confirmRef.token.token_prefix }}…</p>
          </div>
          <button type="button" class="icon-btn dialog-close" :aria-label="$t('关闭')" :disabled="confirmBusy" @click="confirmOpen = false"><AppIcon :path="mdiClose" :size="20" /></button>
        </header>
        <div class="dialog-body">
          <p class="confirm-body">{{ confirmCopy.body }}</p>
          <p v-if="confirmCopy.hint" class="confirm-hint"><AppIcon :path="mdiInformationOutline" :size="15" /> {{ confirmCopy.hint }}</p>
          <p v-if="confirmError" class="form-alert" role="alert"><AppIcon :path="mdiAlertOutline" :size="16" /><span>{{ confirmError }}</span></p>
        </div>
        <footer class="dialog-foot">
          <button type="button" class="btn" :disabled="confirmBusy" @click="confirmOpen = false">{{ $t('取消') }}</button>
          <button type="button" class="btn" :class="confirmCopy.danger ? 'btn--danger' : 'btn--primary'" :disabled="confirmBusy" @click="runConfirm">
            <AppIcon v-if="confirmBusy" :path="mdiLoading" :size="16" class="icon-spin" /> {{ confirmBusy ? $t('正在处理…') : confirmCopy.confirm }}
          </button>
        </footer>
      </div>
    </VDialog>
  </div>
</template>

<style scoped lang="scss">
.rpc-page .page-inner { max-width: 980px; }
.rpc-entry { display: flex; gap: 18px; padding: 13px 16px; margin-bottom: 12px; background: var(--surface); flex-wrap: wrap; }
.entry-main { flex: 1 1 380px; min-width: 0; }
.entry-scope { flex: none; }
.entry-label { display: flex; align-items: center; gap: 5px; font-size: 11.5px; font-weight: 600; color: var(--text-3); letter-spacing: 0.01em; margin-bottom: 5px; }
.entry-url-row { display: flex; align-items: center; gap: 2px; margin-left: -4px; }
.entry-url { font-family: var(--font-mono); font-size: 13px; color: var(--text-1); overflow-wrap: anywhere; word-break: break-all; }
.entry-copy { width: 28px; height: 28px; color: var(--text-3); }
.entry-copy:hover { color: var(--text-1); }
.entry-hint { margin: 4px 0 0; font-size: 11.5px; line-height: 1.65; color: var(--text-3); }
.entry-hint code { font-size: 10.5px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 3px; padding: 0 3px; color: var(--text-2); }
.scope-quick { display: flex; gap: 4px; flex-wrap: wrap; }
.scope-chip { display: inline-flex; align-items: center; height: 20px; padding: 0 6px; border-radius: 4px; border: 1px solid var(--border); background: var(--surface-subtle); font-family: var(--font-mono); font-size: 10.5px; font-weight: 550; color: var(--text-2); white-space: nowrap; }
.scope-add { color: var(--primary-strong); border-color: var(--primary-border); background: var(--primary-tint); }
.list-toolbar { display: flex; align-items: center; justify-content: space-between; gap: 8px; flex-wrap: wrap; margin-bottom: 9px; }
.filter-chips { display: flex; align-items: center; gap: 2px 4px; flex-wrap: wrap; }
.chip { display: inline-flex; align-items: center; gap: 6px; height: 30px; padding: 0 10px; border: 1px solid transparent; border-radius: 6px; background: transparent; color: var(--text-2); font-size: 12.5px; font-weight: 500; cursor: pointer; font-family: inherit; white-space: nowrap; }
.chip:hover { background: var(--hover); color: var(--text-1); }
.chip.is-active { background: var(--primary-tint); color: var(--primary-strong); border-color: var(--primary-border); font-weight: 600; }
.chip:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.chip-count { font-size: 11.5px; opacity: 0.72; font-variant-numeric: tabular-nums; }

.token-list { display: flex; flex-direction: column; gap: 9px; }
.token-card { padding: 13px 15px 12px; }
.token-card.is-disabled, .token-card.is-expired { background: var(--surface-subtle); }
.token-head { display: flex; align-items: flex-start; justify-content: space-between; gap: 10px; flex-wrap: wrap; }
.token-title-row { display: flex; align-items: center; gap: 6px; flex-wrap: wrap; min-width: 0; }
.token-key { width: 26px; height: 26px; border-radius: 6px; background: var(--primary-tint); color: var(--primary-strong); display: inline-flex; align-items: center; justify-content: center; flex: none; }
.token-name { margin: 0; font-size: 14px; font-weight: 620; color: var(--text-1); overflow-wrap: anywhere; }
.status-tag { display: inline-flex; align-items: center; gap: 4px; height: 20px; padding: 0 7px; border-radius: 99px; font-size: 10.5px; font-weight: 550; border: 1px solid transparent; white-space: nowrap; }
.tag-dot { width: 5px; height: 5px; border-radius: 50%; background: currentColor; }
.status-tag.tone-active { color: var(--success-text); background: var(--success-bg); border-color: var(--success-border); }
.status-tag.tone-disabled { color: var(--text-2); background: var(--surface); border-color: var(--border); }
.status-tag.tone-expired { color: var(--danger); background: var(--danger-bg); border-color: var(--danger-border); }
.stale-tag { display: inline-flex; align-items: center; height: 20px; padding: 0 7px; border-radius: 99px; font-size: 10.5px; font-weight: 500; color: var(--warn-text); background: var(--warn-bg); border: 1px solid var(--warn-border); white-space: nowrap; }
.token-actions { display: flex; align-items: center; gap: 5px; flex-wrap: wrap; }
.token-actions .btn { height: 28px; padding: 0 8px; font-size: 11.5px; }
.token-delete { width: 28px; height: 28px; color: var(--text-3); }
.token-delete:hover { color: var(--danger); background: var(--danger-bg); }
.token-prefix-row { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-top: 4px; }
.token-prefix { font-family: var(--font-mono); font-size: 11.5px; color: var(--text-2); background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 4px; padding: 1px 5px; }
.prefix-ellipsis { letter-spacing: 1px; color: var(--text-3); margin-left: 2px; }
.prefix-note { font-size: 10.5px; color: var(--text-3); }
.token-grid { display: grid; grid-template-columns: repeat(3, minmax(0, 1fr)); gap: 8px 16px; margin-top: 10px; padding-top: 9px; border-top: 1px solid var(--border-subtle); }
.tfield { display: flex; flex-direction: column; gap: 3px; min-width: 0; }
.tfield--wide { grid-column: 1 / -1; }
.tlabel { font-size: 10.5px; color: var(--text-3); letter-spacing: 0.01em; }
.tvalue { font-size: 12px; color: var(--text-2); line-height: 1.5; overflow-wrap: anywhere; }
.tvalue.is-danger { color: var(--danger); }
.tvalue--muted { color: var(--text-3); font-family: var(--font-mono); font-size: 10.5px; }
.ip { color: var(--text-3); font-family: var(--font-mono); font-size: 10.5px; }
.scope-chips, .dir-chips { display: flex; flex-wrap: wrap; gap: 4px; }
.dir-chip { display: inline-flex; align-items: center; height: 20px; padding: 0 6px; border-radius: 4px; border: 1px solid var(--border-subtle); background: var(--surface-subtle); font-family: var(--font-mono); font-size: 10.5px; color: var(--text-2); max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.muted { font-size: 11.5px; color: var(--text-3); }

/* 活动日志 */
.activity { margin-top: 14px; overflow: hidden; }
.activity-toggle { display: flex; align-items: center; gap: 6px; width: 100%; padding: 10px 13px; border: 0; background: transparent; color: var(--text-2); font-family: inherit; cursor: pointer; text-align: left; }
.activity-toggle:hover { background: var(--hover); }
.activity-toggle:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.activity-toggle .app-icon { color: var(--text-3); }
.activity-title { font-size: 12.5px; font-weight: 600; color: var(--text-1); }
.activity-count { font-size: 11px; color: var(--text-3); }
.activity-spacer { flex: 1; }
.activity-more { font-size: 11.5px; color: var(--text-3); }
.activity-body { border-top: 1px solid var(--border-subtle); padding: 5px 13px 9px; overflow-x: auto; }
.activity-head, .activity-row { display: grid; grid-template-columns: 120px 46px minmax(120px, 1fr) 100px 100px 46px; align-items: center; gap: 8px; min-width: 560px; padding: 4px 0; font-size: 11.5px; }
.activity-head { color: var(--text-3); font-size: 10.5px; border-bottom: 1px solid var(--border-subtle); padding-bottom: 5px; }
.activity-row { color: var(--text-2); border-bottom: 1px solid var(--border-subtle); }
.activity-row:last-of-type { border-bottom: 0; }
.act-time { color: var(--text-3); white-space: nowrap; }
.kind-tag { font-size: 10px; padding: 0 5px; border: 1px solid var(--border-subtle); border-radius: 3px; color: var(--text-3); background: var(--surface-subtle); }
.act-method { font-family: var(--font-mono); font-size: 10.5px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.act-token { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.act-ip { font-family: var(--font-mono); font-size: 10.5px; color: var(--text-3); }
.act-outcome.is-ok { color: var(--success-text); }
.act-outcome.is-denied { color: var(--danger); }
.act-outcome.is-error { color: var(--warning); }
.activity-foot { margin: 6px 0 0; font-size: 11px; color: var(--text-3); }

/* 状态 */
.state-card { display: flex; flex-direction: column; align-items: center; text-align: center; gap: 6px; padding: 42px 20px; margin-bottom: 12px; }
.state-icon { width: 44px; height: 44px; border-radius: 50%; display: inline-flex; align-items: center; justify-content: center; background: var(--surface-subtle); color: var(--text-3); border: 1px solid var(--border-subtle); }
.state-icon--danger { background: var(--danger-bg); border-color: var(--danger-border); color: var(--danger); }
.state-card h2 { margin: 2px 0 0; font-size: 14px; font-weight: 600; }
.state-card p { margin: 0 0 6px; font-size: 12.5px; line-height: 1.6; color: var(--text-3); max-width: 420px; }
.token-skeleton { display: flex; flex-direction: column; gap: 9px; }
.sk-row { height: 132px; background: var(--skeleton); animation: sk-pulse 1.5s ease-in-out infinite; border: 0; }
@keyframes sk-pulse { 0%, 100% { opacity: 1; } 50% { opacity: 0.5; } }

/* 对话框 */
.token-dialog, .secret-dialog, .confirm-dialog { width: 100%; max-height: min(90dvh, 880px); display: flex; flex-direction: column; }
.dialog-head { flex: none; display: flex; align-items: flex-start; gap: 10px; padding: 17px 14px 10px 20px; }
.dialog-head-text { flex: 1; min-width: 0; }
.dialog-title { margin: 0; font-size: 16.5px; line-height: 24px; font-weight: 650; letter-spacing: -0.008em; color: var(--text-1); }
.dialog-sub { margin: 3px 0 0; font-size: 12px; line-height: 1.5; color: var(--text-3); }
.dialog-close { width: 32px; height: 32px; color: var(--text-3); margin: -2px 0 0; flex: none; }
.dialog-body { flex: 1; min-height: 0; overflow-y: auto; padding: 4px 20px 6px; }
.dialog-foot { flex: none; display: flex; justify-content: flex-end; gap: 8px; padding: 12px 20px 15px; border-top: 1px solid var(--border-subtle); }
.field { margin-bottom: 13px; }
.field-label-row { display: flex; align-items: baseline; justify-content: space-between; gap: 8px; margin-bottom: 5px; }
.dir-bulk { display: inline-flex; gap: 10px; font-size: 11.5px; }
.form-alert { display: flex; align-items: flex-start; gap: 6px; padding: 8px 10px; margin: 2px 0 10px; border: 1px solid var(--danger-border); background: var(--danger-bg); color: var(--danger-text); border-radius: 6px; font-size: 12px; line-height: 1.55; }
.form-alert .app-icon { flex: none; margin-top: 1px; color: var(--danger); }
.template-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 7px; }
.template-card { display: flex; flex-direction: column; gap: 4px; text-align: left; padding: 8px 9px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface); color: var(--text-1); font-family: inherit; cursor: pointer; }
.template-card:hover { border-color: var(--border-strong); background: var(--surface-subtle); }
.template-card.is-active { border-color: var(--primary); background: var(--primary-tint); box-shadow: 0 0 0 1px var(--primary); }
.template-card:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.template-top { display: flex; align-items: center; gap: 5px; }
.template-name { font-size: 12.5px; font-weight: 600; }
.rec-tag { font-size: 10px; height: 16px; padding: 0 5px; border-radius: 99px; background: var(--primary); color: var(--on-primary); display: inline-flex; align-items: center; }
.choice-check { margin-left: auto; width: 16px; height: 16px; border-radius: 50%; background: var(--primary); color: var(--on-primary); display: inline-flex; align-items: center; justify-content: center; }
.template-hint { font-size: 11px; line-height: 1.45; color: var(--text-3); }
.template-scopes { display: flex; gap: 3px; flex-wrap: wrap; margin-top: 1px; }
.template-scopes .scope-chip { height: 18px; font-size: 10px; }
.scope-options { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 4px 8px; }
.check-row { display: flex; align-items: center; gap: 4px; padding: 5px 6px 5px 0; border-radius: 5px; cursor: pointer; min-width: 0; }
.check-row:hover { background: var(--hover); }
.check-row.is-checked .check-desc { color: var(--text-2); }
.check-text { display: flex; align-items: baseline; gap: 6px; flex-wrap: wrap; min-width: 0; }
.scope-code { font-family: var(--font-mono); font-size: 11.5px; font-weight: 600; color: var(--text-1); width: 46px; flex: none; }
.check-desc { font-size: 11.5px; color: var(--text-3); line-height: 1.45; }
.dir-options { display: flex; flex-direction: column; gap: 2px; margin-bottom: 4px; }
.check-row--dir { padding-left: 0; }
.dir-path { font-family: var(--font-mono); font-size: 11.5px; color: var(--text-2); overflow-wrap: anywhere; }
.expiry-row { display: flex; gap: 4px; flex-wrap: wrap; }
.expiry-opt { height: 30px; padding: 0 11px; border: 1px solid var(--border); border-radius: 6px; background: var(--surface); color: var(--text-2); font-size: 12px; font-family: inherit; cursor: pointer; }
.expiry-opt:hover { background: var(--hover); }
.expiry-opt.is-active { border-color: var(--primary); background: var(--primary-tint); color: var(--primary-strong); font-weight: 600; }
.expiry-opt:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.custom-expiry { display: flex; align-items: center; gap: 8px; flex-wrap: wrap; margin-top: 7px; }
.custom-date { width: 170px; height: 34px; }

.secret-icon { width: 32px; height: 32px; border-radius: 50%; background: var(--success-bg); border: 1px solid var(--success-border); color: var(--success); display: inline-flex; align-items: center; justify-content: center; flex: none; margin-top: 2px; }
.secret-warning { display: flex; align-items: flex-start; gap: 7px; padding: 8px 10px; border: 1px solid var(--warn-border); background: var(--warn-bg); color: var(--warn-text); border-radius: 7px; font-size: 12px; line-height: 1.55; margin-bottom: 10px; }
.secret-warning .app-icon { flex: none; margin-top: 2px; }
.secret-warning strong { font-weight: 600; }
.secret-box { display: flex; align-items: flex-start; gap: 8px; padding: 9px 9px 9px 11px; border: 1px solid var(--border); border-radius: 7px; background: var(--surface-subtle); margin-bottom: 12px; }
.secret-value { flex: 1; min-width: 0; font-family: var(--font-mono); font-size: 12.5px; line-height: 1.65; color: var(--text-1); word-break: break-all; overflow-wrap: anywhere; user-select: all; }
.secret-copy { flex: none; }
.secret-usage { border-top: 1px solid var(--border-subtle); padding-top: 10px; }
.usage-title { font-size: 12px; font-weight: 600; color: var(--text-2); margin-bottom: 4px; }
.usage-steps { margin: 0; padding-left: 18px; font-size: 12px; line-height: 1.75; color: var(--text-2); }
.usage-steps code { font-family: var(--font-mono); font-size: 10.5px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); border-radius: 3px; padding: 0 3px; overflow-wrap: anywhere; }
.usage-note { margin: 7px 0 0; font-size: 11px; line-height: 1.6; color: var(--text-3); overflow-wrap: anywhere; }
.dialog-symbol { width: 34px; height: 34px; border-radius: 8px; background: var(--surface-subtle); border: 1px solid var(--border-subtle); color: var(--text-2); display: inline-flex; align-items: center; justify-content: center; flex: none; margin-top: 1px; }
.dialog-symbol.is-danger { background: var(--danger-bg); border-color: var(--danger-border); color: var(--danger); }
.dialog-symbol.is-warn { background: var(--warn-bg); border-color: var(--warn-border); color: var(--warning); }
.confirm-body { margin: 0 0 8px; font-size: 13px; line-height: 1.65; color: var(--text-2); }
.confirm-hint { display: flex; align-items: flex-start; gap: 5px; margin: 0 0 6px; font-size: 11.5px; line-height: 1.55; color: var(--text-3); }
.confirm-hint .app-icon { flex: none; margin-top: 2px; }

@media (max-width: 760px) {
  .token-grid { grid-template-columns: repeat(2, minmax(0, 1fr)); }
  .entry-scope { flex-basis: 100%; }
}
@media (max-width: 560px) {
  .token-head { flex-direction: column; }
  .token-actions { width: 100%; }
  .token-grid { grid-template-columns: 1fr 1fr; }
  .template-grid, .scope-options { grid-template-columns: 1fr; }
  .dialog-head { padding: 14px 10px 8px 16px; }
  .dialog-body { padding: 4px 16px 6px; }
  .dialog-foot { padding: 10px 16px calc(12px + env(safe-area-inset-bottom)); }
  .dialog-foot .btn { flex: 1; justify-content: center; }
  .token-dialog, .secret-dialog, .confirm-dialog { max-height: none; height: 100%; border-radius: 0; border: 0; }
}
</style>

