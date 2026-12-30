import { defineStore } from 'pinia';
import { getApi } from '@/services';
import { errorMessage } from '@/utils/errors';
import { useUiStore } from '@/stores/ui';
import { useSettingsStore } from '@/stores/settings';
import {
  SORT_KEYS, countDownloadFilters, countViews, selectVisibleTasks, taskDisplayName, totalSpeed as calcTotalSpeed,
} from '@/utils/task';
import type {
  BulkAction, BulkOutcome, ConnectionState, DemoScenario, EngineInfo, HubEvent, Snapshot, SortKey, Task, TaskFilter,
  TaskView,
} from '@/types/api';

type LoadStatus = 'idle' | 'loading' | 'ready' | 'error';

function readStoredSort(): SortKey {
  try {
    const raw = window.localStorage.getItem('modl.sort');
    return raw && (SORT_KEYS as string[]).includes(raw) ? (raw as SortKey) : 'added';
  } catch { return 'added'; }
}

let unsubscribe: (() => void) | null = null;
let generation = 0;
let highlightTimer: ReturnType<typeof setTimeout> | null = null;
let reconnectTimer: ReturnType<typeof setTimeout> | null = null;

function emptyState() {
  return {
    tasks: [] as Task[],
    engine: null as EngineInfo | null,
    connection: 'connected' as ConnectionState,
    status: 'idle' as LoadStatus,
    loadError: null as string | null,
    started: false,
    refreshing: false,
    lastUpdatedAt: null as number | null,
    filter: 'all' as TaskFilter,
    searchQuery: '',
    sort: readStoredSort(),
    activeView: 'downloads' as TaskView,
    selected: [] as string[],
    anchorGid: null as string | null,
    lastFocusedGid: null as string | null,
    highlightGids: [] as string[],
    revealGids: [] as string[],
    revealTick: 0,
    pendingGids: {} as Record<string, boolean>,
    bulkBusy: false,
    reconnectAttempt: 0,
  };
}

