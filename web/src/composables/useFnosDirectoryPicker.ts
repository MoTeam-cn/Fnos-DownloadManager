import { t as tr } from '@/i18n';
// Shared client-side flow for the in-app fnOS directory picker button:
// pick in the fnOS native dialog -> refresh server allow-list from fnOS gateway -> toast.
import { computed, onMounted, ref } from 'vue';
import { useSettingsStore } from '@/stores/settings';
import { useUiStore } from '@/stores/ui';
import { errorMessage } from '@/utils/errors';
import { getFnosHostKind, pickSharedDirectory, type FnosHostKind } from '@/services/fnosHost';

export function useFnosDirectoryPicker() {
  const settings = useSettingsStore();
  const ui = useUiStore();
  const hostKind = ref<FnosHostKind | null>(null);
  const hostChecking = ref(false);
  const picking = ref(false);
  const canPick = computed(() => hostKind.value === 'hosted' || hostKind.value === 'mobile');

  async function detectHost(): Promise<void> {
    if (hostChecking.value) return;
    hostChecking.value = true;
    try { hostKind.value = await getFnosHostKind(); } catch { hostKind.value = 'unavailable'; }
    finally { hostChecking.value = false; }
  }

  async function refreshAfterPick(selectedPaths: string[]): Promise<void> {
    let lastError: unknown = null;
    const selectedVisible = (): boolean => selectedPaths.length === 0
      ? settings.hasDirs
      : selectedPaths.some((path) => settings.authorizedDirs.includes(path));
    for (let attempt = 0; attempt < 3; attempt += 1) {
      if (attempt > 0) await new Promise((resolve) => setTimeout(resolve, 800 * attempt));
      // Prefer the authoritative fnOS gateway list. fnOS may also invoke config_callback after
      // changing shared access, which makes MoDL restart; retries cover that short outage.
      try {
        await settings.refreshAuthorizedDirs();
        if (settings.hasDirs || selectedPaths.length === 0) return;
      } catch (error) {
        lastError = error;
      }
      // Fallback: after a restart the server has re-read TRIM_DATA_ACCESSIBLE_PATHS from env.
      try {
        await settings.load(true);
      } catch (error) {
        lastError = error;
      }
      if (selectedVisible()) return;
    }
    if (lastError) throw lastError;
  }

  async function pickDirectory(): Promise<boolean> {
    if (picking.value) return false;
    if (hostKind.value === null) await detectHost();
    if (!canPick.value) {
      ui.pushToast(tr('当前是独立浏览器页面，飞牛目录弹窗只能在 fnOS 桌面或手机 App 内打开；请从飞牛应用入口进入 MoDL，或到 fnOS 应用设置授权目录。'), { tone: 'warning', duration: 6500 });
      return false;
    }
    picking.value = true;
    try {
      const picked = await pickSharedDirectory();
      if (picked.status === 'cancelled') return false;
      if (picked.status === 'admin_required') {
        ui.pushToast(tr('只有 fnOS 管理员可以授权目录，请用管理员账号登录飞牛后重试。'), { tone: 'warning', duration: 5500 });
        return false;
      }
      if (picked.status === 'unsupported') {
        ui.pushToast(tr('当前页面没有飞牛宿主能力，请从飞牛桌面或手机 App 打开 MoDL；也可以在 fnOS 应用设置里授权目录。'), { tone: 'warning', duration: 6500 });
        return false;
      }
      if (picked.status !== 'authorized') {
        ui.pushToast(picked.message || tr('调用飞牛目录选择器失败，请稍后重试。'), { tone: 'error', duration: 5500 });
        return false;
      }
      await refreshAfterPick(picked.paths);
      if (!settings.hasDirs) {
        ui.pushToast(tr('目录已授权，但 MoDL 暂未读取到新的授权目录，请稍候点「刷新」重试。'), { tone: 'warning', duration: 5500 });
        return false;
      }
      ui.pushToast(tr('已授权并加载新的下载目录'), { tone: 'success' });
      return true;
    } catch (error) {
      ui.pushToast(errorMessage(error, tr('目录已授权，但刷新 MoDL 目录列表失败，请稍后点「刷新」重试。')), { tone: 'error', duration: 6000 });
      return false;
    } finally {
      picking.value = false;
    }
  }

  onMounted(() => { void detectHost(); });

  return { hostKind, hostChecking, picking, canPick, detectHost, pickDirectory };
}
