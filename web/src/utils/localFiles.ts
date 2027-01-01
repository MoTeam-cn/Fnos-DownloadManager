/**
 * 本机文件清单（# MODL-LOCAL-FILES-V1）的纯格式化逻辑，供 PikPakWeb「对比本机文件」读取。
 * 与组件解耦，便于用 Node 直接跑离线断言（scripts/test-local-files.mjs）。
 */
import type { LocalFilesResult } from '@/types/api';

export const LOCAL_FILES_HEADER = '# MODL-LOCAL-FILES-V1';

function pad2(value: number): string {
  return String(value).padStart(2, '0');
}

/** 把本机扫描结果格式化为可复制/下载的文本清单。 */
export function formatLocalFilesExport(result: LocalFilesResult, exportedAt: Date = new Date()): string {
  const lines: string[] = [
    LOCAL_FILES_HEADER,
    `# exportedAt: ${exportedAt.toISOString()}`,
    `# root: ${result.root}`,
    `# files: ${result.files.length}`,
  ];
  const skipped = result.skipped;
  const skippedTotal = skipped.hidden + skipped.system + skipped.symlink + skipped.unreadable + skipped.depth;
  if (skippedTotal > 0) {
    lines.push(`# skipped: hidden=${skipped.hidden} system=${skipped.system} symlink=${skipped.symlink} unreadable=${skipped.unreadable} depth=${skipped.depth}`);
  }
  if (result.truncated) lines.push('# truncated: true');
  for (const file of result.files) {
    lines.push(JSON.stringify({ name: file.name, path: file.path, size: file.size }));
  }
  return lines.join('\n') + '\n';
}

/** 导出文件名（本地时间）。 */
export function localFilesExportName(date: Date = new Date()): string {
  const stamp = `${date.getFullYear()}${pad2(date.getMonth() + 1)}${pad2(date.getDate())}-${pad2(date.getHours())}${pad2(date.getMinutes())}${pad2(date.getSeconds())}`;
  return `modl-local-files-${stamp}.txt`;
}
