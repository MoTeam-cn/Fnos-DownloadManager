import { t as tr } from '@/i18n';
// @trimjs/web-app is the official fnOS micro-app SDK. It is loaded lazily so standalone/
// development builds never pay for it unless a page asks for the native directory picker.
import type { TrimApp } from '@trimjs/web-app';

export type FnosHostKind = 'hosted' | 'mobile' | 'standalone' | 'unavailable';
export type SharedDirectoryPickStatus = 'authorized' | 'cancelled' | 'admin_required' | 'unsupported' | 'failed';

export interface SharedDirectoryPickResult {
  status: SharedDirectoryPickStatus;
  paths: string[];
  message: string;
}

interface FnosRuntime {
  kind: FnosHostKind;
  app: TrimApp | null;
}

const ADMIN_REQUIRED_CODES = new Set([1, 1_000_002, 1_003_201]);
const UNSUPPORTED_CODES = new Set([1_000_030, 1_000_300, 1_003_103]);
let runtimePromise: Promise<FnosRuntime> | null = null;

function result(status: SharedDirectoryPickStatus, message = '', paths: string[] = []): SharedDirectoryPickResult {
  return { status, message, paths };
}

async function loadRuntime(): Promise<FnosRuntime> {
  try {
    const module = await import('@trimjs/web-app');
    const app = new module.TrimApp();
    await app.ready();
    const kind: FnosHostKind = app.isStandaloneWeb ? 'standalone' : app.isWeb ? 'hosted' : 'mobile';
    return { kind, app };
  } catch {
    return { kind: 'unavailable', app: null };
  }
}

function runtime(): Promise<FnosRuntime> {
  if (!runtimePromise) runtimePromise = loadRuntime();
  return runtimePromise;
}

/** Detect where MoDL is embedded: fnOS desktop iframe (hosted), fnOS mobile app, or standalone browser. */
export async function getFnosHostKind(): Promise<FnosHostKind> {
  return (await runtime()).kind;
}

function errorMessage(error: unknown): string {
  if (error instanceof Error) return error.message.trim();
  return String(error).trim();
}

function isAdminMessage(message: string): boolean {
  const normalized = message.toLowerCase();
  return normalized.includes(tr('仅管理员')) || normalized.includes('administrator') || normalized.includes('admin permission');
}

function isUnsupportedMessage(message: string): boolean {
  const normalized = message.toLowerCase();
  return normalized.includes('not supported') || normalized.includes('unsupported') || normalized.includes('app runtime');
}

/**
 * Open fnOS's native shared-folder picker and authorize the chosen directory for MoDL.
 * This is the same `pickSharedFile()` flow fnos-motrix uses; the host writes the authorization
 * and the caller must then ask the server to refresh its allow-list from the fnOS gateway.
 */
export async function pickSharedDirectory(): Promise<SharedDirectoryPickResult> {
  const { kind, app } = await runtime();
  if (!app || kind === 'standalone' || kind === 'unavailable') return result('unsupported');
  try {
    const response = await app.pickSharedFile({
      title: tr('选择 MoDL 下载目录'),
      okText: tr('授权此目录'),
      creatable: true,
      sidebarGroup: ['myFiles', 'otherShare', 'external', 'remote', 'favorites', 'team'],
    });
    if (response === undefined) return result('cancelled');
    if (response.code === 0) return result('authorized', '', response.data ?? []);
    if (ADMIN_REQUIRED_CODES.has(response.code) || isAdminMessage(response.msg ?? '')) return result('admin_required', response.msg ?? '');
    if (UNSUPPORTED_CODES.has(response.code) || isUnsupportedMessage(response.msg ?? '')) return result('unsupported', response.msg ?? '');
    return result('failed', response.msg ?? '');
  } catch (error) {
    const message = errorMessage(error);
    if (message === 'Operation failed') return result('cancelled');
    if (isAdminMessage(message)) return result('admin_required', message);
    if (isUnsupportedMessage(message)) return result('unsupported', message);
    return result('failed', message);
  }
}

export type FnosHostActionStatus = 'opened' | 'unsupported' | 'failed';

export interface FnosHostActionResult {
  status: FnosHostActionStatus;
  message?: string;
}

function isUnsupportedError(error: unknown, message: string): boolean {
  const code = (error as { code?: unknown } | null)?.code;
  if (code === 'NotSupportedInExtensionHost') return true;
  return isUnsupportedMessage(message) || message.includes('not a function');
}

async function runHostAction(action: (app: TrimApp) => Promise<unknown> | unknown): Promise<FnosHostActionResult> {
  const { kind, app } = await runtime();
  if (!app || kind === 'standalone' || kind === 'unavailable') return { status: 'unsupported' };
  try {
    await action(app);
    return { status: 'opened' };
  } catch (error) {
    const message = errorMessage(error);
    if (isUnsupportedError(error, message)) return { status: 'unsupported', message };
    return { status: 'failed', message };
  }
}

/** Open a single file with the host's default app (fnOS desktop iframe or mobile app only). */
export async function openFile(path: string): Promise<FnosHostActionResult> {
  const target = path.trim();
  if (!target) return { status: 'failed' };
  return runHostAction((app) => app.openFile(target));
}

/** Reveal a file or directory in the fnOS file manager (desktop iframe or mobile app only). */
export async function openFileManager(path: string): Promise<FnosHostActionResult> {
  const target = path.trim();
  if (!target) return { status: 'failed' };
  return runHostAction((app) => app.openFileManager(target));
}

/** Show fnOS's native file details sheet for one or more paths. */
export async function showFileDetails(paths: string[]): Promise<FnosHostActionResult> {
  const targets = paths.map((path) => path.trim()).filter((path) => path.length > 0);
  if (targets.length === 0) return { status: 'failed' };
  return runHostAction((app) => app.showFileDetails(targets));
}

/** Test hook: reset the lazily initialised host runtime. */
export function resetFnosHostRuntimeForTests(): void { runtimePromise = null; }
