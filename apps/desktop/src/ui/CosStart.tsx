// The Chief of Staff sheet (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.1, §2.2, §2.9), the
// `Cos` chunk, opened from Start, Team Builder's and Studio's presets (and Mission Control's row).
//
// - **Start:** the goal, the folder (a Kaava setting, `set_cos_folder`: nothing is written to disk),
//   the lead (an idle Claude tab, or a new one in its own worktree: exactly
//   `claude --worktree kaava-cos-<slug>`, started on the click), and the project's skills (Use them
//   rewrites the prompts only). **Fill the composer** puts the interview prompt there, addressed to
//   the lead; nothing is sent until the user's Enter (R2).
// - **The interview:** the questions panel (ui/Questions.tsx), read after each of the lead's turns.
// - **Shape the team:** once the plan has the spec's tickets, Team Builder opens with the team
//   shaped from the graph (state/teamShape.ts), for the user to edit, preview and approve.
// - **The project's saved settings** (its `cos` message, watched while the sheet is open): the
//   folder, the heartbeat, and the leeway level, except that a project's first run (no goal in its
//   folder yet) starts at Ask (question 9). The lead's tab is told to the Build Map's views
//   (`cos.setLeads`), so their lead lines and composer fills reach that tab.
//
// No timer: a turn's end, a click or a message moves it on.
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { runsLink, type Leeway } from '../runs';
import { askQuestions, bind, tabWord } from '../state/runs';
import { confirmText, DEFAULT_ROOT, folderOk, interviewPrompt, LEAD_NAME, LEEWAY, rootOf, skillsFound, slugOf } from '../state/cosPrompts';
import { shapeFromGraph } from '../state/teamShape';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import { Questions } from './Questions';
import studioCss from './studio.css?inline';
import css from './team.css?inline';

bind(runsLink);

interface Props {
  store: Store;
  actions: Actions;
}

const NEW = 0;

/** What this PC runs comfortably: Team Builder's number (kept in this browser), else half its processors. */
function cap(): number {
  try {
    const n = Number(localStorage.getItem('kaava.team.cap'));
    if (Number.isInteger(n) && n >= 1) return n;
  } catch {
    /* no storage: the guess */
  }
  return Math.min(16, Math.max(2, Math.floor((navigator.hardwareConcurrency || 4) / 2)));
}

export function CosStart(props: Props): JSX.Element | null {
  adoptCss('studio', studioCss);
  adoptCss('team', css);
  const open = runsLink.cos.value;
  return open ? <Sheet {...props} key={open.project} /> : null;
}

