import { onBeforeUnmount, onMounted, ref } from 'vue';

/** Reactive media-query flag for the dedicated phone layout. */
export function useMobileLayout(query = '(max-width: 767px)') {
  const matches = ref(typeof window !== 'undefined' ? window.matchMedia(query).matches : false);
  let media: MediaQueryList | null = null;
  const onChange = (event: MediaQueryListEvent): void => { matches.value = event.matches; };
  onMounted(() => {
    media = window.matchMedia(query);
    matches.value = media.matches;
    media.addEventListener('change', onChange);
  });
  onBeforeUnmount(() => { media?.removeEventListener('change', onChange); });
  return matches;
}
