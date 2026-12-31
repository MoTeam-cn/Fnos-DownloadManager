import { t as tr } from '@/i18n';
import { computed, ref } from 'vue';
import { getFnosHostKind, type FnosHostKind } from '@/services/fnosHost';

// Shared across components: the host runtime is a singleton, so one detection is enough.
const hostKind = ref<FnosHostKind | null>(null);
let pending: Promise<FnosHostKind> | null = null;

async function detect(): Promise<FnosHostKind> {
  if (pending) return pending;
  pending = getFnosHostKind()
    .then((kind) => { hostKind.value = kind; return kind; })
    .catch(() => { hostKind.value = 'unavailable'; return 'unavailable' as FnosHostKind; });
  return pending;
}

/** fnOS 宿主能力：只有桌面 iframe（hosted）或手机 App（mobile）能调用打开文件等原生动作。 */
export function useFnosHost() {
  return {
    hostKind,
    hostSupported: computed(() => hostKind.value === 'hosted' || hostKind.value === 'mobile'),
    detect,
  };
}

export function fnosHostOnlyMessage(): string {
  return tr('打开文件需要在 fnOS 桌面端或手机 App 内使用；当前为独立浏览器页面。');
}
