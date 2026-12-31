import { t as tr } from '@/i18n';
// GitHub Releases update check (frontend-only; the public repository needs no token).
// The CSP in server/src/handlers/spa.rs allows connect-src https://api.github.com.

export const MODL_REPO = 'MoTeam-cn/Fnos-DownloadManager';
export const GITHUB_LATEST_RELEASE_API = 'https://api.github.com/repos/' + MODL_REPO + '/releases/latest';
export const GITHUB_RELEASES_URL = 'https://github.com/' + MODL_REPO + '/releases';

export interface GitHubReleaseSummary {
  tag: string;
  version: string;
  name: string;
  htmlUrl: string;
  publishedAt: string | null;
  targetSha: string | null;
  notes: string;
  assets: UpdateAsset[];
}

export interface UpdateAsset {
  name: string;
  downloadUrl: string;
  size: number;
}

export type UpdateStatus = 'latest' | 'available' | 'ahead' | 'no_release' | 'error';

export interface UpdateCheckResult {
  status: UpdateStatus;
  currentVersion: string;
  currentSha: string;
  latest: GitHubReleaseSummary | null;
  checkedAt: string;
  message: string;
}

export interface GitHubReleasePayload {
  tag_name?: string;
  name?: string;
  html_url?: string;
  published_at?: string | null;
  target_commitish?: string;
  body?: string | null;
  draft?: boolean;
  assets?: { name?: string; browser_download_url?: string; size?: number }[];
}

const CACHE_TTL_MS = 10 * 60 * 1000;
let cached: { at: number; result: UpdateCheckResult } | null = null;

function normalizeVersion(raw: string): string {
  return raw.trim().replace(/^v/i, '');
}

interface ParsedVersion { major: number; minor: number; patch: number; prerelease: string[] }

function parseVersion(raw: string): ParsedVersion | null {
  const m = /^v?(\d+)\.(\d+)\.(\d+)(?:-([0-9A-Za-z.-]+))?(?:\+[0-9A-Za-z.-]+)?$/.exec(raw.trim());
  if (!m) return null;
  return {
    major: Number(m[1]),
    minor: Number(m[2]),
    patch: Number(m[3]),
    prerelease: m[4] ? m[4].split('.') : [],
  };
}

/** Compare two semantic versions; negative when a < b. Build metadata is ignored. */
export function compareSemver(a: string, b: string): number {
  const pa = parseVersion(a);
  const pb = parseVersion(b);
  if (!pa || !pb) return 0;
  if (pa.major !== pb.major) return pa.major - pb.major;
  if (pa.minor !== pb.minor) return pa.minor - pb.minor;
  if (pa.patch !== pb.patch) return pa.patch - pb.patch;
  if (!pa.prerelease.length && !pb.prerelease.length) return 0;
  if (!pa.prerelease.length) return 1;
  if (!pb.prerelease.length) return -1;
  const len = Math.max(pa.prerelease.length, pb.prerelease.length);
  for (let i = 0; i < len; i += 1) {
    const x = pa.prerelease[i];
    const y = pb.prerelease[i];
    if (x === undefined) return -1;
    if (y === undefined) return 1;
    if (x === y) continue;
    const xn = /^\d+$/.test(x) ? Number(x) : null;
    const yn = /^\d+$/.test(y) ? Number(y) : null;
    if (xn !== null && yn !== null) return xn - yn;
    if (xn !== null) return -1;
    if (yn !== null) return 1;
    return x < y ? -1 : 1;
  }
  return 0;
}

function normalizeSha(raw: string | null | undefined): string | null {
  const value = (raw ?? '').trim().toLowerCase();
  return /^[0-9a-f]{7,40}$/.test(value) ? value : null;
}

function shaMatches(currentSha: string, targetSha: string | null): boolean {
  const cur = normalizeSha(currentSha);
  if (!cur || !targetSha) return false;
  return targetSha.startsWith(cur) || cur.startsWith(targetSha);
}

function releaseSummary(payload: GitHubReleasePayload): GitHubReleaseSummary | null {
  const tag = (payload.tag_name ?? '').trim();
  if (!tag) return null;
  return {
    tag,
    version: normalizeVersion(tag),
    name: (payload.name ?? '').trim() || 'MoDL ' + tag,
    htmlUrl: (payload.html_url ?? '').trim() || (GITHUB_RELEASES_URL + '/tag/' + encodeURIComponent(tag)),
    publishedAt: payload.published_at ?? null,
    targetSha: normalizeSha(payload.target_commitish),
    notes: (payload.body ?? '').trim(),
    assets: Array.isArray(payload.assets)
      ? payload.assets
          .map((asset) => ({
            name: (asset.name ?? '').trim(),
            downloadUrl: (asset.browser_download_url ?? '').trim(),
            size: typeof asset.size === 'number' ? asset.size : 0,
          }))
          .filter((asset) => !!asset.name && !!asset.downloadUrl)
      : [],
  };
}

/** Normalize Rust target/arch values to the FPK asset naming scheme. */
export function normalizeArch(raw: string | null | undefined): 'x86_64' | 'aarch64' | null {
  const value = (raw ?? '').trim().toLowerCase();
  if (!value) return null;
  if (value.includes('x86_64') || value.includes('amd64') || value === 'x64') return 'x86_64';
  if (value.includes('aarch64') || value.includes('arm64')) return 'aarch64';
  return null;
}

