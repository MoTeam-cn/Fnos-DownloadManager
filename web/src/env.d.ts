/// <reference types="vue" />

declare module '*.vue' {
  import type { DefineComponent } from 'vue';
  const component: DefineComponent<Record<string, unknown>, Record<string, unknown>, unknown>;
  export default component;
}

declare const __MODL_DEFAULT_API_MODE__: 'mock' | 'http';

interface Window {
  __MODL_API_MODE__?: 'mock' | 'http';
}
