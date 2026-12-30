import type { ModlApi } from './contract';
import { createMockApi } from './mock/mockApi';
import { createHttpApi } from './http/httpApi';

let instance: ModlApi | null = null;

/** 选择实现：默认 mock；?api=http 或 localStorage['modl.apiMode']='http' 切到真实同源 /api。 */
export function getApiMode(): 'mock' | 'http' {
  try {
    if (typeof window === 'undefined') return 'mock';
    if (window.__MODL_API_MODE__ === 'http') return 'http';
    const q = new URLSearchParams(window.location.search).get('api');
    if (q === 'http') return 'http';
    if (q === 'mock') return 'mock';
    return window.localStorage.getItem('modl.apiMode') === 'http' ? 'http' : 'mock';
  } catch { return 'mock'; }
}

export function getApi(): ModlApi {
  if (!instance) {
    instance = getApiMode() === 'http' ? createHttpApi() : createMockApi();
  }
  return instance;
}

export { ApiError, isApiError } from './contract';
export type { ModlApi } from './contract';

