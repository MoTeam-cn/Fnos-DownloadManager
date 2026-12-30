<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue';
import { useTheme } from 'vuetify';
import { VApp } from 'vuetify/components';
import { useRoute, useRouter } from 'vue-router';
import AppShell from '@/components/AppShell.vue';
import ToastHost from '@/components/ToastHost.vue';
import { useAuthStore } from '@/stores/auth';
import { useUiStore } from '@/stores/ui';
import { useTasksStore } from '@/stores/tasks';
import { useSettingsStore } from '@/stores/settings';
import { useTokensStore } from '@/stores/tokens';

const auth = useAuthStore();
const ui = useUiStore();
const tasks = useTasksStore();
const settings = useSettingsStore();
const tokens = useTokensStore();
const theme = useTheme();
const route = useRoute();
const router = useRouter();

const media = window.matchMedia('(prefers-color-scheme: dark)');
const systemDark = ref(media.matches);
const resolvedTheme = computed<'light' | 'dark'>(() => (ui.themePref === 'system' ? (systemDark.value ? 'dark' : 'light') : ui.themePref));

function onMediaChange(e: MediaQueryListEvent): void { systemDark.value = e.matches; }

watch(resolvedTheme, (value) => {
  document.documentElement.dataset.theme = value;
  document.documentElement.style.colorScheme = value;
  theme.global.name.value = value;
}, { immediate: true });

watch(() => ui.density, (value) => {
  document.documentElement.dataset.density = value;
}, { immediate: true });

watch(() => auth.isAuthed, async (authed) => {
  if (authed) {
    await tasks.start();
    await settings.load(true);
    void tokens.load(true);
    return;
  }
  tasks.stop();
  settings.reset();
  tokens.reset();
  ui.resetTransient();
  // 会话被其他标签登出、refresh 失效或主动退出后，受保护页面回到登录（或初始化）页。
  if (auth.ready && !route.meta.public) {
    const redirect = route.fullPath && route.fullPath !== '/downloads' ? route.fullPath : undefined;
    await router.replace(auth.needsSetup ? { name: 'setup' } : { name: 'login', query: redirect ? { redirect } : {} });
  }
}, { immediate: true });

onMounted(() => { media.addEventListener('change', onMediaChange); });
onBeforeUnmount(() => { media.removeEventListener('change', onMediaChange); });
</script>

<template>
  <VApp class="modl-app">
    <AppShell />
    <ToastHost />
  </VApp>
</template>

