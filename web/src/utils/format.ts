import { t as tr } from '@/i18n';
/** 所有数字格式化集中在这里（缓存无副作用，纯函数）。 */

const BYTE_UNITS = ['B', 'KB', 'MB', 'GB', 'TB'] as const;

export function formatBytes(bytes: number | null | undefined): string {
  if (bytes == null || !Number.isFinite(bytes)) return '—';
  if (bytes <= 0) return '0 B';
  let value = bytes;
  let unit = 0;
  while (value >= 1024 && unit < BYTE_UNITS.length - 1) {
    value /= 1024;
    unit += 1;
  }
  const digits = unit === 0 || unit === 1 ? 0 : 1;
  return `${value.toFixed(digits)} ${BYTE_UNITS[unit]}`;
}

export function formatSpeed(bytesPerSecond: number | null | undefined): string {
  if (bytesPerSecond == null || !Number.isFinite(bytesPerSecond) || bytesPerSecond <= 0) return '0 B/s';
  return `${formatBytes(bytesPerSecond)}/s`;
}

export function percentOf(completed: number, total: number): number {
  if (!Number.isFinite(completed) || !Number.isFinite(total) || total <= 0) return 0;
  return Math.max(0, Math.min(100, (completed / total) * 100));
}

/** 行内使用：向下取整，未完成前不会显示 100%。 */
export function rowPercent(completed: number, total: number): number {
  if (total <= 0) return 0;
  return Math.max(0, Math.min(99, Math.floor((completed / total) * 100)));
}

export function formatEta(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds) || seconds < 0) return tr('剩余 —');
  const s = Math.max(0, Math.round(seconds));
  if (s < 60) return tr('剩余 {s} 秒', { s });
  if (s < 3600) return tr('剩余 {m}:{ss}', { m: Math.floor(s / 60), ss: String(s % 60).padStart(2, '0') });
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  return tr('剩余 {h}:{mm}:{ss}', { h, mm: String(m).padStart(2, '0'), ss: String(s % 60).padStart(2, '0') });
}

function pad(n: number): string { return String(n).padStart(2, '0'); }

export function formatFullDateTime(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())} ${pad(d.getHours())}:${pad(d.getMinutes())}`;
}

export function formatDate(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
}

/** “今天 14:02” / “昨天 22:10” / “12月28日 09:15” / “2025年12月30日”。 */
export function formatSmartDateTime(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  const startOfToday = new Date(now); startOfToday.setHours(0, 0, 0, 0);
  const dayDiff = Math.floor((startOfToday.getTime() - new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()) / 86400000);
  const hm = `${pad(d.getHours())}:${pad(d.getMinutes())}`;
  if (dayDiff === 0) return tr('今天 {hm}', { hm });
  if (dayDiff === 1) return tr('昨天 {hm}', { hm });
  if (d.getFullYear() === new Date(now).getFullYear()) return tr('{month}月{day}日 {hm}', { month: d.getMonth() + 1, day: d.getDate(), hm });
  return tr('{year}年{month}月{day}日', { year: d.getFullYear(), month: d.getMonth() + 1, day: d.getDate() });
}

/** 相对时间：刚刚 / N 分钟前 / N 小时前 / N 天前 / M月D日。 */
export function formatRelative(iso: string | null | undefined, now = Date.now()): string {
  if (!iso) return tr('从未使用');
  const t = new Date(iso).getTime();
  if (Number.isNaN(t)) return '—';
  const diff = Math.max(0, now - t);
  const minute = 60000, hour = 3600000, day = 86400000;
  if (diff < minute) return tr('刚刚');
  if (diff < hour) return tr('{n} 分钟前', { n: Math.floor(diff / minute) });
  if (diff < day) return tr('{n} 小时前', { n: Math.floor(diff / hour) });
  if (diff < 7 * day) return tr('{n} 天前', { n: Math.floor(diff / day) });
  const d = new Date(t);
  return tr('{month}月{day}日', { month: d.getMonth() + 1, day: d.getDate() });
}

export function formatUptime(seconds: number | null | undefined): string {
  if (seconds == null || !Number.isFinite(seconds)) return '—';
  const s = Math.max(0, Math.floor(seconds));
  if (s < 60) return tr('{s} 秒', { s });
  if (s < 3600) return tr('{s} 分钟', { s: Math.floor(s / 60) });
  if (s < 86400) return tr('{h} 小时 {m} 分', { h: Math.floor(s / 3600), m: Math.floor((s % 3600) / 60) });
  return tr('{d} 天 {h} 小时', { d: Math.floor(s / 86400), h: Math.floor((s % 86400) / 3600) });
}

export function formatClock(ts: number): string {
  const d = new Date(ts);
  return `${pad(d.getHours())}:${pad(d.getMinutes())}:${pad(d.getSeconds())}`;
}

export function formatTimestamp(iso: string | null | undefined): string {
  if (!iso) return '—';
  const d = new Date(iso);
  if (Number.isNaN(d.getTime())) return '—';
  return `${formatFullDateTime(iso)}:${pad(d.getSeconds())}`;
}

export function clampInt(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, Math.round(value)));
}