function Sheet({ store, actions }: Props): JSX.Element {
  const open = runsLink.cos.value!;
  const link = runsLink;
  const c = store.composer;
  const tabs = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before && f.project === open.project).sort((a, b) => a.chip - b.chip);
  const idle = tabs.filter((t) => store.status.value.sessions.get(t.id)?.state !== 'working');
  // The project's saved settings, as its `cos` message says (watched while the sheet is open).
  useEffect(() => store.cos.view(open.project, open.folder), []);
  const saved = store.cos.byProject.value.get(open.project) as { folder?: string; settings?: { leeway?: Leeway; heartbeat_min?: number }; goals?: unknown[] } | undefined;
  const baseRoot = saved?.folder ?? DEFAULT_ROOT;
  const baseLeeway = saved?.settings?.leeway ?? 'ask';
  const [goal, setGoal] = useState('');
  const [typed, setRoot] = useState<string | null>(null);
  const root = typed ?? baseRoot;
  const [pick, setPick] = useState(idle[0]?.id ?? NEW);
  const [skills, setSkills] = useState(false);
  const [chosen, setLeeway] = useState<Leeway | null>(null);
  // A project's first run (no goal in its folder yet) starts at Ask; later ones at the saved level.
  const leeway = chosen ?? (saved?.goals?.length ? baseLeeway : 'ask');
  const [lead, setLead] = useState<number | null>(null);
  const [after, setAfter] = useState(0);
  const was = useRef<string | undefined>(undefined);
  const survey = store.plans.surveys.value.get(open.project) as { skills?: unknown } | undefined;
  const found = skillsFound(Array.isArray(survey?.skills) ? survey.skills.filter((s): s is string => typeof s === 'string') : []);
  const use = skills ? found : [];
  const slug = slugOf(goal);
  const r = rootOf(root);
  const folder = `${r}/${slug}`;
  const ok = slug.length > 0 && folderOk(r);
  useEffect(() => store.plans.askSurvey(open.project), []);
  // A new tab for the lead: it is the composer's recipient once it appears (MC7).
  const asked = lead === NEW && !c.awaitingTab.value ? c.to.value[0] : undefined;
  useEffect(() => void (asked && setLead(asked)), [asked]);
  const id = lead && lead !== NEW ? lead : 0;
  // The lead's tab, for the Build Map's lead lines and fills (since: its "no reports yet" grace).
  useEffect(() => {
    if (id) store.cos.setLeads(open.project, [{ lead: LEAD_NAME, session_id: id, since: Date.now() }, ...store.cos.leads(open.project).filter((l) => l.lead !== LEAD_NAME)]);
  }, [id]);
  const state = id ? store.status.value.sessions.get(id)?.state : undefined;
  // The lead's turn ended since the last fill: its newest block is read (an event, never a timer).
  useEffect(() => {
    if (id && was.current === 'working' && state !== 'working') askQuestions(id, after);
    was.current = state;
  }, [state, id]);
  const reply = link.questions.value?.session_id === id ? link.questions.value : null;
  const fill = (text: string, to: number): void => {
    c.play({ mode: 'ask', text, caret: [text.length, text.length], to: to ? [to] : [] });
    c.summon();
    setAfter(Date.now());
  };
  const start = (): void => {
    // Kaava's settings (state.db): the folder, and the level once the user raised it past Ask.
    if (r !== baseRoot || leeway !== baseLeeway) link.send?.({ type: 'set_cos_folder', project: open.folder, folder: r, leeway });
    setLead(pick);
    fill(interviewPrompt(goal, use, r), pick);
    // Exactly `claude --worktree kaava-cos-<slug>` (the supervisor builds it), on this click.
    if (pick === NEW) c.newTab(() => link.send?.({ type: 'spawn_isolated', cwd: open.folder, name: `kaava-cos-${slug}`.slice(0, 48), cols: 120, rows: 32 }));
  };
  const close = (): void => {
    link.cos.value = null;
    actions.focusTerminal();
  };
  const plan = store.plans.byProject.value.get(open.project)?.plan;
  const leadTab = store.sessions.value.find((f) => f.id === id);
  const live = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before).length;
  const shape = id ? shapeFromGraph({ plan, slug, root: r, integration: leadTab?.worktree, live, cap: cap(), leeway, ...(saved?.settings?.heartbeat_min ? { heartbeat: saved.settings.heartbeat_min } : {}) }) : null;
  const who = id ? tabWord(store, id) : 'the new tab';
  return (
    <section class="studio team" role="dialog" aria-label={`Chief of Staff · ${store.projects.value.find((p) => p.key === open.project)?.name ?? open.folder}`} tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), close())}>
      <header class="st-head">
        <h2>Chief of Staff</h2>
        <button type="button" class="icon-btn" aria-label="Close Chief of Staff" onClick={close}>
          <Icon name="x" />
        </button>
      </header>
      {lead === null ? (
        <>
          <p class="st-row">
            <input class="grow" aria-label="Goal" maxLength={600} placeholder="The goal, e.g. add offline reading with resume" value={goal} onInput={(e) => setGoal(e.currentTarget.value)} />
          </p>
          <p class="st-row">
            <label>
              {'Folder '}
              <input aria-label="Folder" value={root} onInput={(e) => setRoot(e.currentTarget.value)} />
            </label>
            <span class="st-note">{ok ? `${folder}/ (spec, tickets, reports, reviews; the log and the pack beside it). Written by the agents; Kaava only reads it.` : 'A folder in the project, and a goal.'}</span>
          </p>
          <p class="st-row">
            <span class="st-note">Lead</span>
            <select aria-label="Lead" value={pick} onChange={(e) => setPick(Number(e.currentTarget.value))}>
              {idle.map((t) => (
                <option value={t.id} key={t.id}>{`${tabWord(store, t.id)} (idle)`}</option>
              ))}
              <option value={NEW}>New Claude tab in its own worktree</option>
            </select>
            <select aria-label="Leeway" title="How much the architect and leads may decide alone: a project's first run starts at Ask" value={leeway} onChange={(e) => setLeeway(e.currentTarget.value as Leeway)}>
              {(Object.keys(LEEWAY) as Leeway[]).map((l) => (
                <option value={l} key={l}>{`Leeway: ${LEEWAY[l].words}`}</option>
              ))}
            </select>
          </p>
          {found.length > 0 && (
            <p class="st-row">
              <span class="st-note">{`Found in this project: ${found.join(', ')} skills`}</span>
              <label>
                <input type="checkbox" checked={skills} onChange={(e) => setSkills(e.currentTarget.checked)} /> Use them
              </label>
            </p>
          )}
          <footer class="st-foot">
            <span class="st-note">{pick === NEW ? `Starts claude --worktree kaava-cos-${slug || '…'} on this click` : 'Nothing is sent until your Enter'}</span>
            <button type="button" class="btn" onClick={close}>
              Cancel
            </button>
            <button type="button" class="btn btn-quiet" disabled={!ok} onClick={start}>
              Fill the composer
            </button>
          </footer>
        </>
      ) : (
        <>
          <Questions who={who} reply={reply} fill={(t) => fill(t, id)} confirm={confirmText(folder, use)} read={() => id && askQuestions(id, after)} />
          <footer class="st-foot">
            <span class="st-note">{shape ? `Graph: ${shape.tickets} tickets, widest ready frontier ${shape.widest}${shape.cycles.length ? `; a cycle: ${shape.cycles.join(', ')}` : ''}${shape.large.length ? `; split first: ${shape.large.join(', ')}` : ''}` : 'Shape the team once the tickets are in docs/BUILD-PLAN.md'}</span>
            <button type="button" class="btn btn-quiet" disabled={!shape} onClick={() => shape && ((link.cos.value = null), (link.team.value = { project: open.project, folder: open.folder, shaped: shape.spec, lead: id }))}>
              Shape the team
            </button>
          </footer>
        </>
      )}
    </section>
  );
}
