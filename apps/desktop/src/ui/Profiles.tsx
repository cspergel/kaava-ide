// Customize → Profiles (docs/plans/2026-11-27-agent-adapters-and-profiles.md, Task B4): launch
// profiles, their templates and the key store, one lazy chunk loaded the first time it opens.
// - **A profile changes a tab's environment only** (AP5): what it sets and removes is shown as a
//   diff before it is used ("adds ANTHROPIC_BASE_URL, ANTHROPIC_AUTH_TOKEN (key), removes
//   ANTHROPIC_API_KEY").
// - **A key is write-only** (AP10): typed once into a password field, sent once (`secret_set`), the
//   field cleared at once, and from then on shown as "key set · 26 Nov". No message brings a value
//   back, so nothing here can show one.
// - **Shell tabs may use profiles** (Q9): a profile with a key asks once, "this shell and everything
//   it runs can read the key".
// - **The user's Claude settings** (Q13 of the plan): a variable they set in their `env` block wins
//   over the profile; the supervisor reads the names only, and this says so.
// - **Shell profiles** (FEATURE_SHELL_COMMAND, approved 2026-11-29): a profile for any tab may also
//   run its own program (cmd, WSL, Git Bash, ssh) with its arguments, one per line (each sent as
//   one: nothing is split or joined), in its own folder, with an icon and a colour. "Shells on this
//   PC" lists what the supervisor suggests from Windows Terminal's settings (read only) and the
//   shells installed; a click starts one or saves it as a profile. Only with a supervisor that lists
//   the feature: an older one would start PowerShell instead.
// Its messages are its own: main.ts hands it every control message its own parse doesn't know.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { signal } from '@preact/signals';
import css from './profiles.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { profilesLink, type ProfileMsg } from '../profiles';
import type { ShellCommand } from '../protocol';

export interface ProfileVar {
  name: string;
  value?: string;
  secret_id?: number;
}
/** A shell profile's own part (crates/kaava-ipc/src/shell.rs, `ShellSpec`). */
export interface ShellSpec {
  command: ShellCommand;
  cwd?: string;
  icon?: string;
  color?: string;
}
export interface Profile {
  id: string;
  name: string;
  agent: string;
  set: ProfileVar[];
  unset: string[];
  used_by?: number;
  overridden?: string[];
  shell?: ShellSpec;
}
/** A shell profile the supervisor suggests (`ShellSuggestion`). */
export interface Suggestion extends ShellSpec {
  name: string;
  source: string;
}
export interface SecretInfo {
  id: number;
  name: string;
  set_at: number;
  used_at?: number;
}
export interface TemplateVar {
  name: string;
  value?: string;
  edit?: boolean;
  secret?: boolean;
  folder?: boolean;
}
export interface Template {
  id: string;
  name: string;
  agent: string;
  doc: string;
  set: TemplateVar[];
  unset: string[];
  notes: string;
  config?: { file: string; text: string };
  waits?: string;
}

/** What the supervisor last said. */
export const known = {
  profiles: signal<Profile[]>([]),
  defaults: signal<Array<{ project: string; profile_id: string }>>([]),
  secrets: signal<SecretInfo[]>([]),
  templates: signal<Template[]>([]),
  /** The last refusal's words. */
  refused: signal<string | null>(null),
  /** The id of the profile last saved. */
  saved: signal<string | null>(null),
  /** The key last set: the editor puts its id on the variable that asked for it. */
  secret: signal<SecretInfo | null>(null),
  /** The shells the supervisor suggests (FEATURE_SHELL_COMMAND). */
  suggestions: signal<Suggestion[]>([]),
};

