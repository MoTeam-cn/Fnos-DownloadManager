import type { Task } from '@/types/api';

/** 未完成任务中尚未下载完的文件条目（导出清单的最小单元）。 */
export interface UnfinishedEntry {
  gid: string;
  name: string;
  path: string;
  size: number;
}

export interface UnfinishedCollection {
  entries: UnfinishedEntry[];
  taskCount: number;
  skippedTasks: number;
  statusCounts: { active: number; waiting: number; paused: number; error: number };
}

export const UNFINISHED_EXPORT_MAGIC = '# MODL-UNFINISHED-V1';

const CONSIDERED_STATUSES: ReadonlySet<Task['status']> = new Set<Task['status']>(['active', 'waiting', 'paused', 'error']);
const FAILED_STATUSES: ReadonlySet<Task['status']> = new Set<Task['status']>(['error']);

function basename(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, '');
  const idx = Math.max(trimmed.lastIndexOf('/'), trimmed.lastIndexOf('\\'));
  return idx >= 0 ? trimmed.slice(idx + 1) : trimmed;
}

function joinDir(dir: string, name: string): string {
  const base = dir.replace(/[\\/]+$/, '');
  if (!base) return name;
  return base + '/' + name;
}

interface CollectOptions {
  statuses: ReadonlySet<Task['status']>;
  /** true 时取任务的全部文件（失败任务找回用）；false 时只取尚未下载完且未取消勾选的文件 */
  allFiles: boolean;
}

function collect(tasks: Task[], options: CollectOptions): UnfinishedCollection {
  const entries: UnfinishedEntry[] = [];
  const seen = new Set<string>();
  const statusCounts = { active: 0, waiting: 0, paused: 0, error: 0 };
  let taskCount = 0;
  let skippedTasks = 0;

  for (const task of tasks) {
    if (!options.statuses.has(task.status)) continue;
    taskCount += 1;
    statusCounts[task.status as keyof typeof statusCounts] += 1;

    const fileEntries: UnfinishedEntry[] = [];
    for (const file of task.files ?? []) {
      if (!options.allFiles) {
        if (file.selected === false) continue;
        if (file.length > 0 && file.completedLength >= file.length) continue;
      }
      const name = file.name || basename(file.path);
      const path = file.path || joinDir(task.dir, name);
      fileEntries.push({ gid: task.gid, name, path, size: file.length || 0 });
    }

    let candidates = fileEntries;
    if (candidates.length === 0) {
      if (task.name) {
        candidates = [{ gid: task.gid, name: task.name, path: joinDir(task.dir, task.name), size: 0 }];
      } else {
        skippedTasks += 1;
        continue;
      }
    }

    for (const entry of candidates) {
      const key = entry.name + '\u0000' + entry.path;
      if (seen.has(key)) continue;
      seen.add(key);
      entries.push(entry);
    }
  }

  return { entries, taskCount, skippedTasks, statusCounts };
}

/**
 * 从任务列表收集未完成文件：
 * - 仅考虑 active / waiting / paused / error 任务（排除 complete / removing）；
 * - 每个任务只取 selected !== false 且尚未下载完的文件（length 为 0 视为未知大小，仍包含）；
 * - 任务没有任何可导出文件时，若任务名非空则回退为一条任务级条目，否则计入 skippedTasks；
 * - 按 name + NUL + path 去重，保留首次出现的条目与原始任务顺序。
 */
export function collectUnfinished(tasks: Task[]): UnfinishedCollection {
  return collect(tasks, { statuses: CONSIDERED_STATUSES, allFiles: false });
}

/**
 * 失败页「一键导出」：收集所有失败任务（status === 'error'）中的全部文件。
 * 与 collectUnfinished 不同，不过滤已完成文件或未勾选文件：失败任务里的每个文件都要重新找回。
 * 无文件列表的任务仍以任务名回退一条，否则计入 skippedTasks。
 */
export function collectFailedFiles(tasks: Task[]): UnfinishedCollection {
  return collect(tasks, { statuses: FAILED_STATUSES, allFiles: true });
}

/**
 * 生成供 PikPakWeb 「按清单找回」粘贴的文本：
 * 前 4 行为 # 注释头，随后每行一个紧凑 JSON 对象 { name, path, size }，以单个换行结尾。
 */
export function formatUnfinishedExport(
  collection: Pick<UnfinishedCollection, 'entries' | 'taskCount'>,
  now: Date = new Date(),
): string {
  const lines: string[] = [
    UNFINISHED_EXPORT_MAGIC,
    '# exportedAt: ' + now.toISOString(),
    '# tasks: ' + collection.taskCount,
    '# files: ' + collection.entries.length,
  ];
  for (const entry of collection.entries) {
    lines.push(JSON.stringify({ name: entry.name, path: entry.path, size: entry.size }));
  }
  return lines.join('\n') + '\n';
}

/** 导出文件名：modl-unfinished-YYYYMMDD-HHMMSS.txt（本地时间）。 */
export function unfinishedExportName(now: Date = new Date()): string {
  const p = (n: number): string => String(n).padStart(2, '0');
  return `modl-unfinished-${now.getFullYear()}${p(now.getMonth() + 1)}${p(now.getDate())}-${p(now.getHours())}${p(now.getMinutes())}${p(now.getSeconds())}.txt`;
}
