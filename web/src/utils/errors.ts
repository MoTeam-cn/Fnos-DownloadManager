import { en, locale, t as tr } from '@/i18n';
import { isApiError } from '@/services/contract';
import type { Task } from '@/types/api';

/** aria2 退出码 → 中文短标签（设计 §7.3：展示时结尾带（错误码 N））。 */
export const ARIA2_ERROR_LABELS: Record<number, string> = {
  get 1() { return tr('未知错误'); },
  get 2() { return tr('连接超时'); },
  get 3() { return tr('资源不存在'); },
  get 4() { return tr('资源不存在（已达最大重试次数）'); },
  get 5() { return tr('下载速度过慢'); },
  get 6() { return tr('网络错误'); },
  get 7() { return tr('未完成的下载'); },
  get 8() { return tr('服务器不支持断点续传'); },
  get 9() { return tr('磁盘空间不足'); },
  get 10() { return tr('分段长度不一致'); },
  get 11() { return tr('任务已在下载'); },
  get 12() { return tr('相同种子已在下载'); },
  get 13() { return tr('文件已存在'); },
  get 14() { return tr('文件重命名失败'); },
  get 15() { return tr('无法打开已存在的文件'); },
  get 16() { return tr('文件 I/O 错误'); },
  get 17() { return tr('文件 I/O 错误'); },
  get 18() { return tr('无法创建目录'); },
  get 19() { return tr('域名解析失败'); },
  get 20() { return tr('连接失败'); },
  get 21() { return tr('服务器响应异常'); },
  get 22() { return tr('服务器响应异常'); },
  get 23() { return tr('重定向次数过多'); },
  get 24() { return tr('服务器鉴权失败'); },
  get 25() { return tr('无法解析元数据'); },
  get 26() { return tr('无法解析种子文件'); },
  get 27() { return tr('无效的磁力链接'); },
  get 28() { return tr('不支持的下载协议'); },
  get 29() { return tr('远端服务不可用'); },
  get 30() { return tr('连接被拒绝'); },
  get 31() { return tr('任务被中断'); },
  get 32() { return tr('文件校验失败'); },
};

/** 生成可读错误文案：`连接失败：连接下载源超时（错误码 20）`。 */
/** Translate known backend messages when the UI is in English; unknown Chinese messages pass through unchanged. */
export function localizeServerMessage(message: string): string {
  if (locale.value !== 'en' || !message) return message;
  const direct = en[message];
  if (direct) return direct;
  const codeSuffix = message.match(/^(.*?)（错误码\s*(\d+)）\s*$/u);
  if (codeSuffix && en[codeSuffix[1]]) return en[codeSuffix[1]] + tr('（错误码 {code}）', { code: codeSuffix[2] });
  return message;
}

export function describeTaskError(task: Pick<Task, 'errorCode' | 'error'>): string {
  const code = task.errorCode;
  const base = code != null ? ARIA2_ERROR_LABELS[code] ?? tr('下载失败') : '';
  const detail = task.error?.trim() ?? '';
  const detailWithoutCode = localizeServerMessage(detail.replace(/（错误码\s*\d+）\s*$/u, '').replace(/\(error code \d+\)\s*$/i, '').trim());
  let text = '';
  if (base && detailWithoutCode && detailWithoutCode !== base) text = tr('{base}：{detail}', { base, detail: detailWithoutCode });
  else text = base || detailWithoutCode || tr('下载失败');
  if (code != null) text += tr('（错误码 {code}）', { code });
  return text;
}

/** 把任意异常转成可展示的中文文案。 */
export function errorMessage(e: unknown, fallback = tr('操作失败，请稍后重试。')): string {
  if (isApiError(e)) return localizeServerMessage(e.message) || fallback;
  if (e instanceof Error && e.message) return localizeServerMessage(e.message);
  if (typeof e === 'string' && e) return localizeServerMessage(e);
  return fallback;
}

/** 网络层失败（fetch TypeError）的兜底判断。 */
export function isNetworkError(e: unknown): boolean {
  return e instanceof TypeError || (e instanceof Error && /network|fetch|failed to fetch/i.test(e.message));
}

