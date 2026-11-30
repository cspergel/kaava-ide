// One `render()` per static container of index.html. The chrome reads the store and calls
// actions; it never renders into #panes or #tabs (main.ts's), so it can never re-create an
// xterm.js host, take focus from a terminal's textarea, or reflow a terminal.
import { render, type ComponentType, type JSX } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { signal, useComputed } from '@preact/signals';
import { runsLink } from '../runs';
import { newProjectLink } from '../newProject';
import { openWalk, walkLink } from '../walkthrough';
import { folderKey } from '../state/projects';
import type { Actions, Rect, Store } from '../state/store';
import { launchers } from '../state/agents';
import { AttentionQueue, Toast } from './Alerts';
import { CustomizeMenu } from './Customize';
import { Header, TopBar } from './Header';
// Project binders' menus and dialogs (the binders plan): the UI chunk's parts.
import { Part } from '../binders/lazy';
// ACP tabs (the ACP plan, Task X6): the `AcpUi` chunk's parts.
import { AcpPart } from './acp/lazy';
import { Popover, rectOf, type CloseReason } from './Popover';
import { PathBox, Sidebar } from './Sidebar';
import { Rail } from './Rail';
import { StatusBar } from './StatusBar';
import { NewSessionButton, NewSessionMenu, SessionMenu, TerminalStrip } from './TerminalStrip';
import { PaneHeads } from './PaneHeads';
import { PaneMenu, PanePicker, SplitButton, SplitMenu, TabMenu } from './SplitMenu';
import { PreviewsButton } from './PeekLayer';
import { loadUsage, usageChunk, type UsageChunk } from './usage-lazy';
import './shell.css';

interface Props {
  store: Store;
  actions: Actions;
}

type PresetsComponent = typeof import('./PlanPresets').PlanPresets;
const presets = signal<PresetsComponent | null>(null);

/**
 * The current project has no session yet (or its last one was closed). Read and found without a
 * plan, it also offers the planning presets (their own chunk, loaded when first shown); and
 * "Resume a conversation…" (Kaava's picker) only when its folder has Claude conversations: asked
 * once each time it shows.
 */
export function Empty({ store, actions }: Props): JSX.Element | null {
  const empty = store.shown.value === null && store.current.value !== null;
  const folder = empty ? (store.model.get(store.current.value!)?.folder ?? null) : null;
  const ok = store.conversationsOk.value;
  useEffect(() => {
    if (folder && ok) actions.listConversations(folder);
  }, [folder, ok]);
  if (!empty) return store.current.value === null && store.projects.value.length === 0 ? <NoProjects store={store} /> : null;
  const key = store.current.value!;
  const project = store.projects.value.find((p) => p.key === key);
  const read = store.plans.byProject.value.get(key);
  const P = read && !read.plan ? presets.value : null;
  if (read && !read.plan && !P) void import('./PlanPresets').then((m) => (presets.value = m.PlanPresets));
  const c = store.conversations.value;
  const some = ok && folder !== null && c?.cwd === folder && c.list.length > 0;
  return (
    <div class="empty">
      <span>No session in {project?.name ?? 'this project'} yet.</span>
      {/* The two doors: a new project, or run this one (Map it, Resume, Use this plan…). */}
      <span class="row" data-doors="">
        {newProjectLink.on && (
          <button type="button" class="btn" data-door="new" onClick={() => (store.overlay.value = { kind: 'newProject', anchor: null })}>
            New project…
          </button>
        )}
        <button type="button" class="btn btn-quiet" data-run-plan="" data-door="existing" onClick={() => openWalk({ folder, view: 'existing' })}>
          {`Run ${project?.name ?? 'this project'}…`}
        </button>
      </span>
      <span class="row">
        {launchers().map((l, i) => (
          <button type="button" class={i === 0 ? 'btn btn-quiet' : 'btn'} key={l.program} onClick={() => actions.spawn(l.program)}>
            {l.label}
          </button>
        ))}
        {some && (
          <button type="button" class="btn" data-opens="conversations" onClick={(e) => (store.overlay.value = { kind: 'conversations', anchor: rectOf(e.currentTarget), folder: folder! })}>
            Resume a conversation…
          </button>
        )}
      </span>
      {P && <P store={store} actions={actions} project={key} spawn />}
    </div>
  );
}

