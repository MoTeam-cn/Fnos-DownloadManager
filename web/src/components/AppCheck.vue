<script setup lang="ts">
import { mdiCheck, mdiMinus } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';

withDefaults(defineProps<{ modelValue: boolean; label: string; indeterminate?: boolean; disabled?: boolean }>(), {
  indeterminate: false, disabled: false,
});
const emit = defineEmits<{ (e: 'update:modelValue', value: boolean): void }>();
</script>

<template>
  <button
    type="button" class="app-check" role="checkbox" :aria-checked="indeterminate ? 'mixed' : modelValue ? 'true' : 'false'"
    :aria-label="label" :disabled="disabled" :class="{ 'is-checked': indeterminate || modelValue }"
    @click="emit('update:modelValue', !modelValue)"
  >
    <AppIcon v-if="indeterminate" :path="mdiMinus" :size="13" />
    <AppIcon v-else-if="modelValue" :path="mdiCheck" :size="13" />
  </button>
</template>

<style scoped>
.app-check {
  position: relative; width: 26px; height: 26px; display: inline-flex; align-items: center; justify-content: center; padding: 0;
  background: transparent; border: 0; cursor: pointer; border-radius: 5px; color: #fff; flex: none;
}
.app-check::before {
  content: ''; position: absolute; left: 50%; top: 50%; transform: translate(-50%, -50%);
  width: 16px; height: 16px; border: 1.5px solid var(--check-border); border-radius: 4px;
  background: var(--surface); box-sizing: border-box; transition: background-color 100ms ease, border-color 100ms ease;
}
.app-check.is-checked { background: transparent; border: 0; }
.app-check.is-checked::before { background: var(--primary); border-color: var(--primary); }
.app-check.is-checked .app-icon { position: relative; z-index: 1; }
.app-check:hover::before { border-color: var(--primary); }
.app-check:hover.is-checked::before { background: var(--primary-strong); border-color: var(--primary-strong); }
.app-check:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.app-check:disabled { opacity: 0.5; cursor: default; }
@media (pointer: coarse) { .app-check { width: 36px; height: 36px; } }
</style>
