// Customize → Saved screens' timelines line (the review cards plan, §2.5 and RV10), one lazy chunk
// loaded the first time Customize opens with a supervisor that keeps timelines: what every timeline
// takes and how long each is kept ("Timelines: kept 7 days, 3.1 MB"), and the shown project's
// switches, agent tabs on and shell tabs off by default (shell screens more often show secrets). It
// asks when shown (`timeline_keeps`) and at each switch (`set_timeline_keeps`, answered the same
// way): nothing of it runs while Customize is closed. Existing menu classes only (no CSS of its own).
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { Store } from '../state/store';
import { keepsLink, timelineLink, type TimelineKeepsMsg } from '../timeline';
import { Icon } from './icons';

/** A `timeline_keeps`, checked whole. */
export interface Keeps {
  path: string;
  agents: boolean;
  shells: boolean;
  bytes: number;
  days: number;
}

const count = (v: unknown, max: number): v is number => Number.isInteger(v) && (v as number) >= 0 && (v as number) <= max;

/** The message checked whole (null: not one: nothing is guessed). */
export function checkKeeps(m: TimelineKeepsMsg): Keeps | null {
  return typeof m.agents === 'boolean' && typeof m.shells === 'boolean' && count(m.bytes, Number.MAX_SAFE_INTEGER) && count(m.days, 365)
    ? { path: m.path, agents: m.agents, shells: m.shells, bytes: m.bytes, days: m.days }
    : null;
}

const MB = 1024 * 1024;

/** A size as Windows says one (1 KB = 1 024 bytes): "none yet", "1 KB", "512 KB", "3.1 MB", "1.2 GB". */
export function sizeWords(bytes: number): string {
  if (bytes === 0) return 'none yet';
  if (bytes < MB) return `${Math.max(1, Math.round(bytes / 1024))} KB`;
  return bytes < 1024 * MB ? `${(bytes / MB).toFixed(1)} MB` : `${(bytes / (1024 * MB)).toFixed(1)} GB`;
}

/** "Timelines: kept 7 days, 3.1 MB". */
export const keepsWords = (k: Keeps): string => `Timelines: kept ${k.days} day${k.days === 1 ? '' : 's'}, ${sizeWords(k.bytes)}`;

const Check = ({ on }: { on: boolean }): JSX.Element => <span class="mark">{on && <Icon name="check" />}</span>;

/** The line and the shown project's two switches (none without a project folder to ask about). */
export function TimelineKeeps({ store }: { store: Store }): JSX.Element | null {
  const project = store.projects.value.find((p) => p.key === store.current.value);
  const path = project?.folder ?? null;
  const [k, setK] = useState<Keeps | null>(null);
  useEffect(() => {
    setK(null);
    if (path === null) return;
    const sink = (m: TimelineKeepsMsg): void => {
      const c = checkKeeps(m);
      if (c && c.path === path) setK(c);
    };
    keepsLink.sink = sink;
    timelineLink.send({ type: 'timeline_keeps', path });
    return () => {
      if (keepsLink.sink === sink) keepsLink.sink = null;
    };
  }, [path]);
  if (path === null || !project) return null;
  const set = (agents: boolean, shells: boolean): void => timelineLink.send({ type: 'set_timeline_keeps', path, agents, shells });
  return (
    <>
      <div class="menu-note" data-timelines="">
        {k ? keepsWords(k) : 'Timelines: …'}
      </div>
      {k && (
        <div role="group" aria-label={`Keep timelines in ${project.name}`}>
          <div class="menu-note">Keep timelines in {project.name}</div>
          <button type="button" role="menuitemcheckbox" class="menu-row" data-keeps="agents" aria-checked={k.agents} title="Off: no more frames are saved for its agent tabs, at once. On: for the agent tabs started from now on." onClick={() => set(!k.agents, k.shells)}>
            <span class="lbl">Agent tabs</span>
            <span class="hint">{k.agents ? 'On' : 'Off'}</span>
            <Check on={k.agents} />
          </button>
          <button type="button" role="menuitemcheckbox" class="menu-row" data-keeps="shells" aria-checked={k.shells} title="Shell screens more often show secrets. On: for the shell tabs started from now on." onClick={() => set(k.agents, !k.shells)}>
            <span class="lbl">Shell tabs</span>
            <span class="hint">{k.shells ? 'On' : 'Off · may show secrets'}</span>
            <Check on={k.shells} />
          </button>
        </div>
      )}
    </>
  );
}
