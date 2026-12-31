<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { RouterLink, RouterView, useRoute, useRouter } from 'vue-router';
import { VNavigationDrawer } from 'vuetify/components';
import { mdiAlertCircleOutline, mdiCheckCircleOutline, mdiMenu, mdiPlus, mdiTrayArrowDown } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import AppSidebar from '@/components/AppSidebar.vue';
import BrandLogo from '@/components/BrandLogo.vue';
import StateBanners from '@/components/StateBanners.vue';
import TaskDrawer from '@/components/TaskDrawer.vue';
import NewTaskDialog from '@/components/NewTaskDialog.vue';
import DeleteTaskDialog from '@/components/DeleteTaskDialog.vue';
import DiagnosticsDialog from '@/components/DiagnosticsDialog.vue';
import MagnetConfirmDialog from '@/components/MagnetConfirmDialog.vue';
import { useAuthStore } from '@/stores/auth';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const tasks = useTasksStore();
const settings = useSettingsStore();
const ui = useUiStore();

const isPublic = computed(() => route.meta.public === true);
const isTasksView = computed(() => !!route.meta.view);
const diagnosticsOpen = ref(false);
const embedded = (() => { try { return window.self !== window.top; } catch { return true; } })();

const tabs = computed(() => [
  { name: 'downloads', to: '/downloads', label: tr('下载'), icon: mdiTrayArrowDown },
  { name: 'completed', to: '/completed', label: tr('已完成'), icon: mdiCheckCircleOutline },
  { name: 'failed', to: '/failed', label: tr('失败'), icon: mdiAlertCircleOutline },
]);

const createBlockReason = computed(() => {
  if (tasks.connection === 'disconnected') return tr('与 NAS 的连接已断开，暂时无法新建任务');
  if (tasks.status === 'error') return tr('任务列表加载失败，请先重试加载');
  if (tasks.status === 'loading' || tasks.status === 'idle') return tr('正在加载任务列表…');
  if (tasks.engineBlocked) return tasks.engine?.restarting ? tr('下载引擎正在重启，暂时无法新建任务') : tr('下载引擎未就绪，暂时无法新建任务');
  if (!settings.hasDirs) return tr('尚未授权下载目录，请先在设置页用「从飞牛选择目录」授权');
  return '';
});

function openNewTask(): void {
  if (createBlockReason.value) { ui.pushToast(createBlockReason.value, { tone: 'warning' }); return; }
  ui.openNewTask();
}

function openDiagnostics(): void {
  ui.setMobileNav(false);
  diagnosticsOpen.value = true;
}

function isTypingTarget(el: EventTarget | null): boolean {
  const node = el as HTMLElement | null;
  if (!node) return false;
  const tag = node.tagName;
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT' || node.isContentEditable === true;
}

function anyOverlayOpen(): boolean {
  return !!document.querySelector('.v-overlay-container .v-overlay--active');
}

function onGlobalKeydown(event: KeyboardEvent): void {
  if (isPublic.value) return;
  const target = event.target as HTMLElement | null;
  const typing = isTypingTarget(target);
  if (event.key === 'Escape') {
    if (anyOverlayOpen()) return;
    if (route.query.task) return; // TaskDrawer 自己处理（capture 阶段）
    if (typing) { target?.blur(); return; }
    if (tasks.selected.length) { tasks.clearSelection(); return; }
    return;
  }
  if (anyOverlayOpen()) return;
  if (route.query.task) return; // 抽屉打开时，单键快捷键不生效
  const mod = event.ctrlKey || event.metaKey;
  if (event.altKey) return;
  if (mod && !event.shiftKey && event.key.toLowerCase() === 'a') {
    if (typing || !isTasksView.value) return;
    event.preventDefault();
    tasks.selectAllVisible(tasks.visibleTasks.map((t) => t.gid));
    return;
  }
  if (typing || mod) return;
  if (event.key === 'n' || event.key === 'N') {
    event.preventDefault();
    openNewTask();
    return;
  }
  if (event.key === '/') {
    event.preventDefault();
    if (isTasksView.value) ui.requestSearchFocus();
    else void router.push({ name: 'downloads' }).then(() => setTimeout(() => ui.requestSearchFocus(), 80));
  }
}

watch(() => route.fullPath, () => { if (ui.mobileNavOpen) ui.setMobileNav(false); });

onMounted(() => {
  window.addEventListener('keydown', onGlobalKeydown);
  window.addEventListener('modl:open-diagnostics', openDiagnostics);
});
onBeforeUnmount(() => {
  window.removeEventListener('keydown', onGlobalKeydown);
  window.removeEventListener('modl:open-diagnostics', openDiagnostics);
});
</script>

