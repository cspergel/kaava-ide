// The status bar (DESIGN §3, §4): the session counts, and at the right the layout switcher, the
// only always-visible preset control: Focus · Agents, 24 px buttons, pressed = gold text and
// outline. Switching is instant (no transition) and refits the shown terminal once (main.ts).
import type { JSX } from 'preact';
import type { Actions, Layout, Store } from '../state/store';
import { Icon } from './icons';

interface Props {
  store: Store;
  actions: Actions;
}

const PRESETS: Array<{ layout: Layout; label: string; icon: 'layoutFocus' | 'layoutAgents' }> = [
  { layout: 'focus', label: 'Focus', icon: 'layoutFocus' },
  { layout: 'agents', label: 'Agents', icon: 'layoutAgents' },
];

export function LayoutSwitcher({ store, actions }: Props): JSX.Element {
  const layout = store.layout.value;
  return (
    <span class="sb-layout" role="group" aria-label="Layout">
      <span class="lbl" aria-hidden="true">
        Layout
      </span>
      <span class="sb-seg">
        {PRESETS.map((p) => (
          <button type="button" key={p.layout} data-layout-option={p.layout} aria-pressed={layout === p.layout} onClick={() => actions.setLayout(p.layout)}>
            <Icon name={p.icon} />
            {p.label}
          </button>
        ))}
      </span>
    </span>
  );
}

/** The connection in a word, for the status bar's dot: the supervisor's full words are its title. */
export function connectionWord(text: string): { kind: 'ok' | 'busy' | 'down'; word: string } {
  if (/^(Re)?connected\b/i.test(text)) return { kind: 'ok', word: 'Connected' };
  if (/^Starting|connecting…|reconnecting…/i.test(text)) return { kind: 'busy', word: /reconnecting/i.test(text) ? 'Reconnecting…' : 'Connecting…' };
  return { kind: 'down', word: /^Error/.test(text) ? 'Error' : 'Disconnected' };
}

/** A dot and a word ("Connected"); the full words (main.ts's #status, read by screen readers) on hover. */
export function ConnectionStatus({ store }: Props): JSX.Element {
  const text = store.connection.value;
  const c = connectionWord(text);
  return (
    <span class={`sb conn conn-${c.kind}`} title={text} aria-hidden="true">
      <span class="dot" />
      {c.word}
    </span>
  );
}

/** "9 sessions · 2 working": the current supervisor's live sessions, and how many are at work. */
export function StatusBar(props: Props): JSX.Element {
  const live = props.store.sessions.value.filter((s) => s.alive).length;
  const working = props.store.status.value.queue.working.length;
  return (
    <>
      <ConnectionStatus {...props} />
      <span class="sb counts">
        {live === 1 ? '1 session' : `${live} sessions`}
        {working > 0 && ` · ${working} working`}
      </span>
      <span class="sb-right">
        <LayoutSwitcher {...props} />
      </span>
    </>
  );
}