type Obj = Record<string, unknown>;
const isObj = (v: unknown): v is Obj => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === 'string';
const optText = (v: unknown): boolean => v === undefined || text(v);
const id = (v: unknown): v is number => Number.isSafeInteger(v) && (v as number) >= 0;
const all = <T,>(v: unknown, f: (x: unknown) => boolean): v is T[] => Array.isArray(v) && v.every(f);
const isVar = (v: unknown): boolean => isObj(v) && text(v.name) && optText(v.value) && (v.secret_id === undefined || id(v.secret_id));
const isCommand = (v: unknown): boolean => isObj(v) && text(v.exe) && all(v.args, text);
const isSpec = (v: unknown): boolean => isObj(v) && isCommand(v.command) && optText(v.cwd) && optText(v.icon) && optText(v.color);
const isProfile = (v: unknown): boolean =>
  isObj(v) && text(v.id) && text(v.name) && text(v.agent) && all(v.set, isVar) && all(v.unset, text) && (v.used_by === undefined || id(v.used_by)) && (v.overridden === undefined || all(v.overridden, text)) &&
  (v.shell === undefined || isSpec(v.shell));
const isSecret = (v: unknown): boolean => isObj(v) && id(v.id) && text(v.name) && id(v.set_at) && (v.used_at === undefined || id(v.used_at));
const isTemplate = (v: unknown): boolean =>
  isObj(v) && text(v.id) && text(v.name) && text(v.agent) && text(v.doc) && text(v.notes) && all(v.set, (x) => isObj(x) && text(x.name) && optText(x.value)) && all(v.unset, text) &&
  optText(v.waits) && (v.config === undefined || (isObj(v.config) && text(v.config.file) && text(v.config.text)));

/** A profiles message, checked whole and taken in (false: not one, or not well formed). */
export function take(raw: string): boolean {
  let m: ProfileMsg;
  try {
    m = JSON.parse(raw) as ProfileMsg;
  } catch {
    return false;
  }
  if (!isObj(m)) return false;
  switch (m.type) {
    case 'profiles':
      if (!all(m.profiles, isProfile) || !all(m.secrets, isSecret) || !all(m.project_defaults, (d) => isObj(d) && text(d.project) && text(d.profile_id))) return false;
      known.profiles.value = m.profiles as Profile[];
      known.secrets.value = m.secrets as SecretInfo[];
      known.defaults.value = m.project_defaults as Array<{ project: string; profile_id: string }>;
      return true;
    case 'profile_saved':
      if (!text(m.id)) return false;
      known.saved.value = m.id;
      known.refused.value = null;
      return true;
    case 'profile_refused':
      if (!text(m.message) || !text(m.reason)) return false;
      known.refused.value = m.message;
      return true;
    case 'secret_saved':
      if (!isSecret(m.secret)) return false;
      known.secret.value = m.secret as SecretInfo;
      return true;
    case 'profile_templates':
      if (!all(m.templates, isTemplate)) return false;
      known.templates.value = m.templates as Template[];
      return true;
    case 'profile_folder_made':
      return text(m.profile_id) && text(m.path);
    case 'shell_suggestions':
      if (!all(m.list, (s) => isSpec(s) && isObj(s) && text(s.name) && text(s.source))) return false;
      known.suggestions.value = m.list as Suggestion[];
      return true;
    default:
      return false;
  }
}

// Loaded: main.ts hands this chunk the messages its own parse doesn't know.
profilesLink.take = take;

/** AP6's diff: what a profile adds and removes, keys marked, never a value. */
export function diffWords(p: Pick<Profile, 'set' | 'unset'>): string {
  const adds = p.set.map((v) => (v.secret_id !== undefined || v.value === undefined ? `${v.name} (key)` : v.name));
  const parts = [adds.length ? `adds ${adds.join(', ')}` : '', p.unset.length ? `removes ${p.unset.join(', ')}` : ''].filter(Boolean);
  return parts.length ? parts.join('; ') : 'adds nothing';
}

const DAY = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short' });
/** A key field's words: whether it is set, and when. Never its value: there is none to show. */
export function keyWords(s: SecretInfo | undefined): string {
  return s ? `key set · ${DAY.format(new Date(s.set_at))}` : 'no key yet';
}

