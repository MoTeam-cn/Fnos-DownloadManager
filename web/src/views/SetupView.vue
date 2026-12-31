<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, onMounted, reactive, ref } from 'vue';
import { useRouter } from 'vue-router';
import { mdiAlertCircleOutline, mdiEyeOffOutline, mdiEyeOutline, mdiLoading } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import BrandLogo from '@/components/BrandLogo.vue';
import { useAuthStore } from '@/stores/auth';
import { useUiStore } from '@/stores/ui';
import { getApi } from '@/services';

const router = useRouter();
const auth = useAuthStore();
const ui = useUiStore();

const password = ref('');
const confirm = ref('');
const showPw = ref(false);
const error = ref('');
const errors = reactive({ password: '', confirm: '' });
const pwRef = ref<HTMLInputElement | null>(null);
const confirmRef = ref<HTMLInputElement | null>(null);

const busy = computed(() => auth.loading);
const isMock = computed(() => getApi().kind === 'mock');

const strength = computed(() => {
  const p = password.value;
  if (!p) return 0;
  let score = 0;
  if (p.length >= 8) score += 1;
  if (p.length >= 12) score += 1;
  if (/[a-zA-Z]/.test(p) && /\d/.test(p)) score += 1;
  if (/[^a-zA-Z0-9]/.test(p) || (/[a-z]/.test(p) && /[A-Z]/.test(p))) score += 1;
  return Math.max(1, Math.min(4, score));
});
const strengthLabel = computed(() => ['', tr('较弱'), tr('一般'), tr('良好'), tr('强')][strength.value] ?? '');
const strengthClass = computed(() => ['', 'on-weak', 'on-fair', 'on-good', 'on-strong'][strength.value] ?? '');
const longEnough = computed(() => password.value.length >= 8);

function clearError(): void { error.value = ''; errors.password = ''; errors.confirm = ''; }

async function submit(): Promise<void> {
  if (busy.value) return;
  clearError();
  if (!password.value) errors.password = tr('请设置管理员密码。');
  else if (password.value.length < 8) errors.password = tr('密码至少需要 8 个字符。');
  if (!confirm.value) errors.confirm = tr('请再次输入密码。');
  else if (confirm.value !== password.value) errors.confirm = tr('两次输入的密码不一致，请重新检查。');
  if (errors.password) { pwRef.value?.focus(); return; }
  if (errors.confirm) { confirmRef.value?.focus(); return; }

  const ok = await auth.setupAndLogin(password.value);
  if (ok) {
    password.value = '';
    confirm.value = '';
    ui.pushToast(tr('管理员已创建，已登录'), { tone: 'success' });
    await router.replace('/downloads');
  } else {
    error.value = auth.error ?? tr('初始化失败，请稍后重试。');
  }
}

onMounted(() => { void pwRef.value?.focus(); });
</script>

<template>
  <div class="auth-page">
    <div class="auth-card">
      <div class="auth-brand">
        <span class="auth-logo" aria-hidden="true">
          <BrandLogo :size="30" />
        </span>
        <span class="auth-brand-name">MoDL</span>
        <span class="auth-brand-sub">{{ $t('fnOS 下载器 · 首次安装') }}</span>
      </div>

      <span class="auth-kicker">{{ $t('首次安装') }}</span>
      <h1 class="auth-title">{{ $t('创建管理员密码') }}</h1>
      <p class="auth-desc">{{ $t('这是第一次启动 MoDL。设置管理员密码后即可登录管理端，管理下载任务、设置与 RPC 凭据。') }}</p>

      <form novalidate @submit.prevent="submit">
        <div class="auth-field">
          <label for="setup-password" class="auth-label">{{ $t('管理员密码') }}</label>
          <div class="auth-input-wrap">
            <input
              id="setup-password" ref="pwRef" v-model="password" :type="showPw ? 'text' : 'password'"
              class="auth-input" :class="{ 'is-invalid': !!errors.password }" :placeholder="$t('至少 8 个字符')"
              autocomplete="new-password" autocapitalize="off" spellcheck="false"
              :aria-invalid="!!errors.password" :aria-describedby="errors.password ? 'setup-pw-error' : 'setup-rules'" :disabled="busy"
              @input="clearError"
            />
            <button type="button" class="icon-btn auth-eye" :aria-label="showPw ? tr('隐藏密码') : tr('显示密码')" :title="showPw ? tr('隐藏密码') : tr('显示密码')" @click="showPw = !showPw">
              <AppIcon :path="showPw ? mdiEyeOffOutline : mdiEyeOutline" :size="18" />
            </button>
          </div>
          <div v-if="password" class="pw-strength" aria-live="polite">
            <span class="pw-bars">
              <span v-for="i in 4" :key="i" :class="i <= strength ? strengthClass : ''" />
            </span>
            <span class="pw-strength-label">{{ $t('强度：{level}', { level: strengthLabel }) }}</span>
          </div>
          <ul id="setup-rules" class="setup-rules">
            <li :class="{ 'rule-ok': longEnough }"><span class="rule-dot" />{{ $t('至少 8 个字符') }}</li>
            <li>{{ $t('建议混合大小写字母、数字或符号') }}</li>
          </ul>
          <p v-if="errors.password" id="setup-pw-error" class="field-error" role="alert">{{ errors.password }}</p>
        </div>

        <div class="auth-field">
          <label for="setup-confirm" class="auth-label">{{ $t('确认密码') }}</label>
          <div class="auth-input-wrap">
            <input
              id="setup-confirm" ref="confirmRef" v-model="confirm" :type="showPw ? 'text' : 'password'"
              class="auth-input auth-input--plain" :class="{ 'is-invalid': !!errors.confirm }" :placeholder="$t('再次输入管理员密码')"
              autocomplete="new-password" autocapitalize="off" spellcheck="false"
              :aria-invalid="!!errors.confirm" :aria-describedby="errors.confirm ? 'setup-confirm-error' : undefined" :disabled="busy"
              @input="clearError"
            />
          </div>
          <p v-if="errors.confirm" id="setup-confirm-error" class="field-error" role="alert">{{ errors.confirm }}</p>
        </div>

        <div v-if="error" class="auth-error" role="alert">
          <AppIcon :path="mdiAlertCircleOutline" :size="16" /><span>{{ error }}</span>
        </div>

        <button type="submit" class="btn btn--primary auth-submit" :disabled="busy">
          <AppIcon v-if="busy" :path="mdiLoading" :size="16" class="icon-spin" />
          {{ busy ? $t('正在创建…') : $t('创建管理员并开始') }}
        </button>
      </form>

      <p class="auth-note">
        <strong>{{ $t('说明：') }}</strong>{{ $t('MoDL 不会索取飞牛 NAS 的登录凭据或路径。创建完成后可在设置页用「从飞牛选择目录」打开 fnOS 原生弹窗授权，也可在 fnOS 应用设置里添加。') }}
      </p>
      <p v-if="isMock" class="auth-note">
        <strong>{{ $t('原型提示：') }}</strong>{{ $t('这是本地 mock 环境，密码只保存在当前浏览器；任意 8 位以上密码都会被视为管理员密码。') }}
      </p>
      <p class="auth-foot">{{ $t('此密码用于登录 MoDL 管理端；忘记后只能重置数据重新初始化。请妥善保管。') }}</p>
    </div>
    <p class="auth-copyright">{{ $t('MoDL · S0.5 前端原型 · 首次安装向导') }}</p>
  </div>
</template>