export interface ReleaseDownloadLinks {
  arch: 'x86_64' | 'aarch64';
  fpk: UpdateAsset | null;
  sha256: UpdateAsset | null;
  checksums: UpdateAsset | null;
}

/** Pick the FPK and checksum assets for the running device's architecture. */
export function releaseDownloadsForArch(latest: GitHubReleaseSummary | null, arch: string | null | undefined): ReleaseDownloadLinks | null {
  const normalized = normalizeArch(arch);
  if (!latest || !normalized) return null;
  const byName = new Map(latest.assets.map((asset) => [asset.name.toLowerCase(), asset]));
  return {
    arch: normalized,
    fpk: byName.get('modl-' + normalized + '.fpk') ?? null,
    sha256: byName.get('modl-' + normalized + '.fpk.sha256') ?? null,
    checksums: byName.get('sha256sums.txt') ?? null,
  };
}

function errorResult(currentVersion: string, currentSha: string, message: string): UpdateCheckResult {
  return { status: 'error', currentVersion, currentSha, latest: null, checkedAt: new Date().toISOString(), message };
}

async function fetchLatestRelease(): Promise<GitHubReleasePayload> {
  const controller = new AbortController();
  const timer = setTimeout(() => controller.abort(), 12_000);
  try {
    const response = await fetch(GITHUB_LATEST_RELEASE_API, {
      method: 'GET',
      headers: { Accept: 'application/vnd.github+json' },
      credentials: 'omit',
      cache: 'no-store',
      signal: controller.signal,
    });
    if (response.status === 404) throw new UpdateFetchError('no_release', tr('GitHub 仓库还没有已发布的 Release。'));
    if (response.status === 403 || response.status === 429) {
      const reset = response.headers.get('x-ratelimit-reset');
      const resetText = reset ? tr('（配额重置时间 {time}）', { time: new Date(Number(reset) * 1000).toLocaleTimeString() }) : '';
      throw new UpdateFetchError('error', tr('GitHub API 请求受限，请稍后再试{reset}。', { reset: resetText }));
    }
    if (!response.ok) throw new UpdateFetchError('error', tr('GitHub API 返回 HTTP {status}。', { status: response.status }));
    return (await response.json()) as GitHubReleasePayload;
  } catch (error) {
    if (error instanceof UpdateFetchError) throw error;
    if (error instanceof DOMException && error.name === 'AbortError') {
      throw new UpdateFetchError('error', tr('检查更新超时：12 秒内未收到 GitHub API 响应。'));
    }
    throw new UpdateFetchError('error', tr('无法连接 GitHub API，请检查外网访问后重试。'));
  } finally {
    clearTimeout(timer);
  }
}

class UpdateFetchError extends Error {
  readonly status: 'no_release' | 'error';

  constructor(status: 'no_release' | 'error', message: string) {
    super(message);
    this.name = 'UpdateFetchError';
    this.status = status;
  }
}

/**
 * Query GitHub's latest Release and compare it with the running MoDL build.
 * The embedded build SHA is authoritative when it matches the Release target commit; semantic
 * version comparison is the fallback (e.g. development builds without a usable SHA).
 */
export async function checkForUpdate(currentVersion: string, currentSha: string, force = false): Promise<UpdateCheckResult> {
  if (!force && cached && Date.now() - cached.at < CACHE_TTL_MS) return cached.result;
  const checkedAt = new Date().toISOString();
  try {
    const payload = await fetchLatestRelease();
    const latest = releaseSummary(payload);
    if (!latest) {
      return { status: 'no_release', currentVersion, currentSha, latest: null, checkedAt, message: tr('GitHub Release 数据不完整，暂时无法判断版本。') };
    }
    let status: UpdateStatus;
    if (shaMatches(currentSha, latest.targetSha)) {
      status = 'latest';
    } else if (parseVersion(currentVersion) && parseVersion(latest.version)) {
      const cmp = compareSemver(currentVersion, latest.version);
      const bothShasKnown = !!normalizeSha(currentSha) && !!latest.targetSha;
      if (cmp < 0) status = 'available';
      else if (cmp > 0) status = 'ahead';
      else status = bothShasKnown ? 'available' : 'latest';
    } else {
      status = 'available';
    }
    const message = status === 'available'
      ? tr('发现新版本 {tag}', { tag: latest.tag })
      : status === 'ahead'
        ? tr('当前版本 v{current} 高于最新 Release {tag}（开发构建尚未发布）。', { current: currentVersion, tag: latest.tag })
        : tr('当前版本已是最新 ({tag})。', { tag: latest.tag });
    const result: UpdateCheckResult = {
      status,
      currentVersion,
      currentSha,
      latest,
      checkedAt,
      message,
    };
    cached = { at: Date.now(), result };
    return result;
  } catch (error) {
    const status = error instanceof UpdateFetchError ? error.status : 'error';
    const message = error instanceof UpdateFetchError ? error.message : tr('检查更新失败，请稍后重试。');
    const result: UpdateCheckResult = { status, currentVersion, currentSha, latest: null, checkedAt, message };
    if (status === 'no_release') cached = { at: Date.now(), result };
    return result;
  }
}

export function clearUpdateCheckCache(): void { cached = null; }
