/**
 * 复查任务记录（task_meta）的纯逻辑：时间范围输入、预设、导出清单聚合与原因标签。
 * 与组件解耦，便于用 Node 直接跑离线断言（scripts/test-recheck.mjs）。
 */
import type { TaskMetaRecheckResult } from '@/types/api';
import type { UnfinishedEntry } from './unfinished';

export type RecheckPreset = 'today' | '24h' | '7d' | 'all';

export const RECHECK_PRESETS: ReadonlyArray<RecheckPreset> = ['today', '24h', '7d', 'all'];

function pad2(value: number): string {
  return String(value).padStart(2, '0');
}

/** Format a Date as the local value accepted by `<input type="datetime-local" step="1">`. */
export function toDateTimeLocalValue(date: Date): string {
  return `${date.getFullYear()}-${pad2(date.getMonth() + 1)}-${pad2(date.getDate())}`
    + `T${pad2(date.getHours())}:${pad2(date.getMinutes())}:${pad2(date.getSeconds())}`;
}

/** Parse a datetime-local value (interpreted in local time) into an RFC 3339 UTC string. */
export function toIsoFromDateTimeLocal(value: string): string | undefined {
  const text = (value || '').trim();
  if (!text) return undefined;
  const time = new Date(text).getTime();
  if (!Number.isFinite(time)) return undefined;
  return new Date(time).toISOString();
}

/** Local datetime-local bounds for a preset. `all` clears both bounds (no time filter). */
export function recheckPresetRange(preset: RecheckPreset, now: Date = new Date()): { from: string; to: string } {
  if (preset === 'all') return { from: '', to: '' };
  let start: Date;
  if (preset === 'today') start = new Date(now.getFullYear(), now.getMonth(), now.getDate(), 0, 0, 0, 0);
  else if (preset === '24h') start = new Date(now.getTime() - 24 * 3600 * 1000);
  else start = new Date(now.getTime() - 7 * 24 * 3600 * 1000);
  return { from: toDateTimeLocalValue(start), to: toDateTimeLocalValue(now) };
}

/**
 * Turn missing records from the recheck into PikPakWeb-ready entries. Identical `name + path`
 * records (same file added twice) are exported once; `taskCount` still counts every missing task.
 */
export function collectRecheckEntries(
  result: Pick<TaskMetaRecheckResult, 'missingEntries'>,
): { entries: UnfinishedEntry[]; taskCount: number; files: number } {
  const seen = new Set<string>();
  const entries: UnfinishedEntry[] = [];
  for (const item of result.missingEntries) {
    const name = (item.name || '').trim();
    const path = item.path || '';
    if (!name) continue;
    const key = name.toLowerCase() + '\u0000' + path.toLowerCase();
    if (seen.has(key)) continue;
    seen.add(key);
    entries.push({ gid: item.gid, name, path, size: 0 });
  }
  return { entries, taskCount: result.missingEntries.length, files: entries.length };
}

/** Export filename for the recheck list: modl-recheck-YYYYMMDD-HHMMSS.txt (local time). */
export function recheckExportName(now: Date = new Date()): string {
  const stamp = `${now.getFullYear()}${pad2(now.getMonth() + 1)}${pad2(now.getDate())}`
    + `-${pad2(now.getHours())}${pad2(now.getMinutes())}${pad2(now.getSeconds())}`;
  return `modl-recheck-${stamp}.txt`;
}

/** Chinese source string (i18n key) explaining an `uncheckedReasons[].code` value. */
export function recheckReasonLabel(code: string): string {
  switch (code) {
    case 'no_dir': return '未找到保存目录';
    case 'no_filename': return '未找到文件名';
    case 'awaiting_confirmation': return '磁链任务尚未确认';
    case 'no_authorized_dir': return '没有已授权的下载目录';
    case 'dir_not_authorized': return '保存目录当前未授权';
    case 'path_unsafe': return '路径不安全';
    case 'dir_unavailable': return '保存目录不可用';
    case 'check_failed': return '读取文件状态失败';
    default: return code;
  }
}
