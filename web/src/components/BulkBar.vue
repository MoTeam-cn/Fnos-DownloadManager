<script setup lang="ts">
import { t as tr } from '@/i18n';
import { computed } from 'vue';
import {
  mdiCheck, mdiClose, mdiDeleteOutline, mdiLoading, mdiPause, mdiPlay, mdiRestart, mdiTrashCanOutline,
} from '@mdi/js';
import AppIcon from '@/components/AppIcon.vue';
import { useTasksStore } from '@/stores/tasks';
import { useTaskActions } from '@/composables/useTaskActions';
import type { TaskView } from '@/types/api';

const props = defineProps<{ view: TaskView }>();
const tasks = useTasksStore();
const actions = useTaskActions();

const count = computed(() => tasks.selected.length);
const blocked = computed(() => !tasks.canMutate || tasks.bulkBusy);
const removeLabel = computed(() => (props.view === 'completed' ? tr('清除记录') : tr('移除')));
</script>

<template>
  <Transition name="bulk-fade">
    <div v-if="count > 0" class="bulk-bar" role="region" :aria-label="$t('批量操作')" :aria-busy="tasks.bulkBusy">
      <div class="bulk-count" aria-live="polite">
        <span class="bulk-check"><AppIcon :path="mdiCheck" :size="12" /></span>
        {{ $t('已选') }} <b>{{ count }}</b> {{ $t('项') }}
        <AppIcon v-if="tasks.bulkBusy" :path="mdiLoading" :size="14" class="icon-spin bulk-busy" />
      </div>
      <div class="bulk-actions">
        <template v-if="view === 'downloads'">
          <button type="button" class="bulk-btn" :disabled="blocked" @click="actions.bulkPause()"><AppIcon :path="mdiPause" :size="16" /> {{ $t('暂停') }}</button>
          <button type="button" class="bulk-btn" :disabled="blocked" @click="actions.bulkResume()"><AppIcon :path="mdiPlay" :size="16" /> {{ $t('继续') }}</button>
        </template>
        <template v-else-if="view === 'failed'">
          <button type="button" class="bulk-btn" :disabled="blocked" @click="actions.bulkRetry()"><AppIcon :path="mdiRestart" :size="16" /> {{ $t('重试') }}</button>
        </template>
        <button type="button" class="bulk-btn" :disabled="blocked" @click="actions.bulkRequestDelete('remove')">
          <AppIcon :path="mdiDeleteOutline" :size="16" /> {{ removeLabel }}
        </button>
        <button type="button" class="bulk-btn bulk-btn--danger" :disabled="blocked" @click="actions.bulkRequestDelete('delete')">
          <AppIcon :path="mdiTrashCanOutline" :size="16" /> {{ $t('删除任务和文件…') }}
        </button>
        <span class="bulk-sep" aria-hidden="true" />
        <button type="button" class="bulk-btn bulk-btn--clear" @click="tasks.clearSelection()"><AppIcon :path="mdiClose" :size="15" /> {{ $t('清除选择') }}</button>
      </div>
    </div>
  </Transition>
</template>

<style scoped lang="scss">
.bulk-bar {
  flex: none; display: flex; align-items: center; gap: 10px 14px; flex-wrap: wrap;
  min-height: 44px; padding: 5px 8px 5px 12px; margin-bottom: 10px;
  background: var(--primary-tint); border: 1px solid var(--primary-border); border-radius: 8px;
}
.bulk-count { display: inline-flex; align-items: center; gap: 6px; font-size: 12.5px; color: var(--primary-strong); font-weight: 500; white-space: nowrap; }
.bulk-count b { font-weight: 680; font-variant-numeric: tabular-nums; }
.bulk-check { width: 17px; height: 17px; border-radius: 4px; background: var(--primary); color: #fff; display: inline-flex; align-items: center; justify-content: center; }
.bulk-busy { margin-left: 2px; }
.bulk-actions { display: flex; align-items: center; gap: 2px; flex-wrap: wrap; margin-left: auto; }
.bulk-btn {
  display: inline-flex; align-items: center; gap: 5px; height: 30px; padding: 0 9px; border: 0; border-radius: 5px;
  background: transparent; color: var(--text-1); font-size: 12.5px; font-weight: 550; cursor: pointer; font-family: inherit; white-space: nowrap;
}
.bulk-btn .app-icon { color: var(--text-2); }
.bulk-btn:hover:not(:disabled) { background: var(--hover-strong); }
.bulk-btn:focus-visible { outline: 2px solid var(--focus); outline-offset: 1px; }
.bulk-btn:disabled { opacity: 0.45; cursor: default; }
.bulk-btn--danger { color: var(--danger); }
.bulk-btn--danger .app-icon { color: var(--danger); }
.bulk-btn--danger:hover:not(:disabled) { background: var(--danger-bg); }
.bulk-btn--clear { color: var(--text-2); }
.bulk-sep { width: 1px; height: 18px; background: var(--primary-border); margin: 0 4px; }
.bulk-fade-enter-active, .bulk-fade-leave-active { transition: opacity 120ms ease; }
.bulk-fade-enter-from, .bulk-fade-leave-to { opacity: 0; }
@media (max-width: 720px) {
  .bulk-bar { padding: 6px 6px 6px 10px; gap: 4px 8px; }
  .bulk-actions { margin-left: 0; width: 100%; overflow-x: auto; flex-wrap: nowrap; padding-bottom: 1px; }
  .bulk-btn { height: 36px; }
}
@media (prefers-reduced-motion: reduce) { .bulk-fade-enter-active, .bulk-fade-leave-active { transition: none; } }
</style>

