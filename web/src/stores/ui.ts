import { defineStore } from 'pinia';
import type { DemoScenario, TaskFilter } from '@/types/api';

export type ThemePref = 'system' | 'light' | 'dark';
export type Density = 'comfortable' | 'compact';
export type ToastTone = 'default' | 'success' | 'error' | 'warning';
export type DeleteMode = 'remove' | 'delete' | 'clear';

export interface Toast {
  id: number;
  message: string;
  tone: ToastTone;
  duration: number;
  actionLabel?: string;
  action?: () => void;
}

export interface DeleteRequest {
  id: number;
  mode: DeleteMode;
  gids: string[];
  /** 触发来源：用于关闭后恢复焦点等。 */
  origin: 'row' | 'menu' | 'bulk' | 'drawer' | 'shortcut' | 'toolbar';
}

export interface BatchItem { gid: string; name: string; ok: boolean; message?: string; }
export interface BatchResult {
  id: number;
  title: string;
  summary: string;
  tone: 'success' | 'warning' | 'danger';
  items: BatchItem[];
  at: number;
}

function readPref<T>(key: string, fallback: T): T {
  try {
    const raw = window.localStorage.getItem(key);
    if (raw == null) return fallback;
    return JSON.parse(raw) as T;
  } catch { return fallback; }
}

function writePref(key: string, value: unknown): void {
  try { window.localStorage.setItem(key, JSON.stringify(value)); } catch { /* ignore */ }
}

let toastSeq = 0;
let batchSeq = 0;
let deleteSeq = 0;

export const useUiStore = defineStore('ui', {
  state: () => ({
    themePref: readPref<ThemePref>('modl.theme', 'system'),
    density: readPref<Density>('modl.density', 'comfortable'),
    sidebarCollapsed: readPref<boolean>('modl.sidebarCollapsed', false),
    mobileNavOpen: false,
    newTaskOpen: false,
    /** 打开中的磁链文件确认对话框：待确认任务的 GID。 */
    magnetConfirmGid: null as string | null,
    deleteRequest: null as DeleteRequest | null,
    batchResult: null as BatchResult | null,
    toast: null as Toast | null,
    searchFocusTick: 0,
    demoScenario: 'normal' as DemoScenario,
    drawerPushed: false,
  }),
  actions: {
    setThemePref(pref: ThemePref): void { this.themePref = pref; writePref('modl.theme', pref); },
    setDensity(d: Density): void { this.density = d; writePref('modl.density', d); },
    toggleSidebar(): void { this.sidebarCollapsed = !this.sidebarCollapsed; writePref('modl.sidebarCollapsed', this.sidebarCollapsed); },
    setMobileNav(open: boolean): void { this.mobileNavOpen = open; },
    openNewTask(): void { this.newTaskOpen = true; },
    closeNewTask(): void { this.newTaskOpen = false; },
    openMagnetConfirm(gid: string): void { this.magnetConfirmGid = gid; },
    closeMagnetConfirm(): void { this.magnetConfirmGid = null; },
    askDelete(mode: DeleteMode, gids: string[], origin: DeleteRequest['origin'] = 'row'): void {
      this.deleteRequest = { id: ++deleteSeq, mode, gids: [...gids], origin };
    },
    closeDeleteRequest(): void { this.deleteRequest = null; },
    pushToast(message: string, opts: { tone?: ToastTone; actionLabel?: string; action?: () => void; duration?: number } = {}): void {
      toastSeq += 1;
      this.toast = {
        id: toastSeq,
        message,
        tone: opts.tone ?? 'default',
        duration: opts.duration ?? (opts.action ? 6500 : 3600),
        ...(opts.actionLabel ? { actionLabel: opts.actionLabel } : {}),
        ...(opts.action ? { action: opts.action } : {}),
      };
    },
    dismissToast(id?: number): void {
      if (id == null || this.toast?.id === id) this.toast = null;
    },
    setBatchResult(result: Omit<BatchResult, 'id' | 'at'>): void {
      batchSeq += 1;
      this.batchResult = { ...result, id: batchSeq, at: Date.now() };
    },
    clearBatchResult(): void { this.batchResult = null; },
    requestSearchFocus(): void { this.searchFocusTick += 1; },
    setDemoScenario(s: DemoScenario): void { this.demoScenario = s; },
    setDrawerPushed(v: boolean): void { this.drawerPushed = v; },
    resetTransient(): void {
      this.newTaskOpen = false; this.magnetConfirmGid = null; this.deleteRequest = null; this.batchResult = null; this.mobileNavOpen = false; this.drawerPushed = false;
      this.searchFocusTick = 0;
    },
  },
});

export type { TaskFilter };

