// Customize → Usage (the quota forecaster's §2.3): how to turn exact limits on, and the user's own
// ceilings and warning thresholds. Exact limits are the user's own edit of their Claude settings:
// the sheet shows the exact `statusLine` entry to add, with Copy, and the user's current status
// line it keeps. **Kaava never writes Claude's settings** (it reads them only to show that line).
import type { JSX } from 'preact';
import type { Actions, Rect, Store } from '../state/store';
import type { UsageSettingKey, UsageSettings } from '../usage';
import { USAGE_SETTINGS, usageMsg } from '../usage-check';
import { Popover, type CloseReason } from './Popover';

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect | null;
  onClose: (reason: CloseReason) => void;
}

const FIELD: Record<UsageSettingKey, { label: string; hint: string }> = {
  ceiling_5h_usd: { label: 'Your 5-hour limit, in $ at API prices', hint: 'empty: none' },
  ceiling_5h_tokens: { label: 'Your 5-hour limit, in tokens', hint: 'empty: none' },
  warn_minutes_soon: { label: 'Attention colour when a hit is within (minutes)', hint: '60' },
  warn_minutes_imminent: { label: 'One toast when a hit is within (minutes)', hint: '20' },
  warn_pct: { label: 'One toast at this % used (from Claude Code)', hint: '90' },
};

const value = (s: UsageSettings | undefined, k: UsageSettingKey): string => {
  const v = s?.[k];
  return v === undefined ? '' : String(v);
};

export function StatuslineSheet({ store, actions, anchor, onClose }: Props): JSX.Element {
  const sn = store.usage.snippet.value;
  const settings = store.usage.state.value?.settings;
  return (
    <Popover anchor={anchor} up align="end" role="dialog" label="Usage" class="usage-pop usage-sheet" trigger="usage" onClose={onClose}>
      <div class="u-title">Usage · exact limits</div>
      <p class="u-note">
        Claude Code can tell Kaava its own 5-hour and weekly percentages through a small status-line command. You add one line to your Claude settings
        (<code>~/.claude/settings.json</code>) yourself: <b>Kaava never writes Claude’s settings.</b>
      </p>
      {!sn && <p class="u-note">Reading your status line…</p>}
      {sn?.already && <p class="u-note">Exact limits are on: your status line runs Kaava’s command already.</p>}
      {sn?.entry && !sn.already && (
        <div class="u-snip">
          <pre data-usage-entry>{sn.entry}</pre>
          <button type="button" class="btn" data-usage-copy onClick={() => actions.copyText?.(sn.entry!)}>
            Copy
          </button>
        </div>
      )}
      {sn?.existing_command !== undefined && (
        <p class="u-note">
          Your status line now: <code>{sn.existing_command}</code>. It keeps working exactly as before.
        </p>
      )}
      {sn?.note && <p class="u-note attention">{sn.note}</p>}
      <p class="u-note">
        What it costs: the command runs each time Claude Code updates its status line. Its time per run is not measured yet (gate U8). To turn it off, delete the line.
      </p>
      <div class="u-sec">Limits and warnings</div>
      <div class="u-fields">
        {USAGE_SETTINGS.map((k) => (
          <label key={k} class="u-field">
            <span>{FIELD[k].label}</span>
            <input
              type="text"
              inputMode="decimal"
              data-usage-setting={k}
              placeholder={FIELD[k].hint}
              value={value(settings, k)}
              onChange={(e) => actions.usageSend?.(usageMsg.set(k, (e.currentTarget as HTMLInputElement).value.trim()))}
            />
          </label>
        ))}
      </div>
    </Popover>
  );
}
