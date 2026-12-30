<script setup lang="ts">
import { computed, onMounted, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { mdiAlertCircleOutline, mdiEyeOffOutline, mdiEyeOutline, mdiLoading } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import AppCheck from '@/components/AppCheck.vue';
import { useAuthStore } from '@/stores/auth';
import { useUiStore } from '@/stores/ui';
import { getApi } from '@/services';

const route = useRoute();
const router = useRouter();
const auth = useAuthStore();
const ui = useUiStore();

const password = ref('');
const remember = ref(true);
const showPw = ref(false);
const error = ref('');
const inputRef = ref<HTMLInputElement | null>(null);

const busy = computed(() => auth.loading);
const isMock = computed(() => getApi().kind === 'mock');

function redirectTarget(): string {
  const target = route.query.redirect;
  if (typeof target === 'string' && target.startsWith('/') && !target.startsWith('//')) return target;
  return '/downloads';
}

async function submit(): Promise<void> {
  if (busy.value) return;
  error.value = '';
  if (!password.value) {
    error.value = '请输入管理员密码。';
    inputRef.value?.focus();
    return;
  }
  const ok = await auth.login(password.value, remember.value);
  if (ok) {
    password.value = '';
    ui.pushToast('登录成功', { tone: 'success', duration: 1800 });
    await router.replace(redirectTarget());
  } else {
    error.value = auth.error ?? '密码不正确，请重试。';
    password.value = '';
    inputRef.value?.focus();
  }
}

onMounted(() => { void inputRef.value?.focus(); });
</script>

<template>
  <div class="auth-page">
    <div class="auth-card">
      <div class="auth-brand">
        <span class="auth-logo" aria-hidden="true">
          <svg viewBox="0 0 32 32" width="30" height="30"><rect width="32" height="32" rx="7" fill="currentColor" /><path d="M16 7v12m0 0 4.6-4.6M16 19l-4.6-4.6M8.5 24.5h15" fill="none" stroke="#fff" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" /></svg>
        </span>
        <span class="auth-brand-name">MoDL</span>
        <span class="auth-brand-sub">fnOS 下载器 · 管理端</span>
      </div>

      <h1 class="auth-title">登录管理端</h1>
      <p class="auth-desc">输入管理员密码，管理下载任务、设置与 RPC 凭据。</p>

      <form novalidate @submit.prevent="submit">
        <div class="auth-field">
          <label for="login-password" class="auth-label">管理员密码</label>
          <div class="auth-input-wrap">
            <input
              id="login-password" ref="inputRef" v-model="password" :type="showPw ? 'text' : 'password'"
              class="auth-input" :class="{ 'is-invalid': !!error }" placeholder="输入管理员密码"
              autocomplete="current-password" autocapitalize="off" spellcheck="false"
              :aria-invalid="!!error" :aria-describedby="error ? 'login-error' : undefined" :disabled="busy"
              @input="error = ''"
            />
            <button type="button" class="icon-btn auth-eye" :aria-label="showPw ? '隐藏密码' : '显示密码'" :title="showPw ? '隐藏密码' : '显示密码'" @click="showPw = !showPw">
              <AppIcon :path="showPw ? mdiEyeOffOutline : mdiEyeOutline" :size="18" />
            </button>
          </div>
        </div>

        <div v-if="error" id="login-error" class="auth-error" role="alert">
          <AppIcon :path="mdiAlertCircleOutline" :size="16" /><span>{{ error }}</span>
        </div>

        <div class="auth-row">
          <label class="auth-remember">
            <AppCheck v-model="remember" label="记住此设备" />
            <span>记住此设备</span>
          </label>
          <span class="auth-hint">保持登录 30 天</span>
        </div>

        <button type="submit" class="btn btn--primary auth-submit" :disabled="busy">
          <AppIcon v-if="busy" :path="mdiLoading" :size="16" class="icon-spin" />
          {{ busy ? '正在登录…' : '登录' }}
        </button>
      </form>

      <p v-if="isMock" class="auth-note">
        <strong>原型提示：</strong>首次打开会自动登录；退出后，输入任意 4 位以上密码即可重新登录。想体验首次安装向导，请到「关于 → 原型演示工具 → 重置为首次安装」。
      </p>

      <p class="auth-foot">直接端口 WebUI 与 fnOS 面板内嵌页共用同一份界面。访问令牌只保存在内存中，刷新令牌保存 30 天且可随时退出撤销；不使用 Cookie。</p>
    </div>
    <p class="auth-copyright">MoDL · S0.5 前端原型 · 管理端不提供未鉴权的服务状态接口</p>
  </div>
</template>

