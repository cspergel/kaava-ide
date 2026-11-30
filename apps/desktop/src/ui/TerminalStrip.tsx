// The terminal panel's title strip (DESIGN §3): gold "Project — session title" (the title the
// session's program set, else the supervisor's "S01 · Claude"), the program's name, and ⋯ (Kill
// session, Close tab). Also the tab row's + menu (a new session in the current project). The
// panel's gold frame is CSS (`:focus-within`): a repaint on a focus change, nothing at idle.
import type { JSX } from 'preact';
import { useComputed } from '@preact/signals';
import { capsOf, launchers, programLabel } from '../state/agents';
import type { Actions, Rect, Store } from '../state/store';
import { Icon } from './icons';
import { projectName } from './names';
import { Popover, rectOf, type CloseReason } from './Popover';
import { Part } from '../binders/lazy';
import { ModelChip } from './ModelChip';
import { profilesLink } from '../profiles';
import { acpLink } from './acp/lazy';

interface Props {
  store: Store;
  actions: Actions;
}

/**
 * "Project — title": the title the program set (the store's title signal for the session), else
 * the published one, else the supervisor's. Bound to the strip's one text node, so a title whose
 * spinner glyph turns changes that text node only: the strip itself does not render again.
 */
function stripTitle(store: Store): string {
  const project = store.current.value;
  const id = store.shown.value;
  const name = project === null ? 'Kaava' : projectName(store, project);
  const title = id === null ? null : (store.titleOf(id).value ?? store.status.value.sessions.get(id)?.title ?? store.sessions.value.find((s) => s.id === id)?.title ?? null);
  return title ? `${name} — ${title}` : name;
}

/** "Saved 21:07" today, else "Saved Nov 24, 21:07": the user's own date and time format. */
export function savedLabel(at: number, now = Date.now()): string {
  const d = new Date(at);
  const time = d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' });
  if (d.toDateString() === new Date(now).toDateString()) return time;
  return `${d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })}, ${time}`;
}

export function TerminalStrip({ store, actions }: Props): JSX.Element {
  const id = store.shown.value;
  const facts = store.sessions.value.find((s) => s.id === id);
  const text = useComputed(() => stripTitle(store));
  const open = store.overlay.value?.kind === 'session';
  return (
    <>
      <span class="title">
        <Icon name="terminal" />
        <span class="tt">{text}</span>
      </span>
      {facts && <span class="role">{programLabel(facts.program)}</span>}
      {/* A Claude tab: its project's model and effort for new tabs (the picker says running tabs keep theirs). */}
      {facts?.program === 'claude' && <ModelChip store={store} folder={facts.folder ?? (store.current.value !== null ? store.model.get(store.current.value)?.folder : null)} at="strip" />}
      {/* An ended agent tab: Resume by its id (any adapter that links; Codex too), its brief only where its transcript is read.
          Not linked, a Claude tab: Choose conversation… opens Kaava's own picker of its folder's conversations. */}
      {facts && capsOf(facts.program)?.link && !facts.alive && (
        <button type="button" class="btn btn-quiet resume" data-opens="conversations" onClick={(e) => actions.resume(facts.id, facts.link !== 'linked', rectOf(e.currentTarget))}>
          {facts.link === 'linked' ? 'Resume' : 'Choose conversation…'}
        </button>
      )}
      {/* A tab a Resume reused keeps the old session's last screen and brief under Brief (D9 as changed 2026-11-27). */}
      {facts && capsOf(facts.program)?.transcript && (!facts.alive || facts.before) && (
        <button type="button" class="btn btn-ghost brief-open" title={facts.alive ? 'Before this Resume: its last screen and brief' : undefined} onClick={() => actions.openBrief(facts.id)}>
          Brief
        </button>
      )}
      {facts?.savedAt !== undefined && <span class="role saved">Saved {savedLabel(facts.savedAt)}</span>}
      {/* The composer (the controller plan, M1.3): summoned only; while open it owns input. */}
      {store.composer.open.value ? (
        <span class="role" role="status">
          Typing goes to the team · Esc returns here
        </span>
      ) : (
        store.composer.ready.value && (
          <button type="button" class="btn btn-ghost message-team" title="Message team (Ctrl+Shift+Enter)" onClick={() => store.composer.summon()}>
            Message team
          </button>
        )
      )}
      {facts && (
        <button
          type="button"
          class="icon-btn more"
          data-opens="session"
          aria-label={`${facts.title}: session actions`}
          aria-haspopup="menu"
          aria-expanded={open}
          onClick={(e) => (store.overlay.value = open ? null : { kind: 'session', anchor: rectOf(e.currentTarget), session: facts.id })}
        >
          <Icon name="more" />
        </button>
      )}
    </>
  );
}

