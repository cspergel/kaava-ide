// Team controls (the controller plan, M3.2), pure: who a running team is, and whom Interrupt and
// Stop reach. A team is a project's active run: the live Claude tabs its steps went to.
//
// - **Interrupt:** Esc to each one chosen, through the radar's Interrupt (`interrupt`, the send
//   primitive's own rule): only a Working tab is offered, as the supervisor types into no other
//   (Esc at an idle prompt would clear the user's draft). One key, nothing else typed.
// - **Stop:** closes each tab chosen, the user's own close (its session ends).
// - No Pause: Claude has none, and Esc is an interrupt, not a pause.
import type { RunView } from '../runs';
import type { SessionView } from './status';
import type { SessionFacts } from './store';

export type Control = 'interrupt' | 'stop';

export interface Member {
  id: number;
  /** "S01", as its title starts. */
  name: string;
  working: boolean;
}

/** A run's team: every live Claude tab one of its steps went to, once each, in chip order. */
export function members(run: RunView, sessions: readonly SessionFacts[], states: ReadonlyMap<number, SessionView>): Member[] {
  const ids = new Set(run.steps.flatMap((s) => s.sessions));
  return sessions
    .filter((f) => ids.has(f.id) && f.alive && f.program === 'claude')
    .sort((a, b) => a.chip - b.chip)
    .map((f) => ({ id: f.id, name: f.title.split(' · ')[0], working: states.get(f.id)?.state === 'working' }));
}

/** Whether `kind` may reach `m`: Interrupt only a Working tab, Stop any. */
export const offered = (kind: Control, m: Member): boolean => kind === 'stop' || m.working;

/** Whom `kind` reaches among the members `chosen`. */
export const reach = (kind: Control, team: readonly Member[], chosen: ReadonlySet<number>): Member[] => team.filter((m) => chosen.has(m.id) && offered(kind, m));

/** "S01", "S01 and S03", "S01, S02 and S03". */
export function whoWords(ms: readonly Member[]): string {
  const n = ms.map((m) => m.name);
  return n.length < 2 ? (n[0] ?? '') : `${n.slice(0, -1).join(', ')} and ${n[n.length - 1]}`;
}