/**
 * No project at all yet (a first run): the two ways in, as the Workspaces + offers them. Add a
 * folder… opens the path box under the button; New project… (when the supervisor lists
 * `project_create`) opens its sheet.
 */
function NoProjects({ store }: { store: Store }): JSX.Element {
  return (
    <div class="empty">
      <span>No projects yet.</span>
      <span class="row">
        {newProjectLink.on && (
          <button type="button" class="btn btn-quiet" data-door="new" onClick={() => (store.overlay.value = { kind: 'newProject', anchor: null })}>
            New project…
          </button>
        )}
        <button type="button" class="btn" data-opens="pathbox" data-door="existing" onClick={(e) => (store.overlay.value = { kind: 'pathbox', anchor: rectOf(e.currentTarget) })}>
          Add a folder…
        </button>
      </span>
    </div>
  );
}

type ConversationsProps = Parameters<typeof import('./Conversations').Conversations>[0];
/** Kaava's conversation picker, from its own chunk the first time it opens (the resume-ux lane). */
function LazyConversations(props: ConversationsProps): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ConversationsProps> | null>(null);
  useEffect(() => {
    let live = true;
    void import('./Conversations').then((m) => live && setC(() => m.Conversations));
    return () => {
      live = false;
    };
  }, []);
  return C ? <C {...props} /> : null;
}

/**
 * The one-time hint when the terminal is light and a Claude session is open: Claude Code draws in
 * its own colours (for a dark terminal unless told otherwise), which Kaava never changes. Shown
 * until dismissed, and never again once it is (`kaava.claudeHint`). It takes no focus.
 */
export function ClaudeHint({ store, actions }: Props): JSX.Element | null {
  if (!store.terminalLight.value || store.claudeHintDismissed.value) return null;
  if (!store.sessions.value.some((s) => s.program === 'claude' && s.alive)) return null;
  return (
    <div class="claude-hint" role="status">
      <span>Claude Code has its own colours: run /theme in Claude and pick a light theme.</span>
      <button type="button" class="btn btn-quiet" onClick={() => actions.dismissClaudeHint()}>
        Got it
      </button>
    </div>
  );
}

type BriefComponent = typeof import('./Brief').BriefPanel;
const brief = signal<BriefComponent | null>(null);

/**
 * The recovery brief (Phase 1, Task 12), from its own chunk, loaded when the first brief comes
 * (then kept): nothing of it is in the main bundle while none has opened (the binders plan, W11).
 */
export function LazyBrief({ store, actions }: Props): JSX.Element | null {
  const C = brief.value;
  if (store.brief.value === null) return null;
  if (!C) void import('./Brief').then((m) => (brief.value = m.BriefPanel));
  return C ? <C store={store} actions={actions} /> : null;
}

type RepoDetailComponent = typeof import('./RepoDetail').RepoDetail;
let repoDetail: RepoDetailComponent | null = null;

/** RepoDetail, from its own chunk (loaded on first use, then kept). */
export function LazyRepoDetail(props: Props & { anchor: Rect; onClose: (reason: CloseReason) => void }): JSX.Element | null {
  const [C, setC] = useState<RepoDetailComponent | null>(() => repoDetail);
  useEffect(() => {
    if (C) return;
    let live = true;
    void import('./RepoDetail').then((m) => {
      repoDetail = m.RepoDetail;
      if (live) setC(() => m.RepoDetail);
    });
    return () => {
      live = false;
    };
  }, []);
  return C ? <C {...props} /> : null;
}

type BoardComponent = typeof import('./BuildMap').Board;
let board: BoardComponent | null = null;

/**
 * The Build Map and Mission Control (the controller plan, M1.6, M1.7), from their own chunk with
 * its CSS, loaded the first time one opens (then kept). Nothing renders, and nothing is loaded,
 * while neither is open.
 */
export function LazyBoard(props: Props): JSX.Element | null {
  const wanted = props.store.plans.open.value !== null;
  const [C, setC] = useState<BoardComponent | null>(() => board);
  useEffect(() => {
    if (C || !wanted) return;
    let live = true;
    void import('./BuildMap').then((m) => {
      board = m.Board;
      if (live) setC(() => m.Board);
    });
    return () => {
      live = false;
    };
  }, [wanted]);
  return C && wanted ? <C {...props} /> : null;
}

