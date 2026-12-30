<script setup lang="ts">
withDefaults(defineProps<{ path: string; size?: number | string }>(), { size: 20 });
</script>

<template>
  <svg class="app-icon" :width="size" :height="size" viewBox="0 0 24 24" aria-hidden="true" focusable="false">
    <path :d="path" fill="currentColor" />
  </svg>
</template>

<style scoped>
.app-icon { display: block; flex: none; }
</style>

