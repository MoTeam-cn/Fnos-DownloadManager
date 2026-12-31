import 'vue';

declare module 'vue' {
  interface ComponentCustomProperties {
    $t: (source: string, params?: Record<string, string | number>) => string;
  }
}