type ComposerComponent = typeof import('./Composer').Composer;
let composer: ComposerComponent | null = null;

/**
 * The composer (the controller plan, M1.3), from its own chunk with its CSS, loaded the first time
 * it is summoned (then kept). Nothing renders, and nothing is loaded, while it is closed with no
 * receipts to show.
 */
export function LazyComposer(props: Props): JSX.Element | null {
  const c = props.store.composer;
  const wanted = c.open.value || c.sent.value !== null;
  const [C, setC] = useState<ComposerComponent | null>(() => composer);
  useEffect(() => {
    if (C || !wanted) return;
    let live = true;
    void import('./Composer').then((m) => {
      composer = m.Composer;
      if (live) setC(() => m.Composer);
    });
    return () => {
      live = false;
    };
  }, [wanted]);
  return C && wanted ? <C {...props} /> : null;
}

type StripComponent = typeof import('./RunStrip').RunStrip;
let strip: StripComponent | null = null;

/**
 * The run strip (the controller plan, M2.4), from its own chunk, loaded the first time the shown
 * project has a run. It is given one computed signal, that project's run, which notifies only when
 * the run changes (runsLink keeps an unchanged run's object): nothing else draws it again.
 */
export function LazyRunStrip(props: Props): JSX.Element | null {
  const { store } = props;
  const run = useComputed(() => {
    const folder = store.projects.value.find((p) => p.key === store.current.value)?.folder;
    return folder ? (runsLink.runs.value.get(folderKey(folder)) ?? null) : null;
  });
  const [C, setC] = useState<StripComponent | null>(() => strip);
  const wanted = run.value !== null;
  useEffect(() => {
    if (C || !wanted) return;
    void import('./RunStrip').then((m) => setC(() => (strip = m.RunStrip)));
  }, [wanted]);
  return C && wanted ? <C {...props} run={run} /> : null;
}

type StudioComponent = typeof import('./Studio').Studio;
let studio: StudioComponent | null = null;

/** Strategy Studio's sheet (M2.5), from its own chunk, loaded the first time it opens (then kept). */
function LazyStudio(props: Props): JSX.Element | null {
  const [C, setC] = useState<StudioComponent | null>(() => studio);
  useEffect(() => void (C || import('./Studio').then((m) => setC(() => (studio = m.Studio)))), []);
  return C ? <C {...props} /> : null;
}

type TeamComponent = typeof import('./TeamBuilder').TeamBuilder;
let team: TeamComponent | null = null;

/** Team Builder's sheet ("Decided 2026-11-27"), from its own chunk, loaded the first time it opens. */
function LazyTeam(props: Props): JSX.Element | null {
  const [C, setC] = useState<TeamComponent | null>(() => team);
  useEffect(() => void (C || import('./TeamBuilder').then((m) => setC(() => (team = m.TeamBuilder)))), []);
  return C ? <C {...props} /> : null;
}

type CosComponent = typeof import('./CosStart').CosStart;
let cos: CosComponent | null = null;

/** The Chief of Staff sheet (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.1), the `Cos` chunk, loaded the first time it opens. */
function LazyCos(props: Props): JSX.Element | null {
  const [C, setC] = useState<CosComponent | null>(() => cos);
  useEffect(() => void (C || import('./CosStart').then((m) => setC(() => (cos = m.CosStart)))), []);
  return C ? <C {...props} /> : null;
}

type DockComponent = typeof import('./CosDock').CosDock;
let dock: DockComponent | null = null;

/**
 * The Chief of Staff's dock (ui/CosDock.tsx, its chunk), beside the terminal: only while the
 * current project's plan has a Chief of Staff goal (its `cos` block) and the supervisor lists
 * FEATURE_COS. Loaded the first time one shows. Its coming and going refits the terminals once.
 */
export function CosDockHost({ store, actions }: Props): JSX.Element | null {
  const key = store.current.value;
  const on = key !== null && store.cos.on.value && store.plans.byProject.value.get(key)?.plan?.cos !== undefined;
  const [C, setC] = useState<DockComponent | null>(() => dock);
  useEffect(() => void (on && !C && import('./CosDock').then((m) => setC(() => (dock = m.CosDock)))), [on]);
  const shown = on && !!C;
  const was = useRef(false);
  useLayoutEffect(() => {
    if (was.current !== shown) actions.refit?.();
    was.current = shown;
  }, [shown]);
  return on && C ? <C store={store} actions={actions} project={key!} runs={runsLink} /> : null;
}

