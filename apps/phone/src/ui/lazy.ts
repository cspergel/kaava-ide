// A lazy chunk as a hook: the module once `want` is true (loaded once, then kept). The review and
// Peek views are chunks of their own (PH11: the first screen stays light).
import { useEffect, useState } from 'preact/hooks';

export type Chunk<T> = { mod: T } | { mod: null; failed: boolean };

export function useChunk<T>(load: () => Promise<T>, want: boolean, cache: { mod: T | null }): Chunk<T> {
  const [state, setState] = useState<Chunk<T>>(cache.mod ? { mod: cache.mod } : { mod: null, failed: false });
  useEffect(() => {
    if (!want || state.mod) return;
    let live = true;
    load().then(
      (m) => {
        cache.mod = m;
        if (live) setState({ mod: m });
      },
      () => {
        if (live) setState({ mod: null, failed: true });
      },
    );
    return () => {
      live = false;
    };
  }, [want]);
  return state;
}
