// This window, as main.ts uses it: the six calls it makes, on the commands Tauri's own `Window`
// class sends (@tauri-apps/api/window: `plugin:window|…` with the window's label, and the event
// plugin's `listen` aimed at this window). That class brings every window method there is, and
// `dpi` and `image` with it, into the main bundle at about 3 KB gzip, for these six (K7;
// scripts/k7.mjs). The same permissions cover them (capabilities/default.json).
import { invoke } from '@tauri-apps/api/core';
import { listen, type EventCallback, type UnlistenFn } from '@tauri-apps/api/event';

export interface AppWindow {
  listen<T>(event: string, handler: EventCallback<T>): Promise<UnlistenFn>;
  minimize(): Promise<void>;
  toggleMaximize(): Promise<void>;
  close(): Promise<void>;
  isMaximized(): Promise<boolean>;
  /** Tauri's `tauri://resize`, for this window. */
  onResized(handler: () => void): Promise<UnlistenFn>;
}

interface TauriInternals {
  __TAURI_INTERNALS__: { metadata: { currentWindow: { label: string } } };
}

/** This window; throws where there is no Tauri (jsdom, the comparison page), as Tauri's own does. */
export function getCurrentWindow(): AppWindow {
  const label = (window as unknown as TauriInternals).__TAURI_INTERNALS__.metadata.currentWindow.label;
  const target = { kind: 'Window', label } as const;
  const call = <T = void>(cmd: string): Promise<T> => invoke<T>(`plugin:window|${cmd}`, { label });
  return {
    listen: (event, handler) => listen(event, handler, { target }),
    minimize: () => call('minimize'),
    toggleMaximize: () => call('toggle_maximize'),
    close: () => call('close'),
    isMaximized: () => call<boolean>('is_maximized'),
    onResized: (handler) => listen('tauri://resize', handler, { target }),
  };
}