/**
 * The quota forecaster's popover or its Customize → Usage sheet, from the `usage` chunk (with its
 * CSS), loaded the first time either opens (then kept).
 */
export function LazyUsage(props: Props & { anchor: Rect | null; sheet: boolean; onClose: (reason: CloseReason) => void }): JSX.Element | null {
  const [m, setM] = useState<UsageChunk | null>(() => usageChunk);
  useEffect(() => {
    if (m) return;
    let live = true;
    void loadUsage().then((c) => live && setM(() => c));
    return () => {
      live = false;
    };
  }, []);
  if (!m) return null;
  const { sheet, ...rest } = props;
  return sheet ? <m.StatuslineSheet {...rest} /> : <m.UsageDetail {...rest} />;
}

/** SpyDetail's props (ui/SpyDetail.tsx). */
type SpyDetailProps = Parameters<typeof import('./SpyDetail').SpyDetail>[0];

/** A child agent's detail, from its own chunk, loaded the first time one opens (the Spy plan, Task 5). */
function LazySpyDetail(props: SpyDetailProps): JSX.Element | null {
  const [Detail, setDetail] = useState<ComponentType<SpyDetailProps> | null>(null);
  useEffect(() => {
    let live = true;
    void import('./SpyDetail').then((m) => live && setDetail(() => m.SpyDetail));
    return () => {
      live = false;
    };
  }, []);
  return Detail ? <Detail {...props} /> : null;
}

type ProfilesProps = Props & { anchor: Rect; onClose: (r: CloseReason) => void };
/** Customize → Profiles, from its chunk the first time it opens (the adapters plan, Task B4). */
function LazyProfiles(props: ProfilesProps): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ProfilesProps> | null>(null);
  useEffect(() => {
    let live = true;
    void import('./Profiles').then((m) => live && setC(() => m.Profiles));
    return () => {
      live = false;
    };
  }, []);
  return C ? <C {...props} /> : null;
}

type WalkComponent = typeof import('./Walkthrough').Walkthrough;
let walk: WalkComponent | null = null;
/** The two doors and the Watch view, the `Walkthrough` chunk, loaded the first time it opens (then kept). */
function LazyWalk(props: Props): JSX.Element | null {
  const [C, setC] = useState<WalkComponent | null>(() => walk);
  useEffect(() => void (C || import('./Walkthrough').then((m) => setC(() => (walk = m.Walkthrough)))), []);
  return C ? <C {...props} /> : null;
}

/** New project… (docs/plans/2026-11-29-new-project.md), from its chunk the first time it opens. */
function LazyNewProject(props: Props & { onClose: (r: CloseReason) => void }): JSX.Element | null {
  const [C, setC] = useState<ComponentType<Props & { onClose: (r: CloseReason) => void }> | null>(null);
  useEffect(() => void import('./NewProject').then((m) => setC(() => m.NewProject)), []);
  return C ? <C {...props} /> : null;
}

/** A project's Model and effort, from its chunk the first time it opens (the adapters plan, "Decided 2026-11-27"). */
function LazyProjectModel(props: ProfilesProps & { folder?: string }): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ProfilesProps & { folder?: string }> | null>(null);
  useEffect(() => void import('./ProjectModel').then((m) => setC(() => m.ProjectModelSheet)), []);
  return C ? <C {...props} /> : null;
}

/** Customize → Phone and push, from its chunk the first time it opens (the phone companion plan, Part 1). */
function LazyPush(props: ProfilesProps): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ProfilesProps> | null>(null);
  useEffect(() => void import('./Push').then((m) => setC(() => m.Push)), []);
  return C ? <C {...props} /> : null;
}

/** Customize → Turn on Windows notifications…, from its chunk the first time it opens (the review cards plan, Task 9). */
function LazyWinNotify(props: ProfilesProps): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ProfilesProps> | null>(null);
  useEffect(() => void import('./WinNotify').then((m) => setC(() => m.WinNotify)), []);
  return C ? <C {...props} /> : null;
}

