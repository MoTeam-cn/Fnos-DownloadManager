<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed } from 'vue';
import { VSnackbar } from 'vuetify/components';
import { mdiAlertCircleOutline, mdiAlertOutline, mdiCheckCircleOutline, mdiClose, mdiInformationOutline } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useUiStore } from '@/stores/ui';
import type { ToastTone } from '@/stores/ui';

const ui = useUiStore();
const toast = computed(() => ui.toast);

const ICONS: Record<ToastTone, string> = {
  default: mdiInformationOutline,
  success: mdiCheckCircleOutline,
  error: mdiAlertCircleOutline,
  warning: mdiAlertOutline,
};

function onModel(v: boolean): void { if (!v) ui.dismissToast(); }
function runAction(): void {
  const action = ui.toast?.action;
  ui.dismissToast();
  action?.();
}
</script>

<template>
  <VSnackbar
    v-if="toast" :key="toast.id" :model-value="true" :timeout="toast.duration"
    location="bottom center" @update:model-value="onModel"
  >
    <div class="app-toast" :class="`tone-${toast.tone}`">
      <AppIcon :path="ICONS[toast.tone]" :size="18" />
      <span class="toast-msg">{{ toast.message }}</span>
      <button v-if="toast.actionLabel" type="button" class="toast-action" @click="runAction">{{ toast.actionLabel }}</button>
      <button type="button" class="toast-close" :aria-label="$t('关闭提示')" @click="ui.dismissToast()">
        <AppIcon :path="mdiClose" :size="15" />
      </button>
    </div>
  </VSnackbar>
</template>

<style lang="scss">
.v-snackbar__wrapper {
  min-width: 0 !important; padding: 0 !important; background: transparent !important;
  box-shadow: none !important; border-radius: 8px !important;
}
.v-snackbar__content { padding: 0 !important; }
.app-toast {
  display: flex; align-items: center; gap: 9px; max-width: min(92vw, 560px); padding: 10px 10px 10px 13px;
  background: var(--toast-bg); color: var(--toast-fg); border-radius: 8px; font-size: 13px; line-height: 1.45;
  box-shadow: 0 8px 28px rgba(0, 0, 0, 0.24); border: 1px solid rgba(255, 255, 255, 0.08);
  animation: toast-in 160ms ease-out;
}
.app-toast > .app-icon { opacity: 0.95; flex: none; }
.tone-success > .app-icon { color: #7fe0b4; }
.tone-error > .app-icon { color: #ff9a90; }
.tone-warning > .app-icon { color: #f0c375; }
.toast-msg { min-width: 0; overflow-wrap: anywhere; }
.toast-action { border: 0; background: transparent; color: #9fe6d7; font-weight: 600; font-size: 12.5px; cursor: pointer; padding: 4px 6px; border-radius: 4px; flex: none; font-family: inherit; }
.toast-action:hover { background: rgba(255, 255, 255, 0.1); }
.toast-close { border: 0; background: transparent; color: inherit; opacity: 0.65; cursor: pointer; width: 26px; height: 26px; display: inline-flex; align-items: center; justify-content: center; border-radius: 4px; flex: none; }
.toast-close:hover { opacity: 1; background: rgba(255, 255, 255, 0.1); }
@media (max-width: 959px) {
  .v-snackbar { bottom: 64px !important; }
  .v-snackbar__wrapper { margin: 0 8px !important; }
}
@keyframes toast-in { from { opacity: 0; transform: translateY(6px); } to { opacity: 1; transform: none; } }
@media (prefers-reduced-motion: reduce) { .app-toast { animation: none; } }
</style>

