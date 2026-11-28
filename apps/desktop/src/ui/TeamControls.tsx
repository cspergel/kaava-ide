// Team controls (the controller plan, M3.2; state/teamControls.ts): a running team's Interrupt… and
// Stop…, on its row in Mission Control and in Team Builder's running view. Each takes two taps: the
// first names who is affected (each a checkbox: one agent, or a chosen set), the second does it.
// Nothing is sent before that second tap.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { RunView } from '../runs';
import { members, offered, reach, whoWords, type Control } from '../state/teamControls';
import type { Actions, Store } from '../state/store';
import { FEATURE_INTERRUPT } from '../usage';

const WHAT: Record<Control, string> = {
  interrupt: 'Esc to each, as if you pressed it: its turn stops; nothing else is typed.',
  stop: 'Closes each tab, as your own close does: its session ends.',
};

export function TeamControls({ store, actions, run }: { store: Store; actions: Actions; run: RunView }): JSX.Element | null {
  const [ask, setAsk] = useState<Control | null>(null);
  const [off, setOff] = useState<ReadonlySet<number>>(new Set());
  const team = members(run, store.sessions.value, store.status.value.sessions);
  if (team.length === 0) return null;
  // Interrupt goes the radar's way, so only to a supervisor that types it (FEATURE_INTERRUPT).
  const canInterrupt = !!actions.interruptMany && store.plans.features.value.includes(FEATURE_INTERRUPT);
  const open = (kind: Control): void => {
    setOff(new Set());
    setAsk(kind);
  };
  if (!ask)
    return (
      <span class="tc">
        <button type="button" class="btn" disabled={!canInterrupt || !team.some((m) => m.working)} title="Esc to its working tabs, after you confirm" onClick={() => open('interrupt')}>
          Interrupt…
        </button>
        <button type="button" class="btn" title="Close its tabs, after you confirm" onClick={() => open('stop')}>
          Stop…
        </button>
      </span>
    );
  const chosen = new Set(team.filter((m) => !off.has(m.id)).map((m) => m.id));
  const who = reach(ask, team, chosen);
  const verb = ask === 'interrupt' ? 'Interrupt' : 'Stop';
  const go = (): void => {
    if (ask === 'stop') for (const m of who) actions.close(m.id);
    else if (canInterrupt) actions.interruptMany?.(who.map((m) => m.id));
    setAsk(null);
  };
  return (
    <span class="tc" role="group" aria-label={`${verb} ${run.name}`}>
      <span class="note">{WHAT[ask]}</span>
      {team.map((m) => (
        <label key={m.id}>
          <input
            type="checkbox"
            disabled={!offered(ask, m)}
            checked={offered(ask, m) && chosen.has(m.id)}
            onChange={(e) => {
              const next = new Set(off);
              if (e.currentTarget.checked) next.delete(m.id);
              else next.add(m.id);
              setOff(next);
            }}
          />
          {offered(ask, m) ? ` ${m.name}` : ` ${m.name} (not working)`}
        </label>
      ))}
      <button type="button" class="btn btn-quiet" disabled={who.length === 0} onClick={go}>
        {who.length === 0 ? verb : `${verb} ${whoWords(who)}`}
      </button>
      <button type="button" class="btn" onClick={() => setAsk(null)}>
        Cancel
      </button>
    </span>
  );
}