/** Customize → Phone, from its chunk the first time it opens (the phone companion plan, start from phone). */
function LazyPhone(props: ProfilesProps): JSX.Element | null {
  const [C, setC] = useState<ComponentType<ProfilesProps> | null>(null);
  useEffect(() => void import('./Phone').then((m) => setC(() => m.Phone)), []);
  return C ? <C {...props} /> : null;
}

type QuitChunk = typeof import('./Quit');
let quitChunk: QuitChunk | null = null;
/** Quit Kaava… and its one-time note, from their chunk the first time one shows (the Phase 1 plan, "Decided 2026-11-27"). */
function LazyQuit(props: Omit<ProfilesProps, 'anchor'> & { anchor: Rect | null; note?: boolean }): JSX.Element | null {
  const [m, setM] = useState<QuitChunk | null>(() => quitChunk);
  useEffect(() => {
    if (!m) void import('./Quit').then((c) => setM(() => (quitChunk = c)));
  }, []);
  if (!m) return null;
  return props.note ? <m.QuitNote store={props.store} /> : <m.QuitDialog {...props} />;
}

type AskProps = Parameters<typeof import('./Ask').AskDialog>[0];
let askChunk: typeof import('./Ask') | null = null;
/** A question in the page (ui/Ask.tsx, its chunk): one closed unanswered (another popover took its place) is a dismiss. */
function LazyAsk(props: AskProps): JSX.Element | null {
  const [m, setM] = useState(() => askChunk);
  useEffect(() => {
    if (!m) void import('./Ask').then((c) => setM(() => (askChunk = c)));
    return () => props.ask.answer('dismiss', '');
  }, []);
  return m ? <m.AskDialog {...props} /> : null;
}

/**
 * The overlay layer: the toast, and the one open popover. Closing one with Esc (or its close
 * button) gives the keyboard back to the terminal; a click outside leaves focus where it went.
 */
