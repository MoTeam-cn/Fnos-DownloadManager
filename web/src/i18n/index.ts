import { ref } from 'vue';
import { en } from './en';
export { en } from './en';

export type Locale = 'zh' | 'en';

export const LOCALE_STORAGE_KEY = 'modl.locale';

function initialLocale(): Locale {
  try {
    const saved = window.localStorage.getItem(LOCALE_STORAGE_KEY);
    if (saved === 'zh' || saved === 'en') return saved;
  } catch { /* ignore */ }
  try {
    return (navigator.language || 'zh').toLowerCase().startsWith('zh') ? 'zh' : 'en';
  } catch { return 'zh'; }
}

export const locale = ref<Locale>(initialLocale());

function applyDocumentLocale(value: Locale): void {
  if (typeof document !== 'undefined') document.documentElement.lang = value === 'zh' ? 'zh-CN' : 'en';
}

export function setLocale(next: Locale): void {
  locale.value = next;
  try { window.localStorage.setItem(LOCALE_STORAGE_KEY, next); } catch { /* ignore */ }
  applyDocumentLocale(next);
}

export function toggleLocale(): void { setLocale(locale.value === 'zh' ? 'en' : 'zh'); }

/** Translate a Chinese source string, optionally with {name} placeholders. */
export function t(source: string, params?: Record<string, string | number>): string {
  const template = locale.value === 'en' ? (en[source] ?? source) : source;
  if (!params) return template;
  return template.replace(/\{(\w+)\}/g, (whole, name: string) => (Object.prototype.hasOwnProperty.call(params, name) ? String(params[name]) : whole));
}

export const i18n = {
  install(app: { config: { globalProperties: Record<string, unknown> } }): void {
    app.config.globalProperties.$t = t;
  },
};

applyDocumentLocale(locale.value);
