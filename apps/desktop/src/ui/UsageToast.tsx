// The quota forecaster's toast (QF6: once per window, at imminent; state/usage.ts `toastFor`),
// in the `usage` chunk that raised it. The toast region's own rule (ui/Alerts.tsx): one at a time,
// never takes focus, folded away after motion.delay.toastCollapse by this component's one timer,
// armed only while it is up. The meter keeps the warning; Show agents opens the popover.
import type { JSX } from 'preact';
import { useLayoutEffect } from 'preact/hooks';
import { DELAY_TOAST_COLLAPSE } from '../design/tokens';
import type { Actions, Store } from '../state/store';
import { Icon } from './icons';
// The toast's look (toast.css) is the alerts' CSS chunk's: added with this one too.
import './alerts-css';

export function UsageToast({ store, actions }: { store: Store; actions: Actions }): JSX.Element | null {
  const u = store.usage.toast.value;
  useLayoutEffect(() => {
    if (!u) return;
    const timer = setTimeout(() => {
      if (store.usage.toast.peek() === u) store.usage.toast.value = null;
    }, DELAY_TOAST_COLLAPSE);
    return () => clearTimeout(timer);
  }, [u]);
  if (!u) return null;
  return (
    <div class="toast-region" role="status" aria-live="polite">
      <div class="toast usage" data-usage-toast>
        <span class="toast-ico needsYou" aria-hidden="true">
          <Icon name="bell" />
        </span>
        <span class="tx">
          <b>{u.text}</b>
        </span>
        <span class="acts">
          <button
            type="button"
            class="btn btn-quiet"
            data-opens="usage"
            onClick={() => {
              store.usage.toast.value = null;
              store.overlay.value = { kind: 'usage', anchor: null };
              actions.usageSend?.({ type: 'watch_usage' });
            }}
          >
            Show agents
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => (store.usage.toast.value = null)}>
            Later
          </button>
        </span>
      </div>
    </div>
  );
}
