import { isApiError } from '@/services/contract';
import type { Task } from '@/types/api';

/** aria2 退出码 → 中文短标签（设计 §7.3：展示时结尾带（错误码 N））。 */
export const ARIA2_ERROR_LABELS: Record<number, string> = {
  1: '未知错误',
  2: '连接超时',
  3: '资源不存在',
  4: '资源不存在（已达最大重试次数）',
  5: '下载速度过慢',
  6: '网络错误',
  7: '未完成的下载',
  8: '服务器不支持断点续传',
  9: '磁盘空间不足',
  10: '分段长度不一致',
  11: '任务已在下载',
  12: '相同种子已在下载',
  13: '文件已存在',
  14: '文件重命名失败',
  15: '无法打开已存在的文件',
  16: '文件 I/O 错误',
  17: '文件 I/O 错误',
  18: '无法创建目录',
  19: '域名解析失败',
  20: '连接失败',
  21: '服务器响应异常',
  22: '服务器响应异常',
  23: '重定向次数过多',
  24: '服务器鉴权失败',
  25: '无法解析元数据',
  26: '无法解析种子文件',
  27: '无效的磁力链接',
  28: '不支持的下载协议',
  29: '远端服务不可用',
  30: '连接被拒绝',
  31: '任务被中断',
  32: '文件校验失败',
};

/** 生成可读错误文案：`连接失败：连接下载源超时（错误码 20）`。 */
export function describeTaskError(task: Pick<Task, 'errorCode' | 'error'>): string {
  const code = task.errorCode;
  const base = code != null ? ARIA2_ERROR_LABELS[code] ?? '下载失败' : '';
  const detail = task.error?.trim() ?? '';
  const detailWithoutCode = detail.replace(/（错误码\s*\d+）\s*$/u, '').trim();
  let text = '';
  if (base && detailWithoutCode && detailWithoutCode !== base) text = `${base}：${detailWithoutCode}`;
  else text = base || detailWithoutCode || '下载失败';
  if (code != null) text += `（错误码 ${code}）`;
  return text;
}

/** 把任意异常转成可展示的中文文案。 */
export function errorMessage(e: unknown, fallback = '操作失败，请稍后重试。'): string {
  if (isApiError(e)) return e.message || fallback;
  if (e instanceof Error && e.message) return e.message;
  if (typeof e === 'string' && e) return e;
  return fallback;
}

/** 网络层失败（fetch TypeError）的兜底判断。 */
export function isNetworkError(e: unknown): boolean {
  return e instanceof TypeError || (e instanceof Error && /network|fetch|failed to fetch/i.test(e.message));
}

