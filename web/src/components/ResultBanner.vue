<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed, ref, watch } from 'vue';
import { mdiAlertCircleOutline, mdiCheckCircleOutline, mdiChevronDown, mdiChevronUp, mdiClose } from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useUiStore } from '@/stores/ui';

const ui = useUiStore();
const expanded = ref(false);
const result = computed(() => ui.batchResult);

watch(() => ui.batchResult?.id, () => { expanded.value = false; });

const icon = computed(() => (result.value?.tone === 'success' ? mdiCheckCircleOutline : mdiAlertCircleOutline));
</script>

<template>
  <Transition name="result-fade">
    <div v-if="result" class="result-banner" :class="`tone-${result.tone}`" role="status" aria-live="polite">
      <div class="result-head">
        <AppIcon :path="icon" :size="18" class="result-icon" />
        <div class="result-text">
          <span class="result-title">{{ result.title }}</span>
          <span class="result-summary">{{ result.summary }}</span>
        </div>
        <button type="button" class="result-toggle" :aria-expanded="expanded" @click="expanded = !expanded">
          {{ expanded ? $t('收起明细') : $t('展开明细（{n}）', { n: result.items.length }) }}
          <AppIcon :path="expanded ? mdiChevronUp : mdiChevronDown" :size="16" />
        </button>
        <button type="button" class="icon-btn result-close" :aria-label="$t('关闭操作结果')" @click="ui.clearBatchResult()">
          <AppIcon :path="mdiClose" :size="16" />
        </button>
      </div>
      <div v-if="expanded" class="result-items">
        <div v-for="item in result.items" :key="item.gid + (item.ok ? 'ok' : 'fail')" class="result-item" :class="{ 'is-fail': !item.ok }">
          <AppIcon :path="item.ok ? mdiCheckCircleOutline : mdiAlertCircleOutline" :size="15" />
          <span class="result-item-name" :title="item.name">{{ item.name }}</span>
          <span class="result-item-msg">{{ item.message ?? (item.ok ? $t('成功') : $t('失败')) }}</span>
        </div>
      </div>
    </div>
  </Transition>
</template>

<style scoped lang="scss">
.result-banner { flex: none; margin-bottom: 10px; border: 1px solid var(--border); border-radius: 8px; background: var(--surface); overflow: hidden; }
.result-head { display: flex; align-items: center; gap: 8px; padding: 8px 8px 8px 12px; min-height: 42px; }
.result-icon { flex: none; }
.tone-success .result-icon { color: var(--success); }
.tone-warning .result-icon { color: var(--warning); }
.tone-danger .result-icon { color: var(--danger); }
.result-text { flex: 1; min-width: 0; display: flex; align-items: baseline; gap: 8px; flex-wrap: wrap; font-size: 12.5px; }
.result-title { font-weight: 600; color: var(--text-1); }
.result-summary { color: var(--text-2); }
.result-toggle { display: inline-flex; align-items: center; gap: 2px; flex: none; height: 28px; padding: 0 6px; border: 0; border-radius: 5px; background: transparent; color: var(--text-2); font-size: 12px; cursor: pointer; font-family: inherit; white-space: nowrap; }
.result-toggle:hover { background: var(--hover); color: var(--text-1); }
.result-toggle:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.result-close { width: 28px; height: 28px; flex: none; }
.result-items { border-top: 1px solid var(--border-subtle); padding: 5px 12px 8px; max-height: 210px; overflow-y: auto; }
.result-item { display: flex; align-items: center; gap: 7px; padding: 4px 0; font-size: 12px; color: var(--text-2); min-width: 0; }
.result-item > .app-icon { color: var(--success); flex: none; }
.result-item.is-fail > .app-icon { color: var(--danger); }
.result-item-name { flex: 1 1 40%; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; color: var(--text-1); }
.result-item-msg { flex: 0 1 auto; color: var(--text-3); text-align: right; }
.result-item.is-fail .result-item-msg { color: var(--danger); }
.result-fade-enter-active, .result-fade-leave-active { transition: opacity 130ms ease; }
.result-fade-enter-from, .result-fade-leave-to { opacity: 0; }
@media (max-width: 600px) {
  .result-text { flex-direction: column; gap: 1px; align-items: flex-start; }
  .result-toggle { font-size: 0; gap: 0; padding: 0 4px; }
  .result-toggle .app-icon { width: 20px; height: 20px; }
}
@media (prefers-reduced-motion: reduce) { .result-fade-enter-active, .result-fade-leave-active { transition: none; } }
</style>

