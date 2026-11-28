// Team Builder ("Decided 2026-11-27 (the user): Team Builder and the Opus team preset"), its own lazy
// chunk, its CSS through adopt-css (Studio's sheet styles, shared, and team.css). A compact sheet for
// one project, opened from Mission Control's row (Team…), Start, or Studio. The user's words: "a small
// little dashboard where I can basically get a lead agent to start and add subagents, label them
// myself under the lead … give them a team lead (planning lead, backend lead etc.), all with their
// own subagents".
//
// - **The tree:** the lead at the root, team leads under it, each one's subagents under that, every
//   label the user's. Add, rename (type), remove; drag a team lead onto another to reorder, a
//   subagent onto any node to move it there; from the keyboard, Alt+↑/↓ does the same (a subagent
//   past its first or last goes to the node above or below).
// - **Per node:** its model and effort, and its subagents' (one model and effort per team for now).
//   A team lead may have a Claude tab of its own (and a worktree of its own); without one, the lead
//   starts it as a subagent, as its instructions ask.
// - **Limits** (most agents in all, most at once) on the sheet and in the lead's instructions.
// - **The protection check**, read-only: tabs that would share one working tree (Own worktree fixes
//   it), and the load against what this PC runs comfortably, with the sum shown.
// - **Check** asks the supervisor for the run's dry run (exactly what each new tab starts with, its
//   environment, every refusal, the shared-copy warning; nothing starts). **Launch** starts the run
//   (typing nothing): the lead's tab starts and its interview prompt fills the composer, and **the
//   user's Enter sends it**. Each team lead's tab is the run strip's Send ▸, a click each.
// - **Describe:** the user's words go to a Claude tab as a request for a `kaava-team` block (their
//   Enter sends it); the reply is read read-only from the transcript and loaded into the tree.
// - **Save** keeps the team for this project as a preset (the playbook storage, the tree beside it).
// - **Per-agent models…** (optional, "Decided 2026-11-28"): a guided flow in a chunk of its own
//   (ui/AgentFiles.tsx) that explains, turns on a model and effort per subagent, previews the
//   subagent files Kaava would write, and writes them only on Approve.
import type { ComponentType, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { runsLink, type Effort, type TeamNode, type TeamOpen, type TeamSpec } from '../runs';
import { askTeamReply, bind, dryRun, openPreset, presetsFor, refusalWords, savePreset, startRun, tabWord } from '../state/runs';
import {
  addSub, addTeam, blocks, check, defaultCap, dropTeam, fromInfo, interview, MAX_TEAM_AGENTS, MAX_TEAM_LABEL, MAX_TEAM_LEADS, MAX_TEAM_SUBAGENTS, MAX_TEAM_TABS, modelWords, moveNode, opusPreset, pickOf, pinned,
  remove, rename, reparent, setLimits, setNode, setPick, stepOf, TEAM_EFFORTS, TEAM_MODELS, teamFixRequest, teamRequest, toPlaybook, warningWords, type Ref,
} from '../state/teams';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import { rectOf } from './Popover';
import type { Props as FilesProps } from './AgentFiles';
import { TeamControls } from './TeamControls';
import { folderKey } from '../state/projects';
import studioCss from './studio.css?inline';
import css from './team.css?inline';

bind(runsLink);

interface Props {
  store: Store;
  actions: Actions;
}

/** How often the sheet rendered (tests' counter). */
export const teamCounters = { sheet: 0 };

const CAP_KEY = 'kaava.team.cap';
const NEW_TAB = 0;
/** A subagent's own picker: empty is its node's subagent model or effort. */
const THEIRS: [string, string] = ['', "Its team's"];

/** What this PC runs comfortably: the user's number, kept in this browser only (a convenience), else a first guess. */
function storedCap(): number {
  try {
    const n = Number(localStorage.getItem(CAP_KEY));
    if (Number.isInteger(n) && n >= 1) return n;
  } catch {
    /* no storage: the guess */
  }
  return defaultCap(typeof navigator === 'undefined' ? undefined : navigator.hardwareConcurrency);
}

export function TeamBuilder(props: Props): JSX.Element | null {
  adoptCss('studio', studioCss);
  adoptCss('team', css);
  const open = runsLink.team.value;
  return open ? <Sheet {...props} open={open} key={`${open.project}#${open.id ?? ''}#${open.preset ?? ''}`} /> : null;
}

function close(p: Props): void {
  runsLink.team.value = null;
  if (!p.store.plans.open.peek()) p.actions.focusTerminal();
}

const opt = ([v, label]: [string, string]): JSX.Element => (
  <option value={v} key={v}>
    {label}
  </option>
);

function Sheet(props: Props & { open: TeamOpen }): JSX.Element {
  teamCounters.sheet++;
  const { store, actions, open } = props;
  const folder = open.folder;
  const saved = presetsFor(runsLink.playbooks.value, folder).filter((p) => !p.builtin && p.team);
  const chosen = saved.find((p) => p.id === open.id);
  const tabs = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before && f.project === open.project).sort((a, b) => a.chip - b.chip);
  const [spec, setSpec] = useState<TeamSpec>(() => fromInfo(chosen) ?? opusPreset());
  const [view, setView] = useState<'tree' | 'describe'>('tree');
  const [goal, setGoal] = useState('');
  const [cap, setCap] = useState(storedCap);
  const [asked, setAsked] = useState<string | null>(null);
  const [isolate, setIsolate] = useState(false);
  const [drag, setDrag] = useState<Ref | null>(null);
  const [words, setWords] = useState('');
  const [askTo, setAskTo] = useState(tabs[0]?.id ?? NEW_TAB);
  const [waiting, setWaiting] = useState<{ session: number; after: number } | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [Files, setFiles] = useState<ComponentType<FilesProps> | null>(null);
  const root = useRef<HTMLElement>(null);
  const was = useRef<string | undefined>(undefined);
  const reply = runsLink.reply.value;
  // The project's running team (its active run): Interrupt… and Stop… (M3.2).
  const running = runsLink.runs.value.get(folderKey(folder));
  // Every live Claude tab, any project's: they all share this PC.
  const live = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before).length;
  const warnings = check(spec, { live, cap }, goal);
  const text = JSON.stringify(toPlaybook(spec, folder, goal), null, 2);
  const key = text;
  const plan = reply?.type === 'run_plan' && asked === key ? reply : null;
  const target = waiting ? waiting.session || (store.composer.awaitingTab.value ? NEW_TAB : (store.composer.to.value[0] ?? NEW_TAB)) : NEW_TAB;
  const state = target ? store.status.value.sessions.get(target)?.state : undefined;
  useEffect(() => root.current?.focus(), []);
  // Describe's tab ended its turn after the request: its reply is read (an event, never a timer).
  useEffect(() => {
    if (waiting && target && was.current === 'working' && state !== 'working') askTeamReply(target, waiting.after);
    was.current = state;
  }, [state, target]);
  useEffect(() => {
    if (reply?.type !== 'team_reply' || !waiting || reply.session_id !== target) return;
    if (!reply.text) return setNote(`No kaava-team block in ${tabWord(store, target)}'s reply yet.`);
    if (!reply.team) return setNote(null);
    setSpec(reply.team);
    setView('tree');
    setWaiting(null);
    setNote(`${tabWord(store, target)}'s team is loaded: check it, then Save or Launch. Nothing starts until you do.`);
  }, [reply]);
  const ask = (w: string, to: number): void => {
    const c = store.composer;
    c.play({ mode: 'ask', text: w, caret: [0, 0], to: to ? [to] : [] });
    c.summon();
    if (!to) c.newTab(() => actions.spawn('claude'));
    setWaiting({ session: to, after: Date.now() });
    setNote('Press Enter in the composer to send it; the team loads here when Claude has answered.');
  };
  const doCheck = (): void => {
    setAsked(key);
    dryRun(folder, { text }, goal, []);
  };
  const setCapTo = (n: number): void => {
    const v = Math.max(1, Math.min(64, Math.floor(n) || 1));
    setCap(v);
    try {
      localStorage.setItem(CAP_KEY, String(v));
    } catch {
      /* kept for this sheet only */
    }
  };
  const blocked = blocks(warnings);
  const sel = (label: string, value: string, choices: ReadonlyArray<[string, string]>, on: (v: string) => void, title?: string): JSX.Element => (
    <select aria-label={label} title={title} value={value} onChange={(e) => on(e.currentTarget.value)}>
      {choices.map(opt)}
    </select>
  );
  const models = (m?: string): ReadonlyArray<[string, string]> => (TEAM_MODELS.some(([v]) => v === (m ?? '')) ? TEAM_MODELS : [...TEAM_MODELS, [m!, m!]]);
  const efforts = TEAM_EFFORTS.map((e): [string, string] => [e, e]);
  const keyMove = (e: KeyboardEvent, r: Ref): void => {
    if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown')) return;
    e.preventDefault();
    e.stopPropagation();
    const next = moveNode(spec, r, e.key === 'ArrowUp' ? -1 : 1);
    if (next) setSpec(next);
  };
  const dropOnNode = (t: number): void => {
    if (drag?.s !== undefined) {
      const next = reparent(spec, drag, t);
      if (next) setSpec(next);
    } else if (drag && t >= 0 && drag.t >= 0) setSpec(dropTeam(spec, drag.t, t));
    setDrag(null);
  };
  const node = (n: TeamNode, t: number): JSX.Element => {
    const who = t < 0 ? 'The lead' : n.label || `Team lead ${t + 1}`;
    const set = (patch: Partial<TeamNode>): void => setSpec(setNode(spec, t, patch));
    const tabbed = t < 0 || n.tab === true;
    // With agent files the lead's effort is the project's effortLevel (the flow's Approve), never a hint.
    const viaFiles = t < 0 && spec.agent_files === true;
    const hint = tabbed && !viaFiles && (!pinned(n) || spec.agent_files) && n.effort;
    const roomForTab = n.tab || spec.teams.filter((x) => x.tab).length < MAX_TEAM_TABS;
    return (
      <li
        class={`st-step tb-node${t >= 0 ? ' tb-team' : ''}`}
        key={`n${t}`}
        draggable={t >= 0}
        onDragStart={(e) => (e.stopPropagation(), setDrag({ t }))}
        onDragEnd={() => setDrag(null)}
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => (e.preventDefault(), e.stopPropagation(), dropOnNode(t))}
        onKeyDown={(e) => t >= 0 && (e.target as HTMLElement).closest('.tb-sub') === null && keyMove(e, { t })}
      >
        <div class="st-row">
          <input class="grow" aria-label={`${who}: label`} maxLength={MAX_TEAM_LABEL} value={n.label} onInput={(e) => setSpec(rename(spec, { t }, e.currentTarget.value))} />
          {sel(`${who}: model`, n.model ?? '', models(n.model), (m) => set({ model: m || undefined }), tabbed ? 'Its tab starts with it (ANTHROPIC_MODEL)' : 'The lead is asked to start it with it')}
          {sel(`${who}: effort`, n.effort ?? 'medium', efforts, (v) => set({ effort: v as Effort }))}
          {t >= 0 && (
            <button type="button" class="icon-btn" aria-label={`Remove ${who}`} onClick={() => setSpec(remove(spec, { t }))}>
              <Icon name="x" />
            </button>
          )}
        </div>
        <div class="st-row">
          <span class="st-note">Its subagents</span>
          {sel(`${who}: subagents' model`, n.subagent_model ?? '', models(n.subagent_model), (m) => set({ subagent_model: m || undefined }), 'CLAUDE_CODE_SUBAGENT_MODEL in its tab')}
          {sel(`${who}: subagents' effort`, n.subagent_effort ?? 'medium', efforts, (v) => set({ subagent_effort: v as Effort }), 'CLAUDE_CODE_SUBAGENT_EFFORT in its tab')}
          {t >= 0 && (
            <label title={roomForTab ? 'A Claude tab of its own, started on your click' : `${MAX_TEAM_TABS} team leads at most in tabs of their own`}>
              <input type="checkbox" checked={n.tab === true} disabled={!roomForTab} onChange={(e) => set({ tab: e.currentTarget.checked })} /> Own tab
            </label>
          )}
          {t >= 0 && (
            <label title="claude --worktree: its own copy of the repository">
              <input type="checkbox" checked={n.worktree === true} disabled={!n.tab} onChange={(e) => set({ worktree: e.currentTarget.checked })} /> Own worktree
            </label>
          )}
        </div>
        {hint && (
          <p class="st-note">
            {`${cap1(n.effort!)} is a hint: Claude Code puts a subagent at CLAUDE_CODE_EFFORT_LEVEL when it is set, so Kaava leaves it out here. Type /effort ${n.effort} in its tab (Kaava never types it)`}
            {t < 0 && n.effort !== 'max' && (
              <>
                {', or make it '}
                <button type="button" class="btn" onClick={(e) => (store.overlay.value = { kind: 'projectModel', anchor: rectOf(e.currentTarget), folder })}>
                  this project's default…
                </button>
              </>
            )}
            {t < 0 ? '' : '.'}
          </p>
        )}
        {viaFiles && n.effort && <p class="st-note">{n.effort === 'max' ? 'Max is no settings level: type /effort max in its tab (Kaava never types it).' : `${cap1(n.effort)} goes into the project's effortLevel when you approve the agent files.`}</p>}
        {!tabbed && <p class="st-note">{spec.agent_files ? 'A subagent of the lead: its model and effort are in its approved agent file.' : "A subagent of the lead: its model and effort are asked in the lead's instructions, not set."}</p>}
        <ol class="tb-subs" aria-label={`${who}: subagents`}>
          {n.subagents.map((s, i) => (
            <li class="tb-sub" key={`s${t}.${i}`} draggable onDragStart={(e) => (e.stopPropagation(), setDrag({ t, s: i }))} onDragEnd={() => setDrag(null)} onKeyDown={(e) => keyMove(e, { t, s: i })}>
              <input class="grow" aria-label={`${who}: subagent ${i + 1}`} maxLength={MAX_TEAM_LABEL} value={s} onInput={(e) => setSpec(rename(spec, { t, s: i }, e.currentTarget.value))} />
              {spec.agent_files && sel(`${who}: subagent ${i + 1} model`, pickOf(n, i).model ?? '', [THEIRS, ...models(pickOf(n, i).model).filter(([v]) => v)], (m) => setSpec(setPick(spec, { t, s: i }, { model: m || undefined })))}
              {spec.agent_files && sel(`${who}: subagent ${i + 1} effort`, pickOf(n, i).effort ?? '', [THEIRS, ...efforts], (v) => setSpec(setPick(spec, { t, s: i }, { effort: (v || undefined) as Effort | undefined })))}
              <button type="button" class="icon-btn" aria-label={`Remove ${s || `subagent ${i + 1}`}`} onClick={() => setSpec(remove(spec, { t, s: i }))}>
                <Icon name="x" />
              </button>
            </li>
          ))}
        </ol>
        {n.subagents.length < MAX_TEAM_SUBAGENTS && (
          <p class="st-row">
            <button type="button" class="btn" onClick={() => setSpec(addSub(spec, t))}>
              + subagent
            </button>
          </p>
        )}
      </li>
    );
  };
  const envWords = (env: ReadonlyArray<{ name: string; value?: string }> | undefined): string => (env ?? []).map((l) => (l.value === undefined ? `${l.name} taken out` : `${l.name}=${l.value}`)).join(' · ');
  const stepLabel = (id: string): string => (id === 'lead' ? spec.lead.label : (spec.teams.find((_, i) => stepOf(spec, i) === id)?.label ?? id));
  return (
    <section
      class="studio team"
      role="dialog"
      aria-label={`Team Builder · ${store.projects.value.find((p) => p.key === open.project)?.name ?? folder}`}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.preventDefault();
        e.stopPropagation();
        close(props);
      }}
    >
      <header class="st-head">
        <h2>Team Builder</h2>
        <input aria-label="Team name" maxLength={80} value={spec.name} onInput={(e) => setSpec({ ...spec, name: e.currentTarget.value })} />
        <button type="button" class="icon-btn" aria-label="Close Team Builder" onClick={() => close(props)}>
          <Icon name="x" />
        </button>
      </header>
      {running && (
        <p class="st-row" aria-label="Running team">
          <span class="st-note">{`Running: ${running.name}`}</span>
          <TeamControls store={store} actions={actions} run={running} />
        </p>
      )}
      <div class="st-tabs" role="tablist">
        {(
          [
            ['tree', 'Team'],
            ['describe', 'Describe'],
          ] as const
        ).map(([v, label]) => (
          <button type="button" role="tab" class="btn" aria-selected={view === v} key={v} onClick={() => setView(v)}>
            {label}
          </button>
        ))}
        <button type="button" class="btn" onClick={() => setSpec(opusPreset())} title="The lead on Opus at high, its subagents on Opus at medium">
          Opus lead + Opus team
        </button>
        {saved.map((p) => (
          <button type="button" class="btn" key={p.id} onClick={() => openPreset(open.project, folder, p, false)}>
            {p.name}
          </button>
        ))}
      </div>
      {view === 'describe' && (
        <>
          <textarea aria-label="Describe the team" rows={4} maxLength={2000} placeholder="e.g. an Opus lead at high effort, a backend lead and a tests lead in their own tabs, each with two subagents at low effort; 8 agents, 3 at once." value={words} onInput={(e) => setWords(e.currentTarget.value)} />
          <p class="st-row">
            <span class="st-note">ask</span>
            <select aria-label="Ask" value={askTo} onChange={(e) => setAskTo(Number(e.currentTarget.value))}>
              {[...tabs.map((t): [string, string] => [String(t.id), tabWord(store, t.id)]), [String(NEW_TAB), 'a new Claude tab'] as [string, string]].map(opt)}
            </select>
            <button type="button" class="btn btn-quiet" disabled={words.trim().length === 0} onClick={() => ask(teamRequest(words), askTo)}>
              Ask Claude to draft it
            </button>
            {waiting && target !== NEW_TAB && (
              <button type="button" class="btn" onClick={() => askTeamReply(target, waiting.after)}>
                Read the reply
              </button>
            )}
          </p>
        </>
      )}
      {reply?.type === 'team_reply' && waiting && reply.session_id === target && reply.text && reply.message && (
        <p class="st-err" role="alert">
          {`${tabWord(store, target)}'s team doesn't parse: ${reply.line ? `line ${reply.line}${reply.column ? `, column ${reply.column}` : ''}: ` : ''}${reply.message}`}
          <button type="button" class="btn" onClick={() => ask(teamFixRequest(reply.line ? `line ${reply.line}, column ${reply.column ?? 1}: ` : '', reply.message!), target)}>
            Ask Claude to fix it
          </button>
        </p>
      )}
      {view === 'tree' && (
        <>
          <ol class="tb-tree" aria-label="The team">
            {node(spec.lead, -1)}
            <li class="tb-teams">
              <ol aria-label="Team leads">{spec.teams.map((n, t) => node(n, t))}</ol>
            </li>
          </ol>
          <p class="st-row">
            {spec.teams.length < MAX_TEAM_LEADS && (
              <button type="button" class="btn" onClick={() => setSpec(addTeam(spec))}>
                + team lead
              </button>
            )}
            <span class="st-note">Drag, or Alt+↑/↓, to reorder or move a subagent to another lead</span>
            {runsLink.filesOn.value && !Files && (
              <button type="button" class="btn" onClick={() => void import('./AgentFiles').then((m) => setFiles(() => m.AgentFiles))}>
                Per-agent models…
              </button>
            )}
          </p>
          {Files && <Files link={runsLink} folder={folder} spec={spec} isolate={warnings.some((w) => w.kind === 'shared_tree')} onSpec={setSpec} onClose={() => setFiles(null)} />}
          <p class="st-row">
            <label>
              {'Send out at most '}
              <input type="number" aria-label="Most agents in all" min={1} max={MAX_TEAM_AGENTS} value={spec.limits.total} onInput={(e) => setSpec(setLimits(spec, Number(e.currentTarget.value), spec.limits.parallel))} />
              {' agents, '}
            </label>
            <label>
              <input type="number" aria-label="Most agents at once" min={1} max={spec.limits.total} value={spec.limits.parallel} onInput={(e) => setSpec(setLimits(spec, spec.limits.total, Number(e.currentTarget.value)))} />
              {' at once'}
            </label>
            <label title="Kept in this window only. A first guess: half this PC's logical processors.">
              {' · this PC runs '}
              <input type="number" aria-label="Agents this PC runs comfortably" min={1} max={64} value={cap} onInput={(e) => setCapTo(Number(e.currentTarget.value))} />
              {' comfortably'}
            </label>
          </p>
        </>
      )}
      <ul class="tb-checks" aria-label="Protection check">
        {warnings.length === 0 && <li class="st-note">No shared working tree, and within what this PC runs comfortably.</li>}
        {warnings.map((w) => (
          <li class="st-warn" key={w.kind}>
            {warningWords(w)}
            {w.kind === 'shared_tree' && (
              <button type="button" class="btn" onClick={() => setSpec(w.teams.reduce((s, t) => setNode(s, t, { worktree: true }), spec))}>
                Own worktree for each
              </button>
            )}
          </li>
        ))}
      </ul>
      {note && (
        <p class="st-note" role="status">
          {note}
        </p>
      )}
      <p class="st-row">
        <input class="grow" aria-label="Goal" placeholder="Goal (optional): the lead asks you what each team does" value={goal} onInput={(e) => setGoal(e.currentTarget.value)} />
        <button type="button" class="btn" disabled={blocked} onClick={doCheck}>
          Check
        </button>
      </p>
      {plan && (
        <>
          <ol aria-label="What starts">
            {plan.steps.map((s) => (
              <li class="st-step" key={s.id}>
                <p class="st-row">{`${stepLabel(s.id)}: ${s.to.map((r) => (r.new ? (r.new.isolated ? `a new isolated session (${r.new.isolated.name})` : 'a new Claude tab') : tabWord(store, r.session_id ?? -1))).join(', ')} · ${modelWords(s.model, s.effort)}`}</p>
                {s.env && s.env.length > 0 && <p class="st-note">{`Starts with ${envWords(s.env)}`}</p>}
                {s.refused && <p class="st-warn">{`Refused: ${refusalWords(s.refused)}`}</p>}
              </li>
            ))}
          </ol>
          {plan.shared_copy?.map((c) => (
            <p class="st-warn" key={c.steps.join()}>
              {`${c.steps.map(stepLabel).join(' and ')} would work in the shared copy at once. `}
              <label>
                <input type="checkbox" checked={isolate} onChange={(e) => setIsolate(e.currentTarget.checked)} /> Give each its own copy
              </label>
            </p>
          ))}
          <p class="st-note">{`Launch starts the lead's tab and puts its instructions in the composer: your Enter sends them. ${plan.new_tabs > 1 ? `The ${plan.new_tabs - 1} team lead tab${plan.new_tabs === 2 ? '' : 's'} start from the run strip, a click each.` : ''}`}</p>
        </>
      )}
      {reply?.type === 'playbook_refused' && <p class="st-err" role="alert">{`${reply.line ? `Line ${reply.line}: ` : ''}${reply.message}`}</p>}
      {reply?.type === 'run_refused' && <p class="st-err" role="alert">{refusalWords({ reason: reply.reason, detail: reply.detail })}</p>}
      <details class="tb-prompt">
        <summary>The lead's instructions</summary>
        <p class="st-text">{interview(spec, goal)}</p>
      </details>
      <footer class="st-foot">
        <span class="st-note">{reply?.type === 'saved' ? 'Saved' : reply?.type === 'pending' ? 'Asking…' : 'Kaava never types /effort or /model'}</span>
        <button type="button" class="btn" disabled={blocked} onClick={() => savePreset(chosen?.id, JSON.stringify(toPlaybook(spec, folder), null, 2))}>
          Save
        </button>
        <button type="button" class="btn btn-quiet" disabled={!plan || blocked} title={plan ? "Starts the lead's tab and puts its instructions in the composer" : 'Check first'} onClick={() => plan && startRun(store, plan, isolate ? (plan.shared_copy ?? []).flatMap((c) => c.steps) : [])}>
          Launch
        </button>
      </footer>
    </section>
  );
}

const cap1 = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
