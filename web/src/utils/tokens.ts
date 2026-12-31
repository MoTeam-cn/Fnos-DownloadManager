import { t as tr } from '@/i18n';
import type { ApiToken, RpcScope, AuditEntry } from '@/types/api';

export const SCOPE_INFO: Record<RpcScope, { label: string; description: string }> = {
  read: { label: 'read', get description() { return tr('查看任务列表、状态与文件信息'); } },
  add: { label: 'add', get description() { return tr('添加 URL / 磁力 / 种子任务'); } },
  control: { label: 'control', get description() { return tr('暂停、继续、重试、移除与删除任务'); } },
  manage: { label: 'manage', get description() { return tr('修改全局设置、清理下载结果'); } },
};

export const ALL_SCOPES: RpcScope[] = ['read', 'add', 'control', 'manage'];

export interface TokenTemplate {
  id: 'pikpak' | 'readonly' | 'full' | 'custom';
  name: string;
  hint: string;
  scopes: RpcScope[];
  recommended?: boolean;
}

export const TOKEN_TEMPLATES: TokenTemplate[] = [
  { id: 'pikpak', get name() { return tr('PikPakWeb 推送'); }, get hint() { return tr('read + add，够 PikPakWeb 探活、轮询与推送'); }, scopes: ['read', 'add'], recommended: true },
  { id: 'readonly', get name() { return tr('只读监控'); }, get hint() { return tr('只允许查看任务与状态'); }, scopes: ['read'] },
  { id: 'full', get name() { return tr('完全控制'); }, get hint() { return tr('四个 scope 全选，等同于管理员级 RPC 客户端'); }, scopes: ['read', 'add', 'control', 'manage'] },
  { id: 'custom', get name() { return tr('自定义'); }, get hint() { return tr('自己勾选权限范围'); }, scopes: [] },
];

export type TokenStatus = 'active' | 'disabled' | 'expired';
export type TokenFilter = 'all' | 'active' | 'disabled' | 'expired' | 'stale';

export function tokenStatus(token: ApiToken, now = Date.now()): TokenStatus {
  if (token.disabled) return 'disabled';
  if (token.expires_at && new Date(token.expires_at).getTime() <= now) return 'expired';
  return 'active';
}

export const TOKEN_STATUS_LABELS: Record<TokenStatus, string> = { get active() { return tr('已启用'); }, get disabled() { return tr('已禁用'); }, get expired() { return tr('已过期'); } };

/** “超过 7 天没用”：已启用但最近使用时间超过 7 天，或从未使用。 */
export function isTokenStale(token: ApiToken, now = Date.now()): boolean {
  if (tokenStatus(token, now) !== 'active') return false;
  if (!token.last_used_at) return true;
  return now - new Date(token.last_used_at).getTime() > 7 * 86400000;
}

export function filterTokens(tokens: ApiToken[], filter: TokenFilter, now = Date.now()): ApiToken[] {
  if (filter === 'all') return tokens;
  if (filter === 'stale') return tokens.filter((t) => isTokenStale(t, now));
  return tokens.filter((t) => tokenStatus(t, now) === filter);
}

export function countTokenFilters(tokens: ApiToken[], now = Date.now()): Record<TokenFilter, number> {
  return {
    all: tokens.length,
    active: tokens.filter((t) => tokenStatus(t, now) === 'active').length,
    disabled: tokens.filter((t) => tokenStatus(t, now) === 'disabled').length,
    expired: tokens.filter((t) => tokenStatus(t, now) === 'expired').length,
    stale: tokens.filter((t) => isTokenStale(t, now)).length,
  };
}

export const TOKEN_FILTER_LABELS: Record<TokenFilter, string> = { get all() { return tr('全部'); }, get active() { return tr('已启用'); }, get disabled() { return tr('已禁用'); }, get expired() { return tr('已过期'); }, get stale() { return tr('超过 7 天未使用'); } };

export type ExpiryPreset = 'never' | '30' | '90' | '365' | 'custom';

export function expiryFromPreset(preset: ExpiryPreset, customDate?: string, now = Date.now()): string | null {
  if (preset === 'never') return null;
  if (preset === 'custom') {
    if (!customDate) return null;
    const d = new Date(`${customDate}T23:59:59`);
    return Number.isNaN(d.getTime()) ? null : d.toISOString();
  }
  const days = Number(preset);
  return new Date(now + days * 86400000).toISOString();
}

export function scopeSummary(scopes: RpcScope[]): string {
  return ALL_SCOPES.filter((s) => scopes.includes(s)).join(' + ') || tr('无权限');
}

export function lastUsedSummary(token: ApiToken, now = Date.now()): string {
  if (!token.last_used_at) return tr('从未使用');
  const rel = token.last_used_at;
  const diff = now - new Date(rel).getTime();
  if (diff < 60000) return tr('刚刚');
  if (diff < 3600000) return tr('{n} 分钟前', { n: Math.floor(diff / 60000) });
  if (diff < 86400000) return tr('{n} 小时前', { n: Math.floor(diff / 3600000) });
  return tr('{n} 天前', { n: Math.floor(diff / 86400000) });
}

export function activityOutcomeLabel(e: AuditEntry): string {
  if (e.outcome === 'ok') return tr('成功');
  if (e.outcome === 'denied') return tr('拒绝');
  return tr('错误');
}

