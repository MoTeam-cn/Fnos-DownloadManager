<script setup lang="ts">
withDefaults(defineProps<{ size?: number }>(), { size: 26 });
</script>

<template>
  <svg class="brand-logo" :width="size" :height="size" viewBox="0 0 1024 1024" aria-hidden="true" focusable="false">
    <path class="brand-logo-tile" d="M512 0C762 0 875 0 950 74S1024 262 1024 512 1024 875 950 950 762 1024 512 1024 149 1024 74 950 0 762 0 512 0 149 74 74 262 0 512 0Z" />
    <path class="brand-logo-glyph" d="M118 828V186Q118 134 170 134H271L512 413 753 134H854Q906 134 906 186V828L722 716V432L536 650Q512 678 488 650L302 432V716Z" />
    <path class="brand-logo-glyph" d="M390 651L512 788 634 651V765L535 877Q512 902 489 877L390 765Z" />
  </svg>
</template>

<style scoped lang="scss">
.brand-logo { display: block; flex: none; }
.brand-logo-tile { fill: var(--logo-tile); }
.brand-logo-glyph { fill: var(--logo-glyph); }
</style>
