import { t as tr } from '@/i18n';
import type { SortKey, Task, TaskFilter, TaskView } from '@/types/api';

export const FILTER_LABELS: Record<TaskFilter, string> = {
  get all() { return tr('全部'); }, get active() { return tr('下载中'); }, get waiting() { return tr('等待中'); }, get paused() { return tr('已暂停'); },
};
export const TASK_FILTERS: TaskFilter[] = ['all', 'active', 'waiting', 'paused'];
export const SORT_LABELS: Record<SortKey, string> = {
  get added() { return tr('加入顺序'); }, get name() { return tr('名称'); }, get size() { return tr('大小'); }, get progress() { return tr('进度'); }, get speed() { return tr('速度'); },
};
export const SORT_KEYS: SortKey[] = ['added', 'name', 'size', 'progress', 'speed'];

export function taskDisplayName(task: Task): string {
  if (task.metaPending) return tr('正在获取元数据…');
  const name = task.name?.trim();
  if (name) return name;
  const firstFile = task.files?.[0]?.name;
  if (firstFile) return firstFile;
  return tr('未命名任务');
}

export function basename(path: string): string {
  const clean = path.replace(/[\\/]+$/g, '');
  const idx = Math.max(clean.lastIndexOf('/'), clean.lastIndexOf('\\'));
  return idx >= 0 ? clean.slice(idx + 1) : clean;
}

export function isDownloadTask(task: Task): boolean {
  return task.status === 'active' || task.status === 'waiting' || task.status === 'paused' || task.status === 'removing';
}

export function inView(task: Task, view: TaskView): boolean {
  if (view === 'completed') return task.status === 'complete';
  if (view === 'failed') return task.status === 'error';
  return isDownloadTask(task);
}

export function matchesFilter(task: Task, filter: TaskFilter): boolean {
  if (filter === 'all') return true;
  if (filter === 'active') return task.status === 'active' || task.status === 'removing';
  return task.status === filter;
}

export function taskSearchText(task: Task): string {
  return [taskDisplayName(task), task.name, task.gid, task.dir, ...(task.uris ?? []), ...(task.files ?? []).map((f) => f.name)].join('\n').toLowerCase();
}

export function matchesQuery(task: Task, query: string): boolean {
  const q = query.trim().toLowerCase();
  if (!q) return true;
  return taskSearchText(task).includes(q);
}

export function taskPercent(task: Task): number {
  if (task.status === 'complete') return 100;
  if (!task.totalBytes || task.totalBytes <= 0) return 0;
  return Math.max(0, Math.min(100, (task.completedBytes / task.totalBytes) * 100));
}

export function isAwaitingConfirmation(task: Task): boolean {
  return task.awaitingConfirmation === true;
}

export function canPauseTask(task: Task): boolean {
  return (task.status === 'active' || task.status === 'waiting') && !isAwaitingConfirmation(task);
}

export function canContinueTask(task: Task): boolean {
  return task.status === 'paused' && !isAwaitingConfirmation(task);
}

export function canRetryTask(task: Task): boolean {
  return task.status === 'error';
}

const STATUS_RANK: Record<string, number> = { active: 0, removing: 0, waiting: 1, paused: 2, error: 3, complete: 4 };

function timeValue(iso: string | null | undefined): number {
  if (!iso) return 0;
  const t = new Date(iso).getTime();
  return Number.isNaN(t) ? 0 : t;
}

function byName(a: Task, b: Task): number {
  return taskDisplayName(a).localeCompare(taskDisplayName(b), 'zh-CN', { numeric: true, sensitivity: 'base' });
}

/** 纯排序函数（返回新数组，不修改入参）。 */
export function sortTasks(tasks: Task[], key: SortKey, view: TaskView): Task[] {
  const list = [...tasks];
  if (key === 'name') return list.sort(byName);
  if (key === 'size') return list.sort((a, b) => b.totalBytes - a.totalBytes || byName(a, b));
  if (key === 'progress') return list.sort((a, b) => taskPercent(b) - taskPercent(a) || byName(a, b));
  if (key === 'speed') return list.sort((a, b) => b.downloadSpeed - a.downloadSpeed || byName(a, b));
  // key === 'added'
  if (view === 'completed') {
    return list.sort((a, b) => timeValue(b.completedAt) - timeValue(a.completedAt) || byName(a, b));
  }
  if (view === 'failed') {
    return list.sort((a, b) => timeValue(b.addedAt) - timeValue(a.addedAt) || byName(a, b));
  }
  return list.sort((a, b) => {
    const ra = STATUS_RANK[a.status] ?? 9;
    const rb = STATUS_RANK[b.status] ?? 9;
    if (ra !== rb) return ra - rb;
    if (a.status === 'waiting' && b.status === 'waiting') return (a.queuePosition ?? 9999) - (b.queuePosition ?? 9999);
    const diff = timeValue(a.addedAt) - timeValue(b.addedAt);
    return diff !== 0 ? diff : byName(a, b);
  });
}

/** 列表页的完整筛选流水线：视图 → chip → 搜索 → 排序。 */
export function selectVisibleTasks(tasks: Task[], view: TaskView, filter: TaskFilter, query: string, sort: SortKey): Task[] {
  const filtered = tasks.filter((t) => inView(t, view) && (view !== 'downloads' || matchesFilter(t, filter)) && matchesQuery(t, query));
  return sortTasks(filtered, sort, view);
}

export interface ViewCounts { downloads: number; completed: number; failed: number; }

export function countViews(tasks: Task[]): ViewCounts {
  const counts: ViewCounts = { downloads: 0, completed: 0, failed: 0 };
  for (const t of tasks) {
    if (t.status === 'complete') counts.completed += 1;
    else if (t.status === 'error') counts.failed += 1;
    else if (isDownloadTask(t)) counts.downloads += 1;
  }
  return counts;
}

export interface DownloadCounts { all: number; active: number; waiting: number; paused: number; }

export function countDownloadFilters(tasks: Task[]): DownloadCounts {
  const counts: DownloadCounts = { all: 0, active: 0, waiting: 0, paused: 0 };
  for (const t of tasks) {
    if (!isDownloadTask(t)) continue;
    counts.all += 1;
    if (t.status === 'active' || t.status === 'removing') counts.active += 1;
    else if (t.status === 'waiting') counts.waiting += 1;
    else if (t.status === 'paused') counts.paused += 1;
  }
  return counts;
}

export function totalSpeed(tasks: Task[]): number {
  return tasks.reduce((sum, t) => sum + (t.status === 'active' ? t.downloadSpeed : 0), 0);
}

export function totalSize(tasks: Task[]): number {
  return tasks.reduce((sum, t) => sum + (Number.isFinite(t.totalBytes) ? t.totalBytes : 0), 0);
}

export function truncateMiddle(text: string, max = 56): string {
  if (text.length <= max) return text;
  const head = Math.ceil((max - 1) / 2);
  const tail = Math.floor((max - 1) / 2);
  return `${text.slice(0, head)}…${text.slice(text.length - tail)}`;
}

export function pluralTasks(n: number): string {
  return tr('{n} 个任务', { n });
}

export function sortLabelFor(view: TaskView, key: SortKey): string {
  if (view === 'completed' && key === 'added') return tr('完成时间');
  return SORT_LABELS[key];
}

