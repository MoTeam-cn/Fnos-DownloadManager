import { t as tr } from '@/i18n';
import { nextTick } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useTasksStore } from '@/stores/tasks';
import { useUiStore } from '@/stores/ui';
import { FNOS_HOST_ONLY_MESSAGE, useFnosHost } from '@/composables/useFnosHost';
import { openFile, openFileManager, showFileDetails, type FnosHostActionResult } from '@/services/fnosHost';
import { errorMessage } from '@/utils/errors';
import { copyText } from '@/utils/clipboard';
import { fileContextLabel } from '@/utils/fileContext';
import { taskDisplayName } from '@/utils/task';
import type { BulkAction, BulkOutcome, Task, TaskFileContext } from '@/types/api';

export interface BatchInputItem { gid: string; name: string; ok: boolean; message?: string; }

export function useTaskActions() {
  const router = useRouter();
  const route = useRoute();
  const tasks = useTasksStore();
  const ui = useUiStore();
  const host = useFnosHost();

  function openTask(task: Task): void {
    if (route.query.task === task.gid) return;
    tasks.setLastFocused(task.gid);
    ui.setDrawerPushed(true);
    void router.push({ path: route.path, query: { ...route.query, task: task.gid } });
  }

  /** 打开磁链文件确认对话框（列表行与详情抽屉共用）。 */
  function openMagnetConfirm(task: Task): void {
    ui.openMagnetConfirm(task.gid);
  }

  async function togglePause(task: Task): Promise<void> {
    try {
      await tasks.pauseOrResume(task);
    } catch (e) {
      ui.pushToast(errorMessage(e, tr('操作失败，任务状态可能已变化。')), { tone: 'error' });
    }
  }

  async function retry(task: Task): Promise<void> {
    try {
      await tasks.retryTask(task);
      ui.pushToast(tr('已重新加入队列'), { tone: 'success' });
    } catch (e) {
      ui.pushToast(errorMessage(e, tr('重试失败，请稍后再试。')), { tone: 'error' });
    }
  }

  async function copyWithToast(text: string | undefined, okMessage: string, emptyMessage: string): Promise<void> {
    if (!text) { ui.pushToast(emptyMessage, { tone: 'warning' }); return; }
    const ok = await copyText(text);
    if (ok) ui.pushToast(okMessage, { tone: 'success' });
    else ui.pushToast(tr('复制失败，请手动选择文本复制。'), { tone: 'error' });
  }

  function copySource(task: Task): Promise<void> {
    const uri = task.uris?.[0];
    return copyWithToast(uri, tr('已复制源链接'), tr('这个任务没有可复制的源链接'));
  }

  function copyPath(task: Task): Promise<void> {
    return copyWithToast(task.dir, tr('已复制路径'), tr('这个任务没有保存路径'));
  }

  function copyGid(task: Task): Promise<void> {
    return copyWithToast(task.gid, tr('已复制 GID'), tr('没有 GID'));
  }

  // ── 本地文件动作：每次打开前强制重取文件上下文，绝不使用渲染时的旧路径 ──────
  async function ensureHostForFileAction(): Promise<boolean> {
    const kind = await host.detect();
    if (kind === 'hosted' || kind === 'mobile') return true;
    ui.pushToast(FNOS_HOST_ONLY_MESSAGE, { tone: 'warning', duration: 6000 });
    return false;
  }

  function handleHostResult(result: FnosHostActionResult): void {
    if (result.status === 'opened') return;
    if (result.status === 'unsupported') {
      ui.pushToast(FNOS_HOST_ONLY_MESSAGE, { tone: 'warning', duration: 6000 });
      return;
    }
    ui.pushToast(result.message || tr('调用飞牛文件功能失败，请稍后重试。'), { tone: 'error', duration: 5200 });
  }

  async function freshFileContext(task: Task): Promise<TaskFileContext | null> {
    const context = await tasks.loadFileContext(task.gid, true);
    if (!context) {
      ui.pushToast(tasks.fileContextErrors[task.gid] || tr('无法读取任务文件信息，请稍后重试。'), { tone: 'error', duration: 5200 });
    }
    return context;
  }

  /** 单文件任务：用 fnOS 默认应用打开；路径取自刚重新检查的上下文。 */
  async function openTaskFile(task: Task): Promise<void> {
    if (!(await ensureHostForFileAction())) return;
    const context = await freshFileContext(task);
    if (!context) return;
    if (!context.openFilePath) {
      ui.pushToast(tr('这个任务没有可单独打开的文件；多文件任务请在文件管理器中查看。'), { tone: 'warning', duration: 4200 });
      return;
    }
    handleHostResult(await openFile(context.openFilePath));
  }

  /** 在 fnOS 文件管理器中定位文件 / 打开任务目录。 */
  async function openTaskFileManager(task: Task): Promise<void> {
    if (!(await ensureHostForFileAction())) return;
    const context = await freshFileContext(task);
    if (!context) return;
    if (!context.fileManagerPath) {
      ui.pushToast(fileContextLabel(context), { tone: 'warning', duration: 4200 });
      return;
    }
    handleHostResult(await openFileManager(context.fileManagerPath));
  }

  /** 打开 fnOS 原生的文件详情面板。 */
  async function showTaskFileDetails(task: Task): Promise<void> {
    if (!(await ensureHostForFileAction())) return;
    const context = await freshFileContext(task);
    if (!context) return;
    if (!context.detailPaths.length) {
      ui.pushToast(fileContextLabel(context), { tone: 'warning', duration: 4200 });
      return;
    }
    handleHostResult(await showFileDetails(context.detailPaths));
  }

  function askDelete(mode: 'remove' | 'delete' | 'clear', gids: string[], origin: 'row' | 'menu' | 'bulk' | 'drawer' | 'shortcut' | 'toolbar' = 'row'): void {
    if (!gids.length) return;
    ui.askDelete(mode, gids, origin);
  }

  function nameFor(gid: string, before: Map<string, Task>): string {
    const t = before.get(gid);
    return t ? taskDisplayName(t) : gid.slice(0, 10);
  }

  function outcomesToItems(outcomes: BulkOutcome[], before: Map<string, Task>): BatchInputItem[] {
    return outcomes.map((o) => ({ gid: o.gid, name: nameFor(o.gid, before), ok: o.ok, ...(o.message ? { message: o.message } : {}) }));
  }

  async function executeBulk(action: 'pause' | 'unpause' | 'retry', gids: string[], title: string): Promise<void> {
    if (!gids.length) return;
    const before = new Map(tasks.tasks.map((t) => [t.gid, t]));
    let outcomes: BulkOutcome[];
    try {
      outcomes = await tasks.runBulk(action, gids);
    } catch (e) {
      ui.pushToast(errorMessage(e, tr('批量操作失败，请稍后重试。')), { tone: 'error' });
      return;
    }
    const ok = outcomes.filter((o) => o.ok).length;
    const fail = outcomes.length - ok;
    const verb = action === 'pause' ? tr('已暂停') : action === 'unpause' ? tr('已继续') : tr('已重试');
    const summary = tr('{verb} {ok} 个任务{fail}', { verb, ok, fail: fail ? tr('，{n} 个失败', { n: fail }) : '' });
    const items = outcomesToItems(outcomes, before);
    ui.setBatchResult({
      title,
      summary,
      tone: fail === 0 ? 'success' : ok === 0 ? 'danger' : 'warning',
      items,
    });
    if (fail > 0) ui.pushToast(tr('{title}：{ok} 个成功，{fail} 个失败，详情见列表上方', { title, ok, fail }), { tone: 'warning', duration: 5000 });
  }

  async function bulkPause(): Promise<void> { await executeBulk('pause', [...tasks.selected], tr('批量暂停')); }
  async function bulkResume(): Promise<void> { await executeBulk('unpause', [...tasks.selected], tr('批量继续')); }
  async function bulkRetry(): Promise<void> { await executeBulk('retry', [...tasks.selected], tr('批量重试')); }

  function bulkRequestDelete(mode: 'remove' | 'delete'): void {
    if (!tasks.selected.length) return;
    ui.askDelete(mode, [...tasks.selected], 'bulk');
  }

  async function pauseAll(): Promise<void> {
    const gids = tasks.tasks.filter((t) => t.status === 'active' || t.status === 'waiting').map((t) => t.gid);
    if (!gids.length) { ui.pushToast(tr('没有可以暂停的任务'), { tone: 'default' }); return; }
    await executeBulk('pause', gids, tr('全部暂停'));
  }

  async function resumeAll(): Promise<void> {
    // 待确认的磁链任务虽然状态是 paused，但必须由用户确认文件后才能开始。
    const gids = tasks.tasks.filter((t) => t.status === 'paused' && !t.awaitingConfirmation).map((t) => t.gid);
    if (!gids.length) { ui.pushToast(tr('没有已暂停的任务'), { tone: 'default' }); return; }
    await executeBulk('unpause', gids, tr('全部继续'));
  }

  async function retryAll(): Promise<void> {
    const gids = tasks.tasks.filter((t) => t.status === 'error').map((t) => t.gid);
    if (!gids.length) { ui.pushToast(tr('没有失败的任务'), { tone: 'default' }); return; }
    await executeBulk('retry', gids, tr('全部重试'));
  }

  function requestClearCompleted(): void {
    const gids = tasks.tasks.filter((t) => t.status === 'complete').map((t) => t.gid);
    if (!gids.length) { ui.pushToast(tr('没有已完成的任务'), { tone: 'default' }); return; }
    ui.askDelete('clear', gids, 'toolbar');
  }

  /** 执行两种语义的删除（由 DeleteDialog 确认后调用）。 */
  async function executeDelete(mode: 'remove' | 'delete' | 'clear', gids: string[]): Promise<void> {
    if (!gids.length) return;
    const before = new Map(tasks.tasks.map((t) => [t.gid, t]));
    const removedTargets = gids.map((gid) => before.get(gid)).filter((t): t is Task => !!t);
    let outcomes: BulkOutcome[];
    try {
      outcomes = await tasks.removeTasks(gids, mode === 'delete');
    } catch (e) {
      ui.pushToast(errorMessage(e, tr('操作失败，请稍后重试。')), { tone: 'error' });
      return;
    }
    const okOutcomes = outcomes.filter((o) => o.ok);
    const ok = okOutcomes.length;
    const fail = outcomes.length - ok;
    const removedSet = new Set(okOutcomes.map((o) => o.gid));
    // 抽屉正开着被删除的任务 → 关闭抽屉
    const currentGid = typeof route.query.task === 'string' ? route.query.task : null;
    if (currentGid && removedSet.has(currentGid)) {
      if (ui.drawerPushed) { ui.setDrawerPushed(false); router.back(); }
      else { const q = { ...route.query }; delete q.task; await router.replace({ path: route.path, query: q }); }
    }

    if (gids.length === 1) {
      const target = removedTargets[0];
      if (ok === 1) {
        if (mode === 'delete') ui.pushToast(tr('已删除「{name}」及其文件', { name: target ? taskDisplayName(target) : tr('任务') }), { tone: 'success', duration: 4200 });
        else if (mode === 'clear') ui.pushToast(tr('已清除记录，文件保留在原位置'), { tone: 'success' });
        else ui.pushToast(tr('已移除，文件保留在 {dir}', { dir: target?.dir ?? tr('原位置') }), { tone: 'success', duration: 4600 });
      } else {
        const message = outcomes[0]?.message ?? tr('操作失败');
        ui.pushToast(message, { tone: 'error' });
        ui.setBatchResult({ title: mode === 'delete' ? tr('删除任务和文件') : tr('移除任务'), summary: tr('操作失败：{message}', { message }), tone: 'danger', items: outcomesToItems(outcomes, before) });
      }
      return;
    }

    const title = mode === 'delete' ? tr('批量删除') : mode === 'clear' ? tr('清空已完成') : tr('批量移除');
    let summary: string;
    if (mode === 'delete') summary = tr('已删除 {ok} 个任务及其文件{fail}', { ok, fail: fail ? tr('，{n} 个失败', { n: fail }) : '' });
    else if (mode === 'clear') summary = tr('已清除 {ok} 条记录，文件保留在原位置{fail}', { ok, fail: fail ? tr('，{n} 个失败', { n: fail }) : '' });
    else summary = tr('已移除 {ok} 个任务，文件保留在原位置{fail}', { ok, fail: fail ? tr('，{n} 个失败', { n: fail }) : '' });
    ui.setBatchResult({ title, summary, tone: fail === 0 ? 'success' : ok === 0 ? 'danger' : 'warning', items: outcomesToItems(outcomes, before) });
    if (fail > 0) ui.pushToast(tr('{title}：{ok} 个成功，{fail} 个失败，详情见列表上方', { title, ok, fail }), { tone: 'warning', duration: 5000 });
  }

  /** 新建任务全部成功后：关闭对话框、切到下载视图并滚动 / 高亮新任务。 */
  async function notifyTasksAdded(gids: string[], opts: { magnetPending?: boolean } = {}): Promise<void> {
    ui.closeNewTask();
    ui.pushToast(
      opts.magnetPending ? tr('已添加 {n} 个任务，磁链解析完成后请选择文件并确认', { n: gids.length }) : tr('已添加 {n} 个任务', { n: gids.length }),
      { tone: 'success', duration: opts.magnetPending ? 5200 : 3600 },
    );
    if (route.name !== 'downloads') await router.push({ name: 'downloads' });
    else if (route.query.filter || route.query.q || route.query.task) await router.replace({ name: 'downloads' });
    await nextTick();
    tasks.setActiveView('downloads');
    tasks.setFilter('all');
    tasks.setSearch('');
    tasks.requestReveal(gids);
  }

  return {
    openTask, openMagnetConfirm, togglePause, retry, copySource, copyPath, copyGid, askDelete,
    openTaskFile, openTaskFileManager, showTaskFileDetails,
    bulkPause, bulkResume, bulkRetry, bulkRequestDelete, executeBulk, executeDelete,
    pauseAll, resumeAll, retryAll, requestClearCompleted, notifyTasksAdded,
  };
}

export type { BulkAction };