/** ⋯ on the strip: Kill session (a live one; the user's own act raises no alert) and Close tab. */
export function SessionMenu({ store, actions, anchor, session, onClose }: Props & { anchor: Rect; session: number; onClose: (r: CloseReason) => void }): JSX.Element {
  const facts = store.sessions.value.find((s) => s.id === session);
  const pick = (act: () => void): void => {
    onClose('escape');
    act();
  };
  return (
    <Popover anchor={anchor} align="end" role="menu" label="Session actions" class="menu" trigger="session" onClose={onClose}>
      {facts?.alive && (
        <button type="button" role="menuitem" class="menu-row" onClick={() => pick(() => actions.kill(session))}>
          <span class="lbl">Kill session</span>
        </button>
      )}
      <button type="button" role="menuitem" class="menu-row" onClick={() => pick(() => actions.close(session))}>
        <span class="lbl">Close tab</span>
        {facts?.alive && <span class="hint">kills it</span>}
      </button>
      {store.restoreMode.value !== null && facts && (
        <>
          <div class="menu-sep" />
          <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={!facts.saveScreen} onClick={() => pick(() => actions.setSaveScreen(session, !facts.saveScreen))}>
            <span class="lbl">Don’t save this tab’s screen</span>
          </button>
          <button type="button" role="menuitem" class="menu-row" onClick={() => pick(() => actions.clearSaved(session))}>
            <span class="lbl">Clear this tab’s saved screen</span>
          </button>
        </>
      )}
      {/* Project binders: Move to project ▸ (PB3 rule 1). */}
      {store.binders.value && <Part n="MoveTo" store={store} session={session} onClose={onClose} />}
    </Popover>
  );
}

/** The tab row's +: a new session in the current project's folder. */
export function NewSessionButton({ store }: Props): JSX.Element {
  const open = store.overlay.value?.kind === 'new';
  return (
    <button
      type="button"
      class="icon-btn"
      id="new-session"
      data-opens="new"
      aria-label="New session"
      title="New session"
      aria-haspopup="menu"
      aria-expanded={open}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'new', anchor: rectOf(e.currentTarget) })}
    >
      <Icon name="plus" />
    </button>
  );
}

export function NewSessionMenu({ store, actions, anchor, onClose }: Props & { anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const project = store.current.value;
  return (
    <Popover anchor={anchor} align="end" role="menu" label="New session" class="menu" trigger="new" onClose={onClose}>
      {launchers().map((l) => (
        <button
          type="button"
          role="menuitem"
          class="menu-row"
          key={l.program}
          onClick={() => {
            onClose('done');
            actions.spawn(l.program);
          }}
        >
          <Icon name={l.program === 'shell' ? 'terminal' : 'plus'} />
          <span class="lbl">{l.label}</span>
          {project !== null && <span class="hint">in {projectName(store, project)}</span>}
        </button>
      ))}
      {/* Claude Code in its own worktree of the project's repository (`claude --worktree`). */}
      {store.isolation.value && project !== null && store.model.get(project)?.folder && (
        <button
          type="button"
          role="menuitem"
          class="menu-row"
          onClick={() => {
            onClose('done');
            actions.spawn('claude', true);
          }}
        >
          <Icon name="branch" />
          <span class="lbl">New isolated session</span>
          <span class="hint">own copy</span>
        </button>
      )}
      {/* Shell profiles (cmd, WSL, Git Bash, ssh) and launch profiles: their own lazy sheet, where a click starts one. */}
      {profilesLink.on && profilesLink.shell && (
        <button type="button" role="menuitem" class="menu-row" data-opens="profiles" onClick={() => (store.overlay.value = { kind: 'profiles', anchor })}>
          <Icon name="terminal" />
          <span class="lbl">From a profile…</span>
          <span class="hint">cmd, WSL, Git Bash</span>
        </button>
      )}
      {/* ACP agents (the ACP plan, Task X6): their own lazy menu, where a click starts one. */}
      {acpLink.on && project !== null && (
        <button type="button" role="menuitem" class="menu-row" data-opens="acp" onClick={() => (store.overlay.value = { kind: 'acp', anchor })}>
          <Icon name="plus" />
          <span class="lbl">New ACP session…</span>
          <span class="hint">OpenCode, Gemini CLI…</span>
        </button>
      )}
      {/* A project binder's other folders (PB11): New Claude tab in ▸, New terminal in ▸. */}
      {store.binders.value?.folders.has(project!) && <Part n="RootSpawns" store={store} actions={actions} onClose={onClose} />}
    </Popover>
  );
}