const AGENTS: Record<string, string> = { claude: 'Claude Code', codex: 'Codex CLI', qwen: 'Qwen Code', opencode: 'OpenCode', shell: 'Any tab' };
const NEW: Profile = { id: '', name: '', agent: 'claude', set: [], unset: [] };
/** The shell warning (Q9), asked once per browser profile. */
const WARNED = 'kaava.profiles.shellKey';

function warnedShell(): boolean {
  try {
    return !!localStorage.getItem(WARNED);
  } catch {
    return false; // a private window: ask every time
  }
}
/** Its yes, kept: not asked again. */
function keepWarned(): void {
  try {
    localStorage.setItem(WARNED, '1');
  } catch {
    /* not kept */
  }
}

/** A command as words to read (never sent): the program, then each argument, quoted when it has a space or is empty. */
export function commandWords(c: ShellCommand): string {
  const q = (a: string): string => (a === '' || /[\s"]/.test(a) ? `"${a.replace(/"/g, '\\"')}"` : a);
  return [c.exe, ...c.args].map(q).join(' ');
}

/** A suggestion made a shell profile draft: its command, folder, icon and colour; no variables. */
export function fromSuggestion(s: Suggestion): Profile {
  const { name, command, cwd, icon, color } = s;
  return { id: '', name, agent: 'shell', set: [], unset: [], shell: { command: { exe: command.exe, args: [...command.args] }, ...(cwd ? { cwd } : {}), ...(icon ? { icon } : {}), ...(color ? { color } : {}) } };
}

/**
 * A draft's shell part as saved: none without a program; the arguments' lines each one argument
 * (blank lines dropped: nothing else is split, trimmed or joined); empty fields left out.
 */
export function shellToSave(s: ShellSpec | undefined): ShellSpec | undefined {
  if (!s || !s.command.exe.trim()) return undefined;
  const opt = (k: 'cwd' | 'icon' | 'color'): Partial<ShellSpec> => (s[k]?.trim() ? { [k]: s[k]!.trim() } : {});
  return { command: { exe: s.command.exe.trim(), args: s.command.args.filter((a) => a !== '') }, ...opt('cwd'), ...opt('icon'), ...opt('color') };
}

/** A template made a profile draft: its documented values, its keys still to set. */
export function fromTemplate(t: Template): Profile {
  return { id: '', name: t.name, agent: t.agent, set: t.set.map((v) => (v.secret ? { name: v.name } : { name: v.name, value: v.value ?? '' })), unset: [...t.unset] };
}

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect;
  onClose: (r: CloseReason) => void;
}

export function Profiles({ store, actions, anchor, onClose }: Props): JSX.Element {
  adoptCss('profiles', css);
  const send = (m: ProfileMsg): void => profilesLink.send?.(m);
  const [draft, setDraft] = useState<Profile | null>(null);
  const [template, setTemplate] = useState<Template | null>(null);
  const [keys, setKeys] = useState<Record<number, string>>({});
  const [asking, setAsking] = useState<number | null>(null);
  // The shell warning, asked here in the sheet (never window.confirm, which blocks the page): the profile it would start.
  const [warn, setWarn] = useState<Profile | null>(null);
  useEffect(() => {
    send({ type: 'profiles' });
    send({ type: 'profile_templates' });
    if (profilesLink.shell) send({ type: 'shell_suggestions' });
  }, []);
  // The key just set goes on the variable that asked for it.
  const secret = known.secret.value;
  useEffect(() => {
    if (!secret || asking === null || !draft) return;
    setDraft({ ...draft, set: draft.set.map((v, i) => (i === asking ? { name: v.name, secret_id: secret.id } : v)) });
    setAsking(null);
    known.secret.value = null;
  }, [secret]);
  const project = store.current.value;
  const folder = project !== null ? store.model.get(project)?.folder : undefined;
  const def = known.defaults.value.find((d) => d.project === folder)?.profile_id;
  const secrets = known.secrets.value;
  const start = (p: Profile | null, program: 'claude' | 'shell', asked = false): void => {
    if (!asked && program === 'shell' && p?.set.some((v) => v.secret_id !== undefined) && !warnedShell()) return setWarn(p);
    onClose('done');
    // A shell profile's own program, in its own folder (else the project's), only with the feature.
    const shell = program === 'shell' && profilesLink.shell ? p?.shell : undefined;
    if (shell?.command.exe) actions.spawn('shell', false, shell.cwd || undefined, p ? p.id : 'default', { exe: shell.command.exe, args: [...shell.command.args] });
    else actions.spawn(program, false, undefined, p ? p.id : 'default');
  };
  const setShell = (s: Partial<ShellSpec>): void => {
    if (!draft) return;
    const base: ShellSpec = draft.shell ?? { command: { exe: '', args: [] } };
    setDraft({ ...draft, shell: { ...base, ...s } });
  };
  if (warn) {
    // Esc is its Cancel (back to the list); the start runs on OK alone.
    return (
      <Popover key="shell-warning" anchor={anchor} align="end" role="dialog" label="Start the shell" class="menu profiles" trigger="customize" trap onClose={(r) => (r === 'escape' ? setWarn(null) : onClose(r))}>
        <div class="menu-note" tabIndex={-1} data-autofocus data-shell-warning>
          This shell and everything it runs can read the profile’s key. Start it?
        </div>
        <div class="pf-row">
          <button type="button" class="btn btn-quiet" onClick={() => (keepWarned(), start(warn, 'shell', true))}>
            OK
          </button>
          <button type="button" class="btn btn-ghost" onClick={() => setWarn(null)}>
            Cancel
          </button>
        </div>
      </Popover>
    );
  }
  if (draft) {
    const setVar = (i: number, v: ProfileVar | null): void => setDraft({ ...draft, set: v ? draft.set.map((x, j) => (j === i ? v : x)) : draft.set.filter((_, j) => j !== i) });
    return (
      <Popover anchor={anchor} align="end" role="dialog" label="Edit profile" class="menu profiles" trigger="customize" onClose={onClose}>
        <div class="menu-title">{draft.id ? 'Edit profile' : 'New profile'}</div>
        <label class="pf-row">
          Name <input value={draft.name} onInput={(e) => setDraft({ ...draft, name: e.currentTarget.value })} data-autofocus />
        </label>
        <label class="pf-row">
          For
          <select value={draft.agent} onChange={(e) => setDraft({ ...draft, agent: e.currentTarget.value })}>
            {Object.entries(AGENTS).map(([k, l]) => (
              <option value={k} key={k}>
                {l}
              </option>
            ))}
          </select>
        </label>
        {draft.agent === 'shell' && profilesLink.shell && (
          <div class="pf-shell" data-shell>
            <label class="pf-row">
              Program <input value={draft.shell?.command.exe ?? ''} placeholder="cmd.exe, wsl, C:\…\bash.exe" aria-label="Program" onInput={(e) => setShell({ command: { exe: e.currentTarget.value, args: draft.shell?.command.args ?? [] } })} />
            </label>
            <label class="pf-row">
              Arguments
              <textarea
                rows={3}
                aria-label="Arguments, one per line"
                placeholder="one per line"
                value={(draft.shell?.command.args ?? []).join('\n')}
                onInput={(e) => setShell({ command: { exe: draft.shell?.command.exe ?? '', args: e.currentTarget.value.split(/\r?\n/) } })}
              />
            </label>
            <label class="pf-row">
              Starting folder <input value={draft.shell?.cwd ?? ''} aria-label="Starting folder" placeholder="the project's" onInput={(e) => setShell({ cwd: e.currentTarget.value })} />
            </label>
            <label class="pf-row">
              Icon <input value={draft.shell?.icon ?? ''} aria-label="Icon" maxLength={8} onInput={(e) => setShell({ icon: e.currentTarget.value })} />
              Colour <input value={draft.shell?.color ?? ''} aria-label="Colour" placeholder="#rrggbb" maxLength={7} onInput={(e) => setShell({ color: e.currentTarget.value })} />
            </label>
            {draft.shell?.command.exe.trim() ? (
              <div class="menu-note" data-command>
                runs {commandWords(shellToSave(draft.shell)!.command)}
              </div>
            ) : (
              <div class="menu-note">No program: its tabs start PowerShell.</div>
            )}
          </div>
        )}
        {draft.set.map((v, i) => (
          <div class="pf-var" key={i} data-var={v.name}>
            <input class="pf-name" value={v.name} aria-label="Variable" onInput={(e) => setVar(i, { ...v, name: e.currentTarget.value })} />
            {v.value !== undefined ? (
              <input value={v.value} aria-label={`${v.name} value`} onInput={(e) => setVar(i, { name: v.name, value: e.currentTarget.value })} />
            ) : (
              <span class="pf-key">
                <span class="hint" data-key-state>
                  {keyWords(secrets.find((s) => s.id === v.secret_id))}
                </span>
                <input
                  type="password"
                  autocomplete="off"
                  aria-label={`${v.name} key`}
                  placeholder="Paste the key"
                  value={keys[i] ?? ''}
                  onInput={(e) => setKeys({ ...keys, [i]: e.currentTarget.value })}
                />
                <button
                  type="button"
                  class="btn"
                  disabled={!keys[i]}
                  onClick={() => {
                    send({ type: 'secret_set', name: `${draft.name || 'Profile'} · ${v.name}`, value: keys[i] });
                    // Sent once, then gone from here: the field never holds it again.
                    setKeys({ ...keys, [i]: '' });
                    setAsking(i);
                  }}
                >
                  {v.secret_id === undefined ? 'Set key' : 'Set again'}
                </button>
              </span>
            )}
            <button type="button" class="icon-btn" aria-label={`Remove ${v.name}`} onClick={() => setVar(i, null)}>
              ×
            </button>
          </div>
        ))}
        <div class="pf-row">
          <button type="button" class="btn" onClick={() => setDraft({ ...draft, set: [...draft.set, { name: '', value: '' }] })}>
            Add a variable
          </button>
          <button type="button" class="btn" onClick={() => setDraft({ ...draft, set: [...draft.set, { name: '' }] })}>
            Add a key
          </button>
          <button type="button" class="btn" onClick={() => setDraft({ ...draft, unset: [...draft.unset, ''] })}>
            Remove a variable
          </button>
        </div>
        {draft.unset.map((n, i) => (
          <div class="pf-var" key={`u${i}`}>
            <span class="hint">removes</span>
            <input value={n} aria-label="Variable removed" onInput={(e) => setDraft({ ...draft, unset: draft.unset.map((x, j) => (j === i ? e.currentTarget.value : x)) })} />
          </div>
        ))}
        <div class="menu-note" data-diff>
          {diffWords(draft)}
        </div>
        {template?.config && (
          <div class="pf-config">
            <div class="menu-note">
              {template.config.file} for this profile's own folder. Copy it, or let Kaava make the folder and write exactly this (never your own agent folder):
            </div>
            <pre>{template.config.text}</pre>
            <button type="button" class="btn" onClick={() => void navigator.clipboard?.writeText(template.config!.text)}>
              Copy
            </button>
            {draft.id && (
              <button type="button" class="btn" onClick={() => send({ type: 'profile_folder', profile_id: draft.id, template_id: template.id })}>
                Make the folder
              </button>
            )}
          </div>
        )}
        {template && <div class="menu-note">{template.notes}</div>}
        {known.refused.value && (
          <div class="menu-note pf-refused" role="alert">
            {known.refused.value}
          </div>
        )}
        <div class="pf-row">
          <button
            type="button"
            class="btn btn-quiet"
            onClick={() => {
              known.refused.value = null;
              const shell = draft.agent === 'shell' ? shellToSave(draft.shell) : undefined;
              send({ type: 'profile_save', profile: { id: draft.id, name: draft.name, agent: draft.agent, set: draft.set, unset: draft.unset.filter(Boolean), ...(shell ? { shell } : {}) } });
              setDraft(null);
            }}
          >
            Save
          </button>
          <button type="button" class="btn" onClick={() => setDraft(null)}>
            Back
          </button>
          {draft.id && (
            <button type="button" class="btn" onClick={() => (send({ type: 'profile_delete', id: draft.id }), setDraft(null))}>
              Delete
            </button>
          )}
        </div>
      </Popover>
    );
  }
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Profiles" class="menu profiles" trigger="customize" onClose={onClose}>
      <div class="menu-title">Profiles</div>
      <div class="pf-item">
        <span class="lbl">Your environment</span>
        <span class="hint">{def ? 'adds nothing' : 'default · adds nothing'}</span>
      </div>
      {known.profiles.value.map((p) => (
        <div class="pf-item" key={p.id} data-profile={p.name} style={p.shell?.color ? { borderInlineStart: `3px solid ${p.shell.color}` } : undefined}>
          <span class="lbl">
            {p.shell?.icon ? `${p.shell.icon} ` : ''}
            {p.name}
          </span>
          <span class="hint">
            {AGENTS[p.agent] ?? p.agent}
            {p.shell ? ` · runs ${commandWords(p.shell.command)}` : ''} · {diffWords(p)}
            {p.used_by ? ` · used by ${p.used_by} tab${p.used_by === 1 ? '' : 's'}` : ''}
          </span>
          {p.overridden?.length ? (
            <span class="menu-note pf-refused">Your Claude settings set {p.overridden.join(', ')}, which wins over this profile.</span>
          ) : null}
          <span class="pf-row">
            <button type="button" class="btn" onClick={() => start(p, p.agent === 'shell' ? 'shell' : 'claude')}>
              New tab
            </button>
            <button type="button" class="btn" onClick={() => (setTemplate(null), setDraft(p))}>
              Edit
            </button>
            {folder && (
              <button type="button" class="btn" aria-pressed={def === p.id} onClick={() => send({ type: 'project_profile', project: folder, ...(def === p.id ? {} : { profile_id: p.id }) })}>
                {def === p.id ? 'This project’s default' : 'Default here'}
              </button>
            )}
          </span>
        </div>
      ))}
      {profilesLink.shell && known.suggestions.value.length > 0 && (
        <>
          <div class="menu-sep" />
          <div class="menu-title">Shells on this PC</div>
          {known.suggestions.value.map((s, i) => (
            <div class="pf-item" key={`s${i}`} data-suggestion={s.name}>
              <span class="lbl">
                {s.icon ? `${s.icon} ` : ''}
                {s.name}
              </span>
              <span class="hint">
                {s.source === 'windows_terminal' ? 'Windows Terminal' : 'installed'} · {commandWords(s.command)}
              </span>
              <span class="pf-row">
                <button type="button" class="btn" onClick={() => (onClose('done'), actions.spawn('shell', false, s.cwd || undefined, 'default', { exe: s.command.exe, args: [...s.command.args] }))}>
                  New tab
                </button>
                <button type="button" class="btn" onClick={() => (setTemplate(null), setDraft(fromSuggestion(s)))}>
                  Save as profile
                </button>
              </span>
            </div>
          ))}
        </>
      )}
      <div class="menu-sep" />
      <div class="menu-title">New from template</div>
      {known.templates.value.map((t) => (
        <button type="button" class="menu-row" key={t.id} data-template={t.id} onClick={() => (setTemplate(t), setDraft(fromTemplate(t)))}>
          <span class="lbl">{t.name}</span>
          <span class="hint">{t.waits ? `waits for ${t.waits}` : AGENTS[t.agent]}</span>
        </button>
      ))}
      <button type="button" class="menu-row" onClick={() => (setTemplate(null), setDraft({ ...NEW, set: [] }))}>
        <span class="lbl">Empty profile</span>
      </button>
      <div class="menu-note">Keys are kept encrypted for your Windows sign-in and never shown again. A program you run can read the environment of a tab that has one.</div>
    </Popover>
  );
}
