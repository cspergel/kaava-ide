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
// - **Smart mode** (Part S): a Chief of Staff team lead's Models: Fixed · Smart, budget and allowlist, in a
//   chunk of its own (ui/SmartLead.tsx).
// - **Per-agent models…** (optional, "Decided 2026-11-28"): a guided flow in a chunk of its own
//   (ui/AgentFiles.tsx) that explains, turns on a model and effort per subagent, previews the
//   subagent files Kaava would write, and writes them only on Approve.
import type { ComponentType, JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { runsLink, type Effort, type Leeway, type TeamNode, type TeamOpen, type TeamSpec } from '../runs';
import { askTeamReply, bind, dryRun, openCos, openPreset, presetsFor, refusalWords, savePreset, startRun, tabWord } from '../state/runs';
import {
  addSub, addTeam, ARCHITECT_PICKS, architectKey, blocks, check, defaultCap, dropTeam, fromInfo, interview, MAX_TEAM_AGENTS, MAX_TEAM_LABEL, MAX_TEAM_LEADS, MAX_TEAM_SUBAGENTS, MAX_TEAM_TABS, modelWords, moveNode, opusPreset, pickOf, pinned,
  remove, rename, reparent, roleOf, ROLE_WORD, setArchitect, setLimits, setNode, setPick, stepOf, TEAM_EFFORTS, TEAM_MODELS, teamFixRequest, teamRequest, toPlaybook, warningWords, type Ref,
} from '../state/teams';
import { buildPrompt, DEFAULT_ROOT, LEEWAY, slugOf, specPhase } from '../state/cosPrompts';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import { rectOf } from './Popover';
import type { Props as FilesProps } from './AgentFiles';
import type { Props as SmartProps } from './SmartLead';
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
  return open ? <Sheet {...props} open={open} key={`${open.project}#${open.id ?? ''}#${open.preset ?? ''}#${open.lead ?? ''}`} /> : null;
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
  const [spec, setSpec] = useState<TeamSpec>(() => open.shaped ?? fromInfo(chosen) ?? opusPreset());
  const [loop, setLoop] = useState(false);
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
  // Smart mode's row per Chief of Staff team lead (Part S): its own chunk, loaded once one is in the tree.
  const [Smart, setSmart] = useState<ComponentType<SmartProps> | null>(null);
  const leads = runsLink.smartOn.value && (!!spec.cos || spec.teams.some((n) => n.role === 'team_lead'));
  useEffect(() => void (leads && !Smart && import('./SmartLead').then((m) => setSmart(() => m.SmartLead))), [leads]);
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
  const dry = reply?.type === 'run_plan' && asked === key ? reply : null;
  const target = waiting ? waiting.session || (store.composer.awaitingTab.value ? NEW_TAB : (store.composer.to.value[0] ?? NEW_TAB)) : NEW_TAB;
  const state = target ? store.status.value.sessions.get(target)?.state : undefined;
  useEffect(() => root.current?.focus(), []);
  useEffect(() => open.keep?.(spec), [spec]);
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
    } else if (drag && t >= 0 && drag.t >= 0) setSpec((x) => dropTeam(x, drag.t, t));
    setDrag(null);
  };
  const node = (n: TeamNode, t: number): JSX.Element => {
    const who = t < 0 ? 'The lead' : n.label || `Team lead ${t + 1}`;
    const set = (patch: Partial<TeamNode>): void => setSpec((x) => setNode(x, t, patch));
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
          <input class="grow" aria-label={`${who}: label`} maxLength={MAX_TEAM_LABEL} value={n.label} onInput={(e) => { const v = e.currentTarget.value; setSpec((x) => rename(x, { t }, v)); }} />
          {sel(`${who}: model`, n.model ?? '', models(n.model), (m) => set({ model: m || undefined }), tabbed ? 'Its tab starts with it (ANTHROPIC_MODEL)' : 'The lead is asked to start it with it')}
          {sel(`${who}: effort`, n.effort ?? 'medium', efforts, (v) => set({ effort: v as Effort }))}
          {t >= 0 && (
            <button type="button" class="icon-btn" aria-label={`Remove ${who}`} onClick={() => setSpec((x) => remove(x, { t }))}>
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
        {Smart && (t < 0 ? !!spec.cos : n.role === 'team_lead') && <Smart node={n} files={spec.agent_files === true} set={set} main={t < 0} />}
        {viaFiles && n.effort && <p class="st-note">{n.effort === 'max' ? 'Max is no settings level: type /effort max in its tab (Kaava never types it).' : `${cap1(n.effort)} goes into the project's effortLevel when you approve the agent files.`}</p>}
        {!tabbed && <p class="st-note">{spec.agent_files ? 'A subagent of the lead: its model and effort are in its approved agent file.' : "A subagent of the lead: its model and effort are asked in the lead's instructions, not set."}</p>}
        <ol class="tb-subs" aria-label={`${who}: subagents`}>
          {n.subagents.map((s, i) => (
            <li class="tb-sub" key={`s${t}.${i}`} draggable onDragStart={(e) => (e.stopPropagation(), setDrag({ t, s: i }))} onDragEnd={() => setDrag(null)} onKeyDown={(e) => keyMove(e, { t, s: i })}>
              <input class="grow" aria-label={`${who}: subagent ${i + 1}`} maxLength={MAX_TEAM_LABEL} value={s} onInput={(e) => { const v = e.currentTarget.value; setSpec((x) => rename(x, { t, s: i }, v)); }} />
              {roleOf(n, i) && <span class="st-note">{ROLE_WORD[roleOf(n, i)!]}</span>}
              {roleOf(n, i) === 'architect' && sel('The architect: model and effort', architectKey(spec), ARCHITECT_PICKS, (v) => setSpec((x) => setArchitect(x, v)), "Your pick: written as its agent file's model and effort, on Approve")}
              {spec.agent_files && roleOf(n, i) !== 'architect' && sel(`${who}: subagent ${i + 1} model`, pickOf(n, i).model ?? '', [THEIRS, ...models(pickOf(n, i).model).filter(([v]) => v)], (m) => setSpec((x) => setPick(x, { t, s: i }, { model: m || undefined })))}
              {spec.agent_files && roleOf(n, i) !== 'architect' && sel(`${who}: subagent ${i + 1} effort`, pickOf(n, i).effort ?? '', [THEIRS, ...efforts], (v) => setSpec((x) => setPick(x, { t, s: i }, { effort: (v || undefined) as Effort | undefined })))}
              <button type="button" class="icon-btn" aria-label={`Remove ${s || `subagent ${i + 1}`}`} onClick={() => setSpec((x) => remove(x, { t, s: i }))}>
                <Icon name="x" />
              </button>
            </li>
          ))}
        </ol>
        {n.subagents.length < MAX_TEAM_SUBAGENTS && (
          <p class="st-row">
            <button type="button" class="btn" onClick={() => setSpec((x) => addSub(x, t))}>
              + subagent
            </button>
          </p>
        )}
      </li>
    );
  };
  // A Chief of Staff team (spec.cos): its leeway, its plan phase, and the build prompt instead of a launch.
  const cos = spec.cos;
  const plan = store.plans.byProject.value.get(open.project)?.plan;
  const phase = specPhase(plan) ?? '1';
  const lead = open.lead ?? tabs[0]?.id;
  const setLeeway = (l: Leeway): void => {
    setSpec((x) => ({ ...x, leeway: l }));
    // The project's default from now on (Kaava's setting; a first run starts at Ask).
    if (cos) runsLink.send?.({ type: 'set_cos_folder', project: folder, folder: cos.folder.split('/').slice(0, -1).join('/') || DEFAULT_ROOT, leeway: l });
  };
  const shapeHere = (): void =>
    void import('../state/teamShape').then((m) => {
      const s = m.shapeFromGraph({ plan, slug: slugOf(cos?.folder.split('/').pop() ?? spec.name), root: DEFAULT_ROOT, integration: cos?.integration, live, cap, leeway: spec.leeway ?? 'ask', architect: spec.architect });
      if (s) setSpec(s.spec);
      setNote(s ? `Shaped from phase ${s.phase}: ${s.tickets} tickets, widest ready frontier ${s.widest}${s.large.length ? `; split first: ${s.large.join(', ')}` : ''}${s.cycles.length ? `; a cycle: ${s.cycles.join(', ')}` : ''}. Edit it, then preview the files.` : 'No open tickets in docs/BUILD-PLAN.md to shape a team from.');
    });
  // The build step (E2E run 2: Load the team first), its own chunk.
  const [Build, setBuild] = useState<typeof import('./CosBuild') | null>(null);
  useEffect(() => void (cos && !Build && import('./CosBuild').then((m) => setBuild(() => m))), [!!cos]);
  const fillBuild = (to = lead): void => {
    const c = store.composer;
    const t = buildPrompt(spec, phase, loop ? { turns: 100 } : undefined);
    c.play({ mode: 'ask', text: t, caret: [t.length, t.length], ...(to ? { to: [to] } : {}) });
    c.summon();
    // The lead's "no reports yet" grace counts from here, not from its pick (B9).
    store.cos.started(open.project, Date.now());
    setNote("The build prompt is in the composer, for the lead: your Enter sends it.");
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
        <input aria-label="Team name" maxLength={80} value={spec.name} onInput={(e) => { const v = e.currentTarget.value; setSpec((x) => ({ ...x, name: v })); }} />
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
        <button type="button" class="btn" title="A goal, an interview, then a team shaped from the tickets" onClick={() => openCos(open.project, folder)}>
          Chief of Staff…
        </button>
        {Array.isArray(plan?.tasks) && (
          <button type="button" class="btn" title="A team shaped from docs/BUILD-PLAN.md's task graph: team leads per area, implementers per ready frontier" onClick={shapeHere}>
            Shape from plan
          </button>
        )}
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
          <ol class="tb-tree" aria-label="The team" inert={open.done}>
            {node(spec.lead, -1)}
            <li class="tb-teams">
              <ol aria-label="Team leads">{spec.teams.map((n, t) => node(n, t))}</ol>
            </li>
          </ol>
          <p class="st-row">
            {spec.teams.length < MAX_TEAM_LEADS && (
              <button type="button" class="btn" onClick={() => setSpec((x) => addTeam(x))}>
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
          {Files && <Files link={runsLink} folder={folder} spec={spec} isolate={warnings.some((w) => w.kind === 'shared_tree')} lead={cos && lead} onSpec={setSpec} onClose={() => setFiles(null)} />}
          <p class="st-row">
            <label>
              {'Send out at most '}
              <input type="number" aria-label="Most agents in all" min={1} max={MAX_TEAM_AGENTS} value={spec.limits.total} onInput={(e) => { const v = Number(e.currentTarget.value); setSpec((x) => setLimits(x, v, x.limits.parallel)); }} />
              {' agents, '}
            </label>
            <label>
              <input type="number" aria-label="Most agents at once" min={1} max={spec.limits.total} value={spec.limits.parallel} onInput={(e) => { const v = Number(e.currentTarget.value); setSpec((x) => setLimits(x, x.limits.total, v)); }} />
              {' at once'}
            </label>
            <label title="Kept in this window only. A first guess: half this PC's logical processors.">
              {' · this PC runs '}
              <input type="number" aria-label="Agents this PC runs comfortably" min={1} max={64} value={cap} onInput={(e) => setCapTo(Number(e.currentTarget.value))} />
              {' comfortably'}
            </label>
          </p>
          {cos && (
            <p class="st-row">
              {sel('Leeway', spec.leeway ?? 'ask', (Object.keys(LEEWAY) as Leeway[]).map((l): [string, string] => [l, `Leeway: ${LEEWAY[l].words}`]), (v) => setLeeway(v as Leeway), "How much the architect and leads may decide alone: written into their briefs, on Approve")}
              <span class="st-note">{`Waits for your Acknowledge: ${LEEWAY[spec.leeway ?? 'ask'].waits.join(', ')}`}</span>
              {spec.leeway && spec.leeway !== 'ask' && (
                <label title="The build prompt starts with /goal: Claude keeps working until every ticket is done (its evaluator's tokens are billed too)">
                  <input type="checkbox" checked={loop} onChange={(e) => setLoop(e.currentTarget.checked)} /> Keep working until done (/goal)
                </label>
              )}
            </p>
          )}
        </>
      )}
      <ul class="tb-checks" aria-label="Protection check">
        {warnings.length === 0 && <li class="st-note">No shared working tree, and within what this PC runs comfortably.</li>}
        {warnings.map((w) => (
          <li class="st-warn" key={w.kind}>
            {warningWords(w)}
            {w.kind === 'shared_tree' && (
              <button type="button" class="btn" onClick={() => setSpec((x) => w.teams.reduce((s, t) => setNode(s, t, { worktree: true }), x))}>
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
      {dry && (
        <>
          <ol aria-label="What starts">
            {dry.steps.map((s) => (
              <li class="st-step" key={s.id}>
                <p class="st-row">{`${stepLabel(s.id)}: ${s.to.map((r) => (r.new ? (r.new.isolated ? `a new isolated session (${r.new.isolated.name})` : 'a new Claude tab') : tabWord(store, r.session_id ?? -1))).join(', ')} · ${modelWords(s.model, s.effort)}`}</p>
                {s.env && s.env.length > 0 && <p class="st-note">{`Starts with ${envWords(s.env)}`}</p>}
                {s.refused && <p class="st-warn">{`Refused: ${refusalWords(s.refused)}`}</p>}
              </li>
            ))}
          </ol>
          {dry.shared_copy?.map((c) => (
            <p class="st-warn" key={c.steps.join()}>
              {`${c.steps.map(stepLabel).join(' and ')} would work in the shared copy at once. `}
              <label>
                <input type="checkbox" checked={isolate} onChange={(e) => setIsolate(e.currentTarget.checked)} /> Give each its own copy
              </label>
            </p>
          ))}
          <p class="st-note">{`Launch starts the lead's tab and puts its instructions in the composer: your Enter sends them. ${dry.new_tabs > 1 ? `The ${dry.new_tabs - 1} team lead tab${dry.new_tabs === 2 ? '' : 's'} start from the run strip, a click each.` : ''}`}</p>
        </>
      )}
      {reply?.type === 'playbook_refused' && <p class="st-err" role="alert">{`${reply.line ? `Line ${reply.line}: ` : ''}${reply.message}`}</p>}
      {reply?.type === 'run_refused' && <p class="st-err" role="alert">{refusalWords({ reason: reply.reason, detail: reply.detail })}</p>}
      <details class="tb-prompt">
        <summary>The lead's instructions</summary>
        <p class="st-text">{cos ? buildPrompt(spec, phase, loop ? { turns: 100 } : undefined) : interview(spec, goal)}</p>
      </details>
      <footer class="st-foot">
        <span class="st-note">{reply?.type === 'saved' ? 'Saved' : reply?.type === 'pending' ? 'Asking…' : 'Kaava never types /effort or /model'}</span>
        <button type="button" class="btn" disabled={blocked} onClick={() => savePreset(chosen?.id, JSON.stringify(toPlaybook(spec, folder), null, 2))}>
          Save
        </button>
        {cos ? (
          Build && <Build.CosBuild store={store} actions={actions} project={open.project} folder={folder} lead={lead} disabled={blocked} fill={fillBuild} />
        ) : (
          <button type="button" class="btn btn-quiet" disabled={!dry || blocked} title={dry ? "Starts the lead's tab and puts its instructions in the composer" : 'Check first'} onClick={() => dry && startRun(store, dry, isolate ? (dry.shared_copy ?? []).flatMap((c) => c.steps) : [])}>
            Launch
          </button>
        )}
      </footer>
    </section>
  );
}

const cap1 = (s: string): string => s.charAt(0).toUpperCase() + s.slice(1);
