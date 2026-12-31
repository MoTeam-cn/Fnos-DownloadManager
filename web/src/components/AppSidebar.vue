<script setup lang="ts">
import { locale, t as tr, toggleLocale } from '@/i18n';
import { computed } from 'vue';
import { RouterLink, useRoute, useRouter } from 'vue-router';
import {
  mdiAlertCircleOutline, mdiCheckCircleOutline, mdiChevronLeft, mdiChevronRight, mdiClose, mdiCogOutline,
  mdiInformationOutline, mdiKeyOutline, mdiLogoutVariant, mdiStethoscope, mdiTrayArrowDown,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import BrandLogo from '@/components/BrandLogo.vue';
import { useAuthStore } from '@/stores/auth';
import { useTasksStore } from '@/stores/tasks';
import { useUiStore } from '@/stores/ui';
import { formatSpeed } from '@/utils/format';

const props = defineProps<{ mobile?: boolean }>();
const emit = defineEmits<{ (e: 'navigate'): void; (e: 'diagnostics'): void }>();

const route = useRoute();
const router = useRouter();
const ui = useUiStore();
const tasks = useTasksStore();
const auth = useAuthStore();

const collapsed = computed(() => !props.mobile && ui.sidebarCollapsed);
const showCounts = computed(() => tasks.status === 'ready' || tasks.status === 'error');

const items = computed(() => [
  { name: 'downloads', to: '/downloads', label: tr('下载'), icon: mdiTrayArrowDown, count: tasks.counts.downloads, tone: '' },
  { name: 'completed', to: '/completed', label: tr('已完成'), icon: mdiCheckCircleOutline, count: tasks.counts.completed, tone: '' },
  { name: 'failed', to: '/failed', label: tr('失败'), icon: mdiAlertCircleOutline, count: tasks.counts.failed, tone: 'danger' },
]);

const secondary = computed(() => [
  { name: 'settings', to: '/settings', label: tr('设置'), icon: mdiCogOutline },
  { name: 'rpc', to: '/rpc', label: tr('RPC 凭据'), icon: mdiKeyOutline },
  { name: 'about', to: '/about', label: tr('关于'), icon: mdiInformationOutline },
]);

const engineState = computed<{ dot: 'ok' | 'warn' | 'danger' | 'idle'; label: string; title: string }>(() => {
  if (tasks.connection === 'disconnected' || tasks.connection === 'reconnecting') {
    return { dot: 'danger', label: tr('连接已断开'), title: tr('与 NAS 的连接已断开，正在重连') };
  }
  if (tasks.status === 'loading' || tasks.status === 'idle') return { dot: 'idle', label: tr('正在连接…'), title: tr('正在读取引擎状态') };
  if (tasks.status === 'error') return { dot: 'danger', label: tr('连接异常'), title: tasks.loadError ?? tr('无法读取任务列表') };
  if (tasks.engineBlocked) {
    if (tasks.engine?.restarting) return { dot: 'warn', label: tr('引擎重启中'), title: tr('下载引擎正在重启') };
    return { dot: 'danger', label: tr('引擎异常'), title: tasks.engine?.lastError ?? tr('下载引擎未就绪') };
  }
  const version = tasks.engine?.version ? `Aria2 Next ${tasks.engine.version}` : tr('下载引擎');
  return { dot: 'ok', label: tr('引擎正常'), title: version };
});

const speedText = computed(() => (tasks.status === 'ready' && tasks.totalSpeed > 0 ? formatSpeed(tasks.totalSpeed) : ''));

function onLogout(): void {
  void Promise.resolve(auth.logout()).then(() => { emit('navigate'); void router.replace({ name: 'login' }); });
}
</script>

<template>
  <aside class="sidebar" :class="{ 'is-collapsed': collapsed, 'is-mobile': mobile }" :aria-label="$t('主导航')">
    <div class="brand-row">
      <RouterLink to="/downloads" class="brand" :aria-label="$t('MoDL 首页')" @click="emit('navigate')">
        <span class="brand-mark" aria-hidden="true">
          <BrandLogo :size="26" />
        </span>
        <span class="brand-text">MoDL</span>
      </RouterLink>
      <button v-if="!mobile" class="icon-btn sidebar-toggle" :aria-label="collapsed ? tr('展开侧栏') : tr('收起侧栏')" :title="collapsed ? tr('展开侧栏') : tr('收起侧栏')" @click="ui.toggleSidebar()">
        <AppIcon :path="collapsed ? mdiChevronRight : mdiChevronLeft" :size="18" />
      </button>
      <button v-else class="icon-btn sidebar-toggle" :aria-label="$t('关闭导航')" @click="emit('navigate')">
        <AppIcon :path="mdiClose" :size="20" />
      </button>
    </div>

    <nav class="nav" :aria-label="$t('任务')">
      <div class="nav-label">{{ $t('任务') }}</div>
      <RouterLink
        v-for="item in items" :key="item.name" :to="item.to" class="nav-item"
        :class="{ 'is-active': route.name === item.name }" :title="collapsed ? item.label : undefined"
        :aria-current="route.name === item.name ? 'page' : undefined" @click="emit('navigate')"
      >
        <AppIcon :path="item.icon" :size="20" />
        <span class="nav-text">{{ item.label }}</span>
        <span v-if="showCounts" class="nav-count" :class="{ 'is-danger': item.tone === 'danger' && item.count > 0 }">{{ item.count }}</span>
      </RouterLink>
    </nav>

    <div class="sidebar-spacer" />

    <nav class="nav nav-secondary" :aria-label="$t('管理')">
      <div class="nav-label">{{ $t('管理') }}</div>
      <RouterLink
        v-for="item in secondary" :key="item.name" :to="item.to" class="nav-item"
        :class="{ 'is-active': route.name === item.name }" :title="collapsed ? item.label : undefined"
        :aria-current="route.name === item.name ? 'page' : undefined" @click="emit('navigate')"
      >
        <AppIcon :path="item.icon" :size="20" />
        <span class="nav-text">{{ item.label }}</span>
      </RouterLink>
      <button type="button" class="nav-item" :title="collapsed ? tr('诊断') : undefined" data-testid="nav-diagnostics" @click="emit('diagnostics')">
        <AppIcon :path="mdiStethoscope" :size="20" />
        <span class="nav-text">{{ $t('诊断') }}</span>
      </button>
      <button type="button" class="nav-item nav-logout" :title="collapsed ? tr('退出登录') : undefined" @click="onLogout">
        <AppIcon :path="mdiLogoutVariant" :size="20" />
        <span class="nav-text">{{ $t('退出登录') }}</span>
      </button>
    </nav>

    <div class="sidebar-foot" :title="engineState.title">
      <span class="engine-state" :class="`dot-${engineState.dot}`">
        <span class="engine-dot" aria-hidden="true" />
        <span class="engine-text">{{ engineState.label }}</span>
      </span>
      <span v-if="speedText" class="engine-speed" :title="$t('当前总下载速度 {speed}', { speed: speedText })">{{ speedText }}</span>
      <span v-else-if="collapsed" class="visually-hidden">{{ engineState.label }}</span>
      <button type="button" class="lang-toggle" :aria-label="$t('切换语言')" :title="$t('切换语言')" data-testid="lang-toggle" @click="toggleLocale">{{ locale === 'zh' ? 'EN' : '中文' }}</button>
    </div>
  </aside>
</template>

<style scoped lang="scss">
.sidebar {
  width: var(--sidebar-w);
  flex: none;
  display: flex;
  flex-direction: column;
  height: 100%;
  background: var(--sidebar-bg);
  border-right: 1px solid var(--border);
  padding: 0 10px 10px;
  overflow: hidden;
  transition: width 150ms ease;
}
.sidebar.is-mobile { width: 100%; border-right: 0; height: 100%; padding-top: 0; }
.brand-row { display: flex; align-items: center; justify-content: space-between; height: 58px; padding: 0 4px 0 8px; flex: none; }
.brand { display: inline-flex; align-items: center; gap: 9px; color: var(--text-1); text-decoration: none; border-radius: 6px; padding: 4px 2px; }
.brand:focus-visible { outline: 2px solid var(--focus); outline-offset: 2px; }
.brand-mark { display: inline-flex; color: var(--primary); }
.brand-text { font-size: 18px; font-weight: 680; letter-spacing: -0.02em; line-height: 1; }
.sidebar-toggle { width: 30px; height: 30px; color: var(--text-3); }
.sidebar-toggle:hover { color: var(--text-1); background: var(--hover); }
.nav { display: flex; flex-direction: column; gap: 2px; }
.nav-label { font-size: 11px; color: var(--text-3); padding: 12px 10px 6px; letter-spacing: 0.04em; font-weight: 550; }
.nav-item {
  display: flex; align-items: center; gap: 10px; height: 38px; padding: 0 10px; border-radius: 6px;
  color: var(--text-2); text-decoration: none; font-size: 13.5px; font-weight: 500; border: 0; background: transparent;
  width: 100%; cursor: pointer; text-align: left; font-family: inherit; position: relative;
  transition: background-color 120ms ease, color 120ms ease;
}
.nav-item .app-icon { color: var(--text-3); transition: color 120ms ease; }
.nav-item:hover { background: var(--hover); color: var(--text-1); }
.nav-item:hover .app-icon { color: var(--text-2); }
.nav-item:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.nav-item.is-active { background: var(--nav-active-bg); color: var(--primary-strong); font-weight: 600; }
.nav-item.is-active .app-icon { color: var(--primary-strong); }
.nav-text { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
.nav-count { font-size: 12px; font-variant-numeric: tabular-nums; color: var(--text-3); font-weight: 500; padding-left: 6px; }
.nav-count.is-danger { color: var(--danger); }
.sidebar-spacer { flex: 1; min-height: 12px; }
.nav-secondary { border-top: 1px solid var(--border-subtle); padding-top: 4px; margin-top: 2px; }
.nav-secondary .nav-label { padding-top: 10px; }
.nav-logout { color: var(--text-3); }
.nav-logout:hover { color: var(--text-1); }
.sidebar-foot {
  display: flex; align-items: center; justify-content: space-between; gap: 8px; margin: 8px 2px 0;
  padding: 10px 8px 6px; border-top: 1px solid var(--border-subtle); min-height: 42px;
}
.engine-state { display: inline-flex; align-items: center; gap: 7px; font-size: 12px; color: var(--text-2); white-space: nowrap; }
.engine-dot { width: 7px; height: 7px; border-radius: 50%; background: var(--text-3); flex: none; }
.dot-ok .engine-dot { background: var(--success); }
.dot-warn .engine-dot { background: var(--warning); }
.dot-danger .engine-dot { background: var(--danger); }
.dot-idle .engine-dot { background: var(--text-3); }
.engine-speed { font-size: 11.5px; color: var(--text-2); font-variant-numeric: tabular-nums; white-space: nowrap; }
.is-collapsed { width: var(--sidebar-collapsed-w); padding-left: 8px; padding-right: 8px; }
.is-collapsed .brand-row { justify-content: center; flex-direction: column; height: auto; padding: 12px 0 8px; gap: 6px; }
.is-collapsed .brand-text, .is-collapsed .nav-text, .is-collapsed .nav-count, .is-collapsed .nav-label { display: none; }
.is-collapsed .nav-item { justify-content: center; padding: 0; height: 40px; }
.is-collapsed .sidebar-foot { flex-direction: column; justify-content: center; padding: 10px 0 6px; }
.lang-toggle {
  flex: none; height: 24px; min-width: 30px; padding: 0 6px; border: 1px solid var(--border-subtle); border-radius: 6px;
  background: transparent; color: var(--text-3); font-size: 11.5px; font-weight: 600; font-family: inherit; cursor: pointer; line-height: 1;
}
.lang-toggle:hover { color: var(--text-1); background: var(--hover); border-color: var(--border); }
.lang-toggle:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.is-collapsed .engine-text, .is-collapsed .engine-speed { display: none; }
.is-collapsed .sidebar-toggle { margin-top: 2px; }
</style>
