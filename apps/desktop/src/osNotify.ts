// The Windows notification (the review cards plan, Task 9; Part B §B3): a tab turns Done or Needs
// you while Kaava's window isn't focused, and Windows shows one notification. Its content is
// Minimal (B2.3): "Kaava" and "App · S02 Done" or "App · S03 needs you", the project's name, the
// tab's chip and its state only; never a prompt, a reply, a title, a path or screen text. At most
// one per project per 2 minutes and 30 an hour (B2.5): a repeat inside them is dropped (the bell
// and the attention queue keep it). A click on it brings the window up at that tab (lib.rs
// `os_notify`; main.ts takes `kaava://notify-open`).
//
// One lazy chunk, loaded and started only while Customize's switch is on (off by default, DESIGN
// §7): no timer and no thread of its own. It runs on the status model's publishes (main.ts's
// `effect`, handed in: the chunk imports no library, so it shares no chunk with the main bundle),
// and stops when the switch goes off.
import type { ReadonlySignal } from '@preact/signals';
import type { ProjectInfo } from './state/projects';
import type { SessionId, SessionState, StatusView } from './state/status';
import type { SessionFacts } from './state/store';

/** B2.5: one notification per project per this long at most. */
export const PROJECT_GAP_MS = 2 * 60_000;
/** B2.5: at most this many in any hour. */
export const PER_HOUR = 30;
const HOUR = 60 * 60_000;

/** What `os_notify` is given (lib.rs): the words and the tab a click opens. */
export interface OsNote {
  title: string;
  body: string;
  session_id: SessionId;
}

export interface NotifyDeps {
  status: ReadonlySignal<StatusView>;
  sessions: ReadonlySignal<readonly SessionFacts[]>;
  projects: ReadonlySignal<readonly ProjectInfo[]>;
  /** Kaava's window has the focus (then nothing is shown). */
  focused(): boolean;
  now(): number;
  show(n: OsNote): void;
  /** @preact/signals' `effect` (the main bundle's). */
  effect(fn: () => void): () => void;
}

type Kind = 'done' | 'needsYou';

/** Minimal content (B2.3): the project, the chip and the state. */
export function minimal(project: string, chip: number, kind: Kind): Omit<OsNote, 'session_id'> {
  const tab = `S${String(chip).padStart(2, '0')}`;
  return { title: 'Kaava', body: `${project} · ${tab} ${kind === 'done' ? 'Done' : 'needs you'}` };
}

/** Starts watching (the switch on); returns the stop. States already shown when it starts raise nothing. */
export function startNotify(d: NotifyDeps): () => void {
  const last = new Map<SessionId, SessionState>();
  const lastByProject = new Map<string, number>();
  const shown: number[] = [];
  let first = true;
  return d.effect(() => {
    const view = d.status.value;
    const raised: Array<{ session: SessionId; project: string; kind: Kind }> = [];
    for (const [id, s] of view.sessions) {
      const was = last.get(id);
      last.set(id, s.state);
      if (first || was === s.state) continue;
      if (s.state === 'done' || s.state === 'needsYou') raised.push({ session: id, project: s.project, kind: s.state });
    }
    for (const id of [...last.keys()]) if (!view.sessions.has(id)) last.delete(id);
    first = false;
    if (raised.length === 0 || d.focused()) return;
    const now = d.now();
    while (shown.length > 0 && shown[0] <= now - HOUR) shown.shift();
    for (const r of raised) {
      if (shown.length >= PER_HOUR) return;
      const prev = lastByProject.get(r.project);
      if (prev !== undefined && now - prev < PROJECT_GAP_MS) continue;
      const facts = d.sessions.peek().find((f) => f.id === r.session);
      if (!facts) continue;
      const name = d.projects.peek().find((p) => p.key === r.project)?.name ?? 'A project';
      lastByProject.set(r.project, now);
      shown.push(now);
      d.show({ ...minimal(name, facts.chip, r.kind), session_id: r.session });
    }
  });
}
