import type { ModlApi } from './contract';
import { createMockApi } from './mock/mockApi';
import { createHttpApi } from './http/httpApi';

let instance: ModlApi | null = null;

/**
 * 选择实现：优先级 window.__MODL_API_MODE__ → ?api=http|mock → localStorage['modl.apiMode'] → 构建默认值。
 * 开发服务器（webpack dev）默认 mock；生产构建被 modl-server 托管时默认 http（同源 /api）。
 */
export function getApiMode(): 'mock' | 'http' {
  try {
    if (typeof window === 'undefined') return 'mock';
    if (window.__MODL_API_MODE__ === 'http' || window.__MODL_API_MODE__ === 'mock') return window.__MODL_API_MODE__;
    const q = new URLSearchParams(window.location.search).get('api');
    if (q === 'http' || q === 'mock') return q;
    const stored = window.localStorage.getItem('modl.apiMode');
    if (stored === 'http' || stored === 'mock') return stored;
    return typeof __MODL_DEFAULT_API_MODE__ === 'string' ? __MODL_DEFAULT_API_MODE__ : 'mock';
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