export function Overlays({ store, actions }: Props): JSX.Element {
  const o = store.overlay.value;
  const close = (reason: CloseReason): void => {
    store.overlay.value = null;
    if (reason === 'escape') actions.focusTerminal();
  };
  return (
    <>
      <Toast store={store} actions={actions} />
      {/* The usage toast (QF6), from the chunk that raised it: only while no session's toast is up. */}
      {usageChunk && store.usage.toast.value && !store.status.value.toast && <usageChunk.UsageToast store={store} actions={actions} />}
      <LazyBrief store={store} actions={actions} />
      <LazyBoard store={store} actions={actions} />
      {runsLink.studio.value && <LazyStudio store={store} actions={actions} />}
      {runsLink.team.value && <LazyTeam store={store} actions={actions} />}
      {runsLink.cos.value && <LazyCos store={store} actions={actions} />}
      {walkLink.open.value && <LazyWalk store={store} actions={actions} />}
      {o?.kind === 'queue' && <AttentionQueue store={store} actions={actions} overlay={o} onClose={close} key="queue" />}
      {o?.kind === 'projects' && <Part n="ProjectMenu" store={store} actions={actions} anchor={o.anchor} onClose={close} key="projects" />}
      {o?.kind === 'part' && <Part n={o.part} store={store} actions={actions} anchor={o.anchor} project={o.project} PathBox={PathBox} onClose={close} key={o.part} />}
      {o?.kind === 'new' && <NewSessionMenu store={store} actions={actions} anchor={o.anchor} onClose={close} key="new" />}
      {o?.kind === 'acp' && <AcpPart n="Start" load store={store} actions={actions} anchor={o.anchor} onClose={close} key="acp" />}
      {o?.kind === 'customize' && <CustomizeMenu store={store} actions={actions} anchor={o.anchor} onClose={close} key="customize" />}
      {o?.kind === 'ask' && <LazyAsk ask={o.ask} anchor={o.anchor} onClose={close} key={`ask-${o.n}`} />}
      {o?.kind === 'quit' && <LazyQuit store={store} actions={actions} anchor={o.anchor} onClose={close} key="quit" />}
      {store.quitNote.value && <LazyQuit store={store} actions={actions} anchor={null} onClose={close} note key="quit-note" />}
      {o?.kind === 'profiles' && <LazyProfiles store={store} actions={actions} anchor={o.anchor} onClose={close} key="profiles" />}
      {o?.kind === 'newProject' && <LazyNewProject store={store} actions={actions} onClose={close} key="new-project" />}
      {o?.kind === 'projectModel' &&<LazyProjectModel store={store} actions={actions} anchor={o.anchor} folder={o.folder} onClose={close} key={`model-${o.folder ?? ''}`} />}
      {o?.kind === 'push' && <LazyPush store={store} actions={actions} anchor={o.anchor} onClose={close} key="push" />}
      {o?.kind === 'winNotify' && <LazyWinNotify store={store} actions={actions} anchor={o.anchor} onClose={close} key="win-notify" />}
      {o?.kind === 'phone' && <LazyPhone store={store} actions={actions} anchor={o.anchor} onClose={close} key="phone" />}
      {o?.kind === 'split' && <SplitMenu store={store} actions={actions} anchor={o.anchor} onClose={close} key="split" />}
      {o?.kind === 'pane' && <PaneMenu store={store} actions={actions} anchor={o.anchor} pane={o.pane} onClose={close} key={`pane-${o.pane}`} />}
      {o?.kind === 'tab' && <TabMenu store={store} actions={actions} anchor={o.anchor} session={o.session} onClose={close} key={`tab-${o.session}`} />}
      {o?.kind === 'picker' && <PanePicker store={store} actions={actions} anchor={o.anchor} pane={o.pane} onClose={close} key={`picker-${o.pane}`} />}
      {o?.kind === 'spy' && <LazySpyDetail store={store} anchor={o.anchor} rail={o.rail} session={o.session} child={o.child} onClose={close} key={`spy-${o.session}-${o.child}`} />}
      {o?.kind === 'conversations' && <LazyConversations store={store} actions={actions} anchor={o.anchor} folder={o.folder} from={o.from} onClose={close} key={`conversations-${o.folder}-${o.from ?? ''}`} />}
      {o?.kind === 'session' && <SessionMenu store={store} actions={actions} anchor={o.anchor} session={o.session} onClose={close} key="session" />}
      {o?.kind === 'repo' && <LazyRepoDetail store={store} actions={actions} anchor={o.anchor} onClose={close} key="repo" />}
      {o?.kind === 'usage' && <LazyUsage store={store} actions={actions} anchor={o.anchor} sheet={false} onClose={close} key="usage" />}
      {o?.kind === 'usageSheet' && <LazyUsage store={store} actions={actions} anchor={o.anchor} sheet onClose={close} key="usage-sheet" />}
      {o?.kind === 'pathbox' && (
        <Popover anchor={o.anchor} role="dialog" label="Add a project" class="pathpop" trigger="pathbox" onClose={close} key="pathbox">
          <PathBox
            recent={store.recent.value}
            browse={actions.pickFolder}
            onNew={newProjectLink.on ? () => (close('done'), (store.overlay.value = { kind: 'newProject', anchor: null })) : undefined}
            onOpen={(folder) => {
              close('done');
              actions.openFolder(folder);
            }}
          />
        </Popover>
      )}
    </>
  );
}

export function mountChrome(store: Store, actions: Actions, doc: Document = document): void {
  const props = { store, actions };
  const at = (selector: string, node: JSX.Element): void => {
    const el = doc.querySelector(selector);
    if (el) render(node, el);
  };
  at('#topbar', <TopBar {...props} />);
  at('#sidebar', <Sidebar {...props} />);
  at('#header', <Header {...props} />);
  at(
    '#tab-actions',
    <>
      <PreviewsButton {...props} />
      <SplitButton {...props} />
      <NewSessionButton {...props} />
    </>,
  );
  at('#paneheads', <PaneHeads {...props} />);
  at('#acp-tabs', <AcpPart n="Tabs" {...props} />);
  at('#acp', <AcpPart n="View" {...props} />);
  at('#cos-dock', <CosDockHost {...props} />);
  at('#strip', <TerminalStrip {...props} />);
  at('#statusbar', <StatusBar {...props} />);
  at(
    '#term-empty',
    <>
      <Empty {...props} />
      <ClaudeHint {...props} />
    </>,
  );
  at('#rail', <Rail {...props} />);
  at(
    '#composer',
    <>
      <LazyRunStrip {...props} />
      <LazyComposer {...props} />
    </>,
  );
  at('#overlays', <Overlays {...props} />);
}
