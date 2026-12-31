import { t as tr } from '@/i18n';
import type { TaskFileContext, TaskFileContextReason } from '@/types/api';

export type FileContextTone = 'ok' | 'warn' | 'danger' | 'muted' | 'loading';

const REASON_LABELS: Record<TaskFileContextReason, string> = {
  get task_not_complete() { return tr('任务尚未完成'); },
  get no_files() { return tr('任务没有可检查的文件'); },
  get no_authorized_dir() { return tr('尚未授权下载目录'); },
  get path_unauthorized() { return tr('任务目录不在授权目录内'); },
  get path_unsafe() { return tr('任务文件路径不安全，已跳过检查'); },
  get dir_unavailable() { return tr('无法访问任务目录'); },
  get check_failed() { return tr('检查任务文件失败'); },
};

export function fileContextReasonLabel(reason: TaskFileContextReason | null): string {
  return reason ? REASON_LABELS[reason] : tr('无法检查文件');
}

const SHORT_REASON_LABELS: Record<TaskFileContextReason, string> = {
  get task_not_complete() { return tr('未完成'); },
  get no_files() { return tr('无可检查文件'); },
  get no_authorized_dir() { return tr('未授权目录'); },
  get path_unauthorized() { return tr('目录未授权'); },
  get path_unsafe() { return tr('路径不安全'); },
  get dir_unavailable() { return tr('目录不可用'); },
  get check_failed() { return tr('检查失败'); },
};

/** 列表行用的简短状态（抽屉里用完整版）。 */
export function fileContextShortLabel(ctx: TaskFileContext | null | undefined, loading = false, error = ''): string {
  if (loading) return tr('检查文件中…');
  if (error) return tr('检查失败');
  if (!ctx) return tr('文件状态未知');
  switch (ctx.status) {
    case 'available': return tr('文件存在');
    case 'partial': return tr('部分缺失 {existing}/{total}', { existing: ctx.existingFiles.length, total: ctx.files.length });
    case 'missing': return tr('文件不存在');
    default: return ctx.reason ? SHORT_REASON_LABELS[ctx.reason] : tr('无法检查');
  }
}

/** 列表行 / 抽屉里展示的简短状态文案。 */
export function fileContextLabel(ctx: TaskFileContext | null | undefined, loading = false, error = ''): string {
  if (loading) return tr('检查文件中…');
  if (error) return tr('文件状态检查失败');
  if (!ctx) return tr('文件状态未知');
  switch (ctx.status) {
    case 'available': return tr('文件存在');
    case 'partial': return tr('部分文件缺失（{existing}/{total}）', { existing: ctx.existingFiles.length, total: ctx.files.length });
    case 'missing': return tr('文件不存在');
    default: return fileContextReasonLabel(ctx.reason);
  }
}

export function fileContextTone(ctx: TaskFileContext | null | undefined, loading = false, error = ''): FileContextTone {
  if (loading) return 'loading';
  if (error) return 'warn';
  if (!ctx) return 'muted';
  switch (ctx.status) {
    case 'available': return 'ok';
    case 'partial': return 'warn';
    case 'missing': return 'danger';
    default: return 'muted';
  }
}

/** 状态下方的解释：为什么缺失 / 为什么不能检查 / 宿主说明由组件另行展示。 */
export function fileContextNote(ctx: TaskFileContext | null | undefined, loading = false, error = ''): string {
  if (loading) return tr('正在确认任务文件是否仍在磁盘上…');
  if (error) return error;
  if (!ctx) return '';
  switch (ctx.status) {
    case 'available':
      return ctx.files.length > 1
        ? tr('已确认 {n} 个文件仍在磁盘上。', { n: ctx.files.length })
        : tr('已确认文件仍在磁盘上。');
    case 'partial':
      return tr('有 {n} 个文件已不在原位置，可能被移动、重命名或删除。', { n: ctx.missingFiles.length });
    case 'missing':
      return tr('未找到任务文件，可能已被移动、重命名或删除。');
    default:
      if (ctx.reason === 'task_not_complete') return tr('下载完成后才会检查本地文件。');
      if (ctx.reason === 'no_authorized_dir' || ctx.reason === 'path_unauthorized') {
        return tr('任务目录已不在当前 fnOS 授权目录内，无法检查或打开文件。');
      }
      if (ctx.reason === 'path_unsafe') {
        return tr('任务路径包含越界或符号链接，出于安全考虑已跳过检查。');
      }
      if (ctx.reason === 'no_files') return tr('任务没有可检查的本地文件。');
      return tr('当前无法读取本地文件状态，请稍后重试。');
  }
}

export function fileContextPathList(ctx: TaskFileContext, limit = 3): string {
  const names = ctx.missingFiles.slice(0, limit).map((path) => path.split(/[\\/]/).pop() || path);
  const rest = ctx.missingFiles.length - names.length;
  return rest > 0 ? tr('{names} 等 {n} 个文件', { names: names.join(tr('、')), n: ctx.missingFiles.length }) : names.join(tr('、'));
}