export const useTasksStore = defineStore('tasks', {
  state: emptyState,
  getters: {
    counts: (state) => countViews(state.tasks),
    downloadCounts: (state) => countDownloadFilters(state.tasks),
    totalSpeed: (state): number => calcTotalSpeed(state.tasks),
    visibleTasks(): Task[] {
      return selectVisibleTasks(this.tasks, this.activeView, this.filter, this.searchQuery, this.sort);
    },
    engineBlocked: (state): boolean => state.engine?.available === false,
    canMutate(): boolean {
      return this.connection === 'connected' && !this.engineBlocked && this.status === 'ready';
    },
    getTask: (state) => (gid: string): Task | undefined => state.tasks.find((t) => t.gid === gid),
    isSelected: (state) => (gid: string): boolean => state.selected.includes(gid),
  },
  actions: {
    // ── 生命周期 / 同步 ─────────────────────────────────────────────────────
    async start(): Promise<void> {
      if (this.started) return;
      this.started = true;
      generation += 1;
      this.status = this.tasks.length ? 'ready' : 'loading';
      this.loadError = null;
      this.connection = 'connected';
      unsubscribe = getApi().subscribe((event) => this.onEvent(event));
      await this.hardReload();
    },
    stop(): void {
      generation += 1;
      if (unsubscribe) { unsubscribe(); unsubscribe = null; }
      if (highlightTimer) { clearTimeout(highlightTimer); highlightTimer = null; }
      if (reconnectTimer) { clearTimeout(reconnectTimer); reconnectTimer = null; }
      this.$patch(emptyState());
    },
    onEvent(event: HubEvent): void {
      if (event.type === 'snapshot') { this.applySnapshot(event.snapshot); return; }
      if (event.type === 'connection') {
        this.connection = event.state;
        if (event.state === 'disconnected') this.scheduleReconnect();
        return;
      }
      this.applyDelta(event);
    },
    applySnapshot(snapshot: Snapshot): void {
      this.tasks = snapshot.tasks;
      if (snapshot.engine) this.engine = snapshot.engine;
      this.lastUpdatedAt = Date.now();
      if (this.connection === 'disconnected') this.connection = 'connected';
      const alive = new Set(this.tasks.map((t) => t.gid));
      this.selected = this.selected.filter((gid) => alive.has(gid));
      if (this.lastFocusedGid && !alive.has(this.lastFocusedGid)) this.lastFocusedGid = null;
      this.highlightGids = this.highlightGids.filter((gid) => alive.has(gid));
    },
    applyDelta(event: Extract<HubEvent, { type: 'delta' }>): void {
      const ui = useUiStore();
      if (event.upsert?.length) {
        const index = new Map<string, number>();
        this.tasks.forEach((t, i) => index.set(t.gid, i));
        for (const incoming of event.upsert) {
          const i = index.get(incoming.gid);
          const previous = i != null ? this.tasks[i] : undefined;
          if (previous && previous.status !== 'complete' && incoming.status === 'complete') {
            ui.pushToast(`下载完成：${taskDisplayName(incoming)}`, { tone: 'success', duration: 4200 });
          }
          if (i != null) {
            this.tasks[i] = incoming;
          } else {
            index.set(incoming.gid, this.tasks.length);
            this.tasks.push(incoming);
          }
        }
      }
      if (event.remove?.length) {
        const gone = new Set(event.remove);
        this.tasks = this.tasks.filter((t) => !gone.has(t.gid));
        this.selected = this.selected.filter((gid) => !gone.has(gid));
        this.highlightGids = this.highlightGids.filter((gid) => !gone.has(gid));
        if (this.lastFocusedGid && gone.has(this.lastFocusedGid)) this.lastFocusedGid = null;
      }
      if (event.engine) {
        const wasUnavailable = this.engine?.available === false;
        this.engine = event.engine;
        if (wasUnavailable && event.engine.available) ui.pushToast('下载引擎已恢复', { tone: 'success' });
      }
      this.lastUpdatedAt = Date.now();
    },
    /** 首次加载 / 重试 / 模拟加载失败：全屏 loading → ready / error。 */
    async hardReload(): Promise<void> {
      const gen = generation;
      this.status = 'loading';
      this.loadError = null;
      try {
        const snapshot = await getApi().getSnapshot();
        if (gen !== generation) return;
        this.applySnapshot(snapshot);
        this.status = 'ready';
        this.connection = 'connected';
      } catch (e) {
        if (gen !== generation) return;
        this.status = 'error';
        this.loadError = errorMessage(e, '无法加载任务列表，请稍后重试。');
      }
    },
    /** 保留现有行的刷新；失败时按情况保留旧数据并提示（断线由 connection 事件/错误判定）。 */
    async refresh(): Promise<boolean> {
      if (this.refreshing) return true;
      const gen = generation;
      this.refreshing = true;
      try {
        const snapshot = await getApi().getSnapshot();
        if (gen !== generation) return false;
        this.applySnapshot(snapshot);
        if (this.status === 'error' || this.status === 'idle') this.status = 'ready';
        this.loadError = null;
        return true;
      } catch (e) {
        if (gen !== generation) return false;
        if (this.tasks.length === 0) {
          this.status = 'error';
          this.loadError = errorMessage(e, '无法加载任务列表，请稍后重试。');
        } else {
          this.connection = 'disconnected';
        }
        return false;
      } finally {
        if (gen === generation) this.refreshing = false;
      }
    },
    scheduleReconnect(): void {
      if (reconnectTimer != null || !this.started) return;
      const delay = Math.min(12000, 3000 + this.reconnectAttempt * 2500);
      reconnectTimer = setTimeout(() => {
        reconnectTimer = null;
        void this.reconnect(true);
      }, delay);
    },
    async reconnect(auto = false): Promise<void> {
      if (this.refreshing) return;
      const gen = generation;
      this.refreshing = true;
      try {
        const api = getApi();
        const devDown = !!api.dev && api.dev.getScenario() === 'disconnected';
        // 原型演示：自动重连前两次故意失败，便于观察「正在重连…」状态；点「立即重连」则一次成功。
        if (devDown && auto && this.reconnectAttempt < 2) {
          this.reconnectAttempt += 1;
          return;
        }
        if (devDown) await api.dev!.setScenario('normal');
        const snapshot = await api.getSnapshot();
        if (gen !== generation) return;
        this.applySnapshot(snapshot);
        this.connection = 'connected';
        this.reconnectAttempt = 0;
        if (reconnectTimer != null) { clearTimeout(reconnectTimer); reconnectTimer = null; }
        if (this.status !== 'ready') this.status = 'ready';
        this.loadError = null;
        if (!auto) useUiStore().pushToast('已重新连接', { tone: 'success' });
      } catch (e) {
        if (gen === generation) {
          this.reconnectAttempt += 1;
          if (!auto) useUiStore().pushToast(errorMessage(e, '重连失败，请稍后再试。'), { tone: 'error' });
        }
      } finally {
        if (gen === generation) {
          this.refreshing = false;
          if (this.connection === 'disconnected' && this.started) this.scheduleReconnect();
        }
      }
    },
    async retryEngine(): Promise<void> {
      if (this.refreshing) return;
      const gen = generation;
      this.refreshing = true;
      try {
        const api = getApi();
        if (api.dev) {
          const s = api.dev.getScenario();
          if (s === 'engine_restarting' || s === 'engine_failed') await api.dev.setScenario('normal');
        }
        const snapshot = await api.getSnapshot();
        if (gen !== generation) return;
        this.applySnapshot(snapshot);
        if (this.status !== 'ready') this.status = 'ready';
        this.loadError = null;
      } catch (e) {
        if (gen === generation) useUiStore().pushToast(errorMessage(e, '重试下载引擎失败，请稍后再试。'), { tone: 'error' });
      } finally {
        if (gen === generation) this.refreshing = false;
      }
    },
    async setDemoScenario(scenario: DemoScenario): Promise<void> {
      const api = getApi();
      if (!api.dev) return;
      const ui = useUiStore();
      const settings = useSettingsStore();
      ui.setDemoScenario(scenario);
      await api.dev.setScenario(scenario);
      if (scenario === 'disconnected') return;
      await this.refresh();
      if (scenario === 'no_dirs' || scenario === 'normal') await settings.load(true);
    },
    async simulateLoadFailure(): Promise<void> {
      const api = getApi();
      if (!api.dev) return;
      api.dev.simulateSnapshotFailure();
      await this.hardReload();
    },

    // ── 列表查询状态（由 TasksView 与 URL 同步） ─────────────────────────────
    setActiveView(view: TaskView): void {
      if (this.activeView === view) return;
      this.activeView = view;
      this.selected = [];
      this.anchorGid = null;
    },
    setFilter(filter: TaskFilter): void { this.filter = filter; this.anchorGid = null; },
    setSearch(query: string): void { this.searchQuery = query; },
    setSort(sort: SortKey): void {
      this.sort = sort;
      try { window.localStorage.setItem('modl.sort', sort); } catch { /* ignore */ }
    },
    // ── 选择 ─────────────────────────────────────────────────────────────────
    toggleSelect(gid: string, visibleGids: string[], opts: { range?: boolean } = {}): void {
      if (opts.range && this.anchorGid) {
        const a = visibleGids.indexOf(this.anchorGid);
        const b = visibleGids.indexOf(gid);
        if (a >= 0 && b >= 0) {
          const lo = Math.min(a, b);
          const hi = Math.max(a, b);
          const set = new Set(this.selected);
          for (const id of visibleGids.slice(lo, hi + 1)) set.add(id);
          this.selected = [...set];
          return;
        }
      }
      const set = new Set(this.selected);
      if (set.has(gid)) set.delete(gid); else set.add(gid);
      this.selected = [...set];
      this.anchorGid = gid;
    },
    selectAllVisible(visibleGids: string[]): void {
      const set = new Set(this.selected);
      for (const gid of visibleGids) set.add(gid);
      this.selected = [...set];
      if (visibleGids.length) this.anchorGid = visibleGids[0] ?? null;
    },
    clearSelection(): void { this.selected = []; this.anchorGid = null; },
    setLastFocused(gid: string): void { this.lastFocusedGid = gid; },
    // ── 高亮 / 滚动到新任务 ──────────────────────────────────────────────────
    requestReveal(gids: string[]): void {
      if (!gids.length) return;
      this.highlightGids = [...gids];
      this.revealGids = [...gids];
      this.revealTick += 1;
      if (highlightTimer) clearTimeout(highlightTimer);
      highlightTimer = setTimeout(() => { this.highlightGids = []; highlightTimer = null; }, 3200);
    },
    clearHighlight(): void {
      if (highlightTimer) { clearTimeout(highlightTimer); highlightTimer = null; }
      this.highlightGids = [];
      this.revealGids = [];
    },

    // ── 任务操作 ─────────────────────────────────────────────────────────────
    async pauseOrResume(task: Task): Promise<void> {
      this.pendingGids[task.gid] = true;
      try {
        if (task.status === 'paused') await getApi().unpauseTask(task.gid);
        else await getApi().pauseTask(task.gid);
        if (getApi().kind === 'http') await this.refresh();
      } finally {
        delete this.pendingGids[task.gid];
      }
    },
    async retryTask(task: Task): Promise<void> {
      this.pendingGids[task.gid] = true;
      try {
        await getApi().retryTask(task.gid);
        if (getApi().kind === 'http') await this.refresh();
      } finally {
        delete this.pendingGids[task.gid];
      }
    },
    async runBulk(action: 'pause' | 'unpause' | 'retry', gids: string[]): Promise<BulkOutcome[]> {
      this.bulkBusy = true;
      try {
        const outcomes = await getApi().bulk(action, gids);
        if (getApi().kind === 'http') await this.refresh();
        return outcomes;
      } finally {
        this.bulkBusy = false;
      }
    },
    async removeTasks(gids: string[], deleteFiles: boolean): Promise<BulkOutcome[]> {
      this.bulkBusy = true;
      try {
        const action: BulkAction = deleteFiles ? 'delete' : 'remove';
        const outcomes = await getApi().bulk(action, gids);
        if (getApi().kind === 'http') await this.refresh();
        const removed = new Set(outcomes.filter((o) => o.ok).map((o) => o.gid));
        if (removed.size) {
          this.selected = this.selected.filter((gid) => !removed.has(gid));
          this.highlightGids = this.highlightGids.filter((gid) => !removed.has(gid));
          if (this.lastFocusedGid && removed.has(this.lastFocusedGid)) this.lastFocusedGid = null;
        }
        return outcomes;
      } finally {
        this.bulkBusy = false;
      }
    },
  },
});

export type { TaskFilter, SortKey };

