import type { AddTaskOptions } from '@/types/api';

/** 服务端 ApiJson 单请求体上限为 64 KiB；这里留余量，按 UTF-8 编码后的 JSON 字节数控制在 48 KiB 以内。 */
export const URI_BATCH_MAX_BYTES = 48 * 1024;
export const URI_BATCH_MAX_ITEMS = 100;

export interface OversizedUri { url: string; bytes: number; }
export interface UriBatchPlan {
  /** 依次发送的 URL 分块（保持原始输入顺序）。 */
  batches: string[][];
  /** 单条 URL 自身就超过单批字节上限的条目：不发送，交给调用方逐条报错。 */
  oversized: OversizedUri[];
}
export interface UriBatchLimits { maxBytes?: number; maxItems?: number; }

const encoder = new TextEncoder();

/** 与 HttpApi.addUris 的请求体完全一致：JSON.stringify 已计入引号、反斜杠等转义与多字节 UTF-8。 */
export function uriRequestBodyBytes(urls: string[], dir?: string, options?: AddTaskOptions): number {
  return encoder.encode(JSON.stringify({ urls, dir, options })).length;
}

/**
 * 按「每批 ≤ maxItems 条且请求体 ≤ maxBytes 字节」贪心分批，保持输入顺序。
 * 单条 URL 自身超过上限时放入 oversized，由调用方给出明确错误，而不是让整批 413。
 */
export function planUriBatches(
  urls: string[],
  dir?: string,
  options?: AddTaskOptions,
  limits: UriBatchLimits = {},
): UriBatchPlan {
  const maxBytes = Math.max(1, Math.floor(limits.maxBytes ?? URI_BATCH_MAX_BYTES));
  const maxItems = Math.max(1, Math.floor(limits.maxItems ?? URI_BATCH_MAX_ITEMS));
  const batches: string[][] = [];
  const oversized: OversizedUri[] = [];
  let current: string[] = [];

  for (const url of urls) {
    const singleBytes = uriRequestBodyBytes([url], dir, options);
    if (singleBytes > maxBytes) {
      oversized.push({ url, bytes: singleBytes });
      continue;
    }
    if (current.length >= maxItems) {
      batches.push(current);
      current = [];
    } else if (current.length > 0 && uriRequestBodyBytes([...current, url], dir, options) > maxBytes) {
      batches.push(current);
      current = [];
    }
    current.push(url);
  }
  if (current.length) batches.push(current);
  return { batches, oversized };
}