<template>
  <div class="shell" :class="{ 'is-embedded': embedded, 'is-collapsed': ui.sidebarCollapsed, 'is-public': isPublic }">
    <template v-if="isPublic">
      <div class="auth-wrap"><RouterView /></div>
    </template>

    <template v-else>
      <AppSidebar class="sidebar-desktop" @diagnostics="openDiagnostics" />

      <VNavigationDrawer
        v-model="ui.mobileNavOpen" location="start" temporary :width="272" class="mobile-drawer"
        :aria-label="$t('导航菜单')"
      >
        <AppSidebar mobile @navigate="ui.setMobileNav(false)" @diagnostics="openDiagnostics" />
      </VNavigationDrawer>

      <div class="main-col">
        <header class="mobile-bar">
          <button type="button" class="icon-btn mobile-menu" :aria-label="$t('打开导航菜单')" @click="ui.setMobileNav(true)">
            <AppIcon :path="mdiMenu" :size="22" />
          </button>
          <RouterLink to="/downloads" class="mobile-brand-mark" :aria-label="$t('MoDL 首页')" @click="ui.setMobileNav(false)">
            <BrandLogo :size="24" />
          </RouterLink>
          <span class="mobile-page-title">{{ route.meta.title ? $t(route.meta.title) : 'MoDL' }}</span>
          <span class="mobile-bar-spacer" />
          <button
            v-if="isTasksView" type="button" class="btn btn--primary mobile-new"
            :disabled="!!createBlockReason" :title="createBlockReason || tr('新建任务（N）')" @click="openNewTask"
          >
            <AppIcon :path="mdiPlus" :size="17" /> {{ $t('新建') }}
          </button>
        </header>

        <StateBanners />

        <RouterView v-slot="{ Component }">
          <component :is="Component" :key="route.name ?? route.path" />
        </RouterView>

        <nav class="mobile-tabs" :aria-label="$t('主要页面')">
          <RouterLink
            v-for="tab in tabs" :key="tab.name" :to="tab.to" class="mtab"
            :class="{ 'is-active': route.name === tab.name }"
            :aria-current="route.name === tab.name ? 'page' : undefined"
          >
            <AppIcon :path="tab.icon" :size="21" />
            <span>{{ tab.label }}</span>
          </RouterLink>
        </nav>
      </div>

      <TaskDrawer v-if="auth.isAuthed" />
      <NewTaskDialog v-if="auth.isAuthed" />
      <DeleteTaskDialog v-if="auth.isAuthed" />
      <DiagnosticsDialog v-if="auth.isAuthed" v-model="diagnosticsOpen" />
      <MagnetConfirmDialog v-if="auth.isAuthed" />
    </template>
  </div>
</template>

<style scoped lang="scss">
.shell { height: 100%; display: flex; background: var(--bg); color: var(--text-1); overflow: hidden; }
.sidebar-desktop { display: flex; }
.main-col { flex: 1; min-width: 0; min-height: 0; display: flex; flex-direction: column; overflow: hidden; }
.auth-wrap { flex: 1; min-height: 0; overflow-y: auto; display: flex; }
.mobile-bar { display: none; }
.mobile-tabs { display: none; }
.is-embedded .main-col { /* iframe 内减少外层留白由页面 padding 处理 */ }

@media (max-width: 959px) {
  .sidebar-desktop { display: none; }
  .mobile-bar {
    flex: none; display: flex; align-items: center; gap: 4px; height: 50px; padding: 0 8px 0 4px;
    background: var(--surface); border-bottom: 1px solid var(--border-subtle);
  }
  .mobile-menu { width: 40px; height: 40px; color: var(--text-2); }
  .mobile-brand-mark { display: inline-flex; color: var(--primary); margin: 0 4px 0 0; border-radius: 6px; }
  .mobile-page-title { font-size: 15px; font-weight: 640; letter-spacing: -0.01em; color: var(--text-1); }
  .mobile-bar-spacer { flex: 1; }
  .mobile-new { height: 32px; padding: 0 10px 0 8px; font-size: 12.5px; gap: 3px; }
  .mobile-tabs {
    flex: none; display: flex; align-items: stretch; height: calc(56px + env(safe-area-inset-bottom));
    padding-bottom: env(safe-area-inset-bottom); background: var(--surface); border-top: 1px solid var(--border);
  }
  .mtab {
    flex: 1; display: flex; flex-direction: column; align-items: center; justify-content: center; gap: 2px;
    text-decoration: none; color: var(--text-3); font-size: 10.5px; font-weight: 500; letter-spacing: 0.01em;
    min-height: 44px; -webkit-tap-highlight-color: transparent;
  }
  .mtab.is-active { color: var(--primary-strong); font-weight: 600; }
  .mtab:focus-visible { outline: 2px solid var(--focus); outline-offset: -3px; }
}
</style>

<style lang="scss">
.mobile-drawer { background: var(--sidebar-bg) !important; }
.mobile-drawer .v-navigation-drawer__content { background: var(--sidebar-bg); }
</style>
