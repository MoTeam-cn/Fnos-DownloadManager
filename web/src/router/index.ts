import { locale, t as tr } from '@/i18n';
import { watch } from 'vue';
import { createRouter, createWebHistory } from 'vue-router';
import type { RouteRecordRaw } from 'vue-router';
import { useAuthStore } from '@/stores/auth';

declare module 'vue-router' {
  interface RouteMeta {
    title?: string;
    public?: boolean;
    view?: 'downloads' | 'completed' | 'failed';
  }
}

const routes: RouteRecordRaw[] = [
  { path: '/', redirect: '/downloads' },
  { path: '/downloads', name: 'downloads', component: () => import('@/views/TasksView.vue'), meta: { title: '下载', view: 'downloads' } },
  { path: '/completed', name: 'completed', component: () => import('@/views/TasksView.vue'), meta: { title: '已完成', view: 'completed' } },
  { path: '/failed', name: 'failed', component: () => import('@/views/TasksView.vue'), meta: { title: '失败', view: 'failed' } },
  { path: '/settings', name: 'settings', component: () => import('@/views/SettingsView.vue'), meta: { title: '设置' } },
  { path: '/rpc', name: 'rpc', component: () => import('@/views/RpcView.vue'), meta: { title: 'RPC 凭据' } },
  { path: '/about', name: 'about', component: () => import('@/views/AboutView.vue'), meta: { title: '关于' } },
  { path: '/login', name: 'login', component: () => import('@/views/LoginView.vue'), meta: { title: '登录', public: true } },
  { path: '/setup', name: 'setup', component: () => import('@/views/SetupView.vue'), meta: { title: '初始化管理员', public: true } },
  { path: '/:pathMatch(.*)*', redirect: '/downloads' },
];

const router = createRouter({
  history: createWebHistory(),
  routes,
  scrollBehavior(_to, _from, savedPosition) {
    return savedPosition ?? { top: 0 };
  },
});

router.beforeEach(async (to) => {
  const auth = useAuthStore();
  await auth.bootstrap();
  const needsSetup = auth.needsSetup;
  if (to.meta.public) {
    if (needsSetup && to.name !== 'setup') return { name: 'setup' };
    if (!needsSetup && to.name === 'setup') return auth.isAuthed ? { name: 'downloads' } : { name: 'login' };
    if (!needsSetup && to.name === 'login' && auth.isAuthed) {
      const redirect = typeof to.query.redirect === 'string' && to.query.redirect.startsWith('/') ? to.query.redirect : '/downloads';
      return redirect;
    }
    return true;
  }
  if (needsSetup) return { name: 'setup' };
  if (!auth.isAuthed) {
    const redirect = to.fullPath !== '/' && to.fullPath !== '/downloads' ? to.fullPath : undefined;
    return { name: 'login', query: redirect ? { redirect } : {} };
  }
  return true;
});

function applyDocumentTitle(): void {
  const title = router.currentRoute.value.meta.title;
  document.title = title ? `${tr(title)} · MoDL` : 'MoDL';
}

router.afterEach(() => { applyDocumentTitle(); });
watch(locale, () => { applyDocumentTitle(); });

export default router;

