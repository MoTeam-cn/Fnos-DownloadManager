import type { TaskFileContext, TaskFileContextReason } from '@/types/api';

export type FileContextTone = 'ok' | 'warn' | 'danger' | 'muted' | 'loading';

const REASON_LABELS: Record<TaskFileContextReason, string> = {
  task_not_complete: '任务尚未完成',
  no_files: '任务没有可检查的文件',
  no_authorized_dir: '尚未授权下载目录',
  path_unauthorized: '任务目录不在授权目录内',
  path_unsafe: '任务文件路径不安全，已跳过检查',
  dir_unavailable: '无法访问任务目录',
  check_failed: '检查任务文件失败',
};

export function fileContextReasonLabel(reason: TaskFileContextReason | null): string {
  return reason ? REASON_LABELS[reason] : '无法检查文件';
}

const SHORT_REASON_LABELS: Record<TaskFileContextReason, string> = {
  task_not_complete: '未完成',
  no_files: '无可检查文件',
  no_authorized_dir: '未授权目录',
  path_unauthorized: '目录未授权',
  path_unsafe: '路径不安全',
  dir_unavailable: '目录不可用',
  check_failed: '检查失败',
};

/** 列表行用的简短状态（抽屉里用完整版）。 */
export function fileContextShortLabel(ctx: TaskFileContext | null | undefined, loading = false, error = ''): string {
  if (loading) return '检查文件中…';
  if (error) return '检查失败';
  if (!ctx) return '文件状态未知';
  switch (ctx.status) {
    case 'available': return '文件存在';
    case 'partial': return `部分缺失 ${ctx.existingFiles.length}/${ctx.files.length}`;
    case 'missing': return '文件不存在';
    default: return ctx.reason ? SHORT_REASON_LABELS[ctx.reason] : '无法检查';
  }
}

/** 列表行 / 抽屉里展示的简短状态文案。 */
export function fileContextLabel(ctx: TaskFileContext | null | undefined, loading = false, error = ''): string {
  if (loading) return '检查文件中…';
  if (error) return '文件状态检查失败';
  if (!ctx) return '文件状态未知';
  switch (ctx.status) {
    case 'available': return '文件存在';
    case 'partial': return `部分文件缺失（${ctx.existingFiles.length}/${ctx.files.length}）`;
    case 'missing': return '文件不存在';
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
  if (loading) return '正在确认任务文件是否仍在磁盘上…';
  if (error) return error;
  if (!ctx) return '';
  switch (ctx.status) {
    case 'available':
      return ctx.files.length > 1
        ? `已确认 ${ctx.files.length} 个文件仍在磁盘上。`
        : '已确认文件仍在磁盘上。';
    case 'partial':
      return `有 ${ctx.missingFiles.length} 个文件已不在原位置，可能被移动、重命名或删除。`;
    case 'missing':
      return '未找到任务文件，可能已被移动、重命名或删除。';
    default:
      if (ctx.reason === 'task_not_complete') return '下载完成后才会检查本地文件。';
      if (ctx.reason === 'no_authorized_dir' || ctx.reason === 'path_unauthorized') {
        return '任务目录已不在当前 fnOS 授权目录内，无法检查或打开文件。';
      }
      if (ctx.reason === 'path_unsafe') {
        return '任务路径包含越界或符号链接，出于安全考虑已跳过检查。';
      }
      if (ctx.reason === 'no_files') return '任务没有可检查的本地文件。';
      return '当前无法读取本地文件状态，请稍后重试。';
  }
}

export function fileContextPathList(ctx: TaskFileContext, limit = 3): string {
  const names = ctx.missingFiles.slice(0, limit).map((path) => path.split(/[\\/]/).pop() || path);
  const rest = ctx.missingFiles.length - names.length;
  return rest > 0 ? `${names.join('、')} 等 ${ctx.missingFiles.length} 个文件` : names.join('、');
}
