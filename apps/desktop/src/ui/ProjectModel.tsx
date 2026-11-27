// A project's Model and Effort (docs/plans/2026-11-27-agent-adapters-and-profiles.md, "Decided
// 2026-11-27 (the user): per-project model and effort"), one lazy chunk, opened from the project's
// menu or Customize.
// - **For new Claude tabs only.** The model and effort go into a new tab's environment
//   (ANTHROPIC_MODEL, CLAUDE_CODE_EFFORT_LEVEL), over its launch profile's. A running tab keeps
//   what it started with, and this says "applies to new tabs".
// - **An effort pinned or a default.** CLAUDE_CODE_EFFORT_LEVEL pins the tab's effort: /effort
//   can't change it there. A default /effort can still change is Claude's settings key
//   effortLevel only, so that choice asks to write it into the project's
//   .claude/settings.local.json: the supervisor shows the exact change as a diff, and only
//   Approve, with the preview's token, writes it. Never Claude's global settings.
// Its messages are its own: main.ts hands it every control message its own parse doesn't know.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { signal } from '@preact/signals';
import css from './projectModel.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { modelLink, profilesLink, type ProfileMsg } from '../profiles';

export interface ProjectModel {
  project: string;
  model?: string;
  effort?: string;
  profile_sets?: string[];
  settings_win?: string[];
  local_effort?: string;
}
export interface ModelChoice {
  id: string;
  label: string;
}
export interface DiffLine {
  op: string;
  text: string;
}
export type GitIgnore = 'ignored' | 'not_ignored' | 'no_repo' | 'unknown';
export interface SettingPreview {
  token: string;
  project: string;
  file: string;
  key: 'effortLevel';
  value?: string;
  creates?: boolean;
  diff: DiffLine[];
  git: GitIgnore;
  expires_at: number;
}
export interface SettingWrite {
  id: number;
  project: string;
  file: string;
  key: 'effortLevel';
  before?: string;
  after?: string;
  at: number;
}

/** What the supervisor last said. */
export const known = {
  list: signal<ProjectModel[]>([]),
  models: signal<ModelChoice[]>([]),
  efforts: signal<string[]>([]),
  writes: signal<SettingWrite[]>([]),
  preview: signal<SettingPreview | null>(null),
  written: signal<SettingWrite | null>(null),
  refused: signal<string | null>(null),
};

const isObj = (v: unknown): v is Record<string, unknown> => typeof v === 'object' && v !== null && !Array.isArray(v);
const text = (v: unknown): v is string => typeof v === 'string';
const opt = (v: unknown): boolean => v === undefined || text(v);
const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const all = <T,>(v: unknown, ok: (x: unknown) => x is T): v is T[] => Array.isArray(v) && v.every(ok);
const names = (v: unknown): boolean => v === undefined || all(v, text);
const isEntry = (v: unknown): v is ProjectModel => isObj(v) && text(v.project) && opt(v.model) && opt(v.effort) && opt(v.local_effort) && names(v.profile_sets) && names(v.settings_win);
const isChoice = (v: unknown): v is ModelChoice => isObj(v) && text(v.id) && text(v.label);
const isWrite = (v: unknown): v is SettingWrite => isObj(v) && num(v.id) && text(v.project) && text(v.file) && v.key === 'effortLevel' && opt(v.before) && opt(v.after) && num(v.at);
const isLine = (v: unknown): v is DiffLine => isObj(v) && (v.op === '+' || v.op === '-' || v.op === ' ') && text(v.text);
const GIT = ['ignored', 'not_ignored', 'no_repo', 'unknown'];
const isPreview = (v: unknown): v is SettingPreview =>
  isObj(v) && text(v.token) && text(v.project) && text(v.file) && v.key === 'effortLevel' && opt(v.value) && (v.creates === undefined || typeof v.creates === 'boolean') && all(v.diff, isLine) && GIT.includes(v.git as string) && num(v.expires_at);

/** A project-model message, checked whole and taken in (false: not one, or not well formed). */
export function take(raw: string): boolean {
  let m: Record<string, unknown>;
  try {
    m = JSON.parse(raw) as Record<string, unknown>;
  } catch {
    return false;
  }
  if (!isObj(m)) return false;
  switch (m.type) {
    case 'project_models':
      if (!all(m.list, isEntry) || !all(m.models, isChoice) || !all(m.efforts, text) || !all(m.writes, isWrite)) return false;
      known.list.value = m.list;
      known.models.value = m.models;
      known.efforts.value = m.efforts;
      known.writes.value = m.writes;
      return true;
    case 'project_model_refused':
      if (!text(m.reason) || !text(m.message)) return false;
      known.refused.value = m.message;
      return true;
    case 'claude_setting_preview':
      if (!isPreview(m.preview)) return false;
      known.refused.value = null;
      known.preview.value = m.preview;
      return true;
    case 'claude_setting_written':
      if (!isWrite(m.write)) return false;
      known.preview.value = null;
      known.written.value = m.write;
      return true;
    default:
      return false;
  }
}

// Loaded: main.ts hands this chunk the messages its own parse doesn't know.
modelLink.take = take;

/** What git says of the file, in words (nothing when git ignores it or there is no repository). */
export function gitWords(g: GitIgnore): string | null {
  switch (g) {
    case 'not_ignored':
      return 'Git doesn’t ignore this file, so it could be committed. Kaava doesn’t change .gitignore: add .claude/settings.local.json to it yourself.';
    case 'unknown':
      return 'Kaava couldn’t ask git whether it ignores this file.';
    default:
      return null;
  }
}

/** A recorded write in words: `effortLevel: "low" → "high"`. */
export function writeWords(w: Pick<SettingWrite, 'key' | 'before' | 'after'>): string {
  return `${w.key}: ${w.before ?? 'not set'} → ${w.after ?? 'removed'}`;
}

/** Pinned: the effort is in the tab's environment. Default: in the project's Claude settings. */
type How = 'pin' | 'default';
const LOCAL_EFFORTS = ['low', 'medium', 'high', 'xhigh'];
const leaf = (p: string): string => p.split(/[\\/]/).filter(Boolean).pop() ?? p;
const DATE = new Intl.DateTimeFormat(undefined, { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect;
  onClose: (r: CloseReason) => void;
  /** The project's folder (absent: the current project's). */
  folder?: string;
}

export function ProjectModelSheet({ store, anchor, onClose, folder: given }: Props): JSX.Element {
  adoptCss('project-model', css);
  const send = (m: ProfileMsg): void => profilesLink.send?.(m);
  const cur = store.current.value;
  const folder = given ?? (cur !== null ? store.model.get(cur)?.folder : undefined);
  const entry = known.list.value.find((p) => p.project === folder);
  const [model, setModel] = useState<string | null>(null);
  const [effort, setEffort] = useState<string | null>(null);
  const [how, setHow] = useState<How>('pin');
  useEffect(() => {
    known.refused.value = null;
    known.written.value = null;
    known.preview.value = null;
    if (folder) send({ type: 'project_models', project: folder });
  }, [folder]);
  if (!folder) {
    return (
      <Popover anchor={anchor} align="end" role="dialog" label="Model and effort" class="menu pmodel" trigger="customize" onClose={onClose}>
        <div class="menu-note">Open a project first: its model and effort are its own.</div>
      </Popover>
    );
  }
  const m = model ?? entry?.model ?? '';
  const e = effort ?? (how === 'pin' ? entry?.effort : entry?.local_effort) ?? '';
  const choices = known.models.value;
  const custom = m !== '' && !choices.some((c) => c.id === m);
  const preview = known.preview.value;
  const mine = known.writes.value.filter((w) => w.project === folder);
  const save = (): void => {
    known.refused.value = null;
    known.written.value = null;
    // The model, and a pinned effort, go into new tabs' environment; nothing else is touched.
    send({ type: 'project_model_set', project: folder, ...(m ? { model: m } : {}), ...(how === 'pin' && e ? { effort: e } : {}) });
    // A default effort asks first: the exact change to the project's own Claude settings.
    if (how === 'default' && e !== (entry?.local_effort ?? '')) send({ type: 'claude_setting_preview', project: folder, key: 'effortLevel', ...(e ? { value: e } : {}) });
  };
  if (preview && preview.project === folder) {
    const note = gitWords(preview.git);
    return (
      <Popover anchor={anchor} align="end" role="dialog" label="Change this project's Claude settings?" class="menu pmodel" trigger="customize" onClose={onClose}>
        <div class="menu-title">Change this project’s Claude settings?</div>
        <div class="menu-note">
          {preview.creates ? 'Kaava would create ' : 'Kaava would change '}
          <code>{preview.file}</code>
          {preview.creates ? ' with only this in it:' : ', this and nothing else:'}
        </div>
        {preview.diff.length ? (
          <pre class="pm-diff" aria-label="The change" data-diff>
            {preview.diff.map((l, i) => (
              <span key={i} class={l.op === '+' ? 'add' : l.op === '-' ? 'del' : 'ctx'}>
                {`${l.op} ${l.text}\n`}
              </span>
            ))}
          </pre>
        ) : (
          <div class="menu-note">Nothing would change.</div>
        )}
        {note && (
          <div class="menu-note pm-warn" role="note" data-git={preview.git}>
            {note}
          </div>
        )}
        <div class="menu-note">Only this project’s local file, which Claude Code reads for you alone. Never your global Claude settings.</div>
        {known.refused.value && (
          <div class="menu-note pm-warn" role="alert">
            {known.refused.value}
          </div>
        )}
        <div class="pf-row">
          <button type="button" class="btn btn-quiet" disabled={!preview.diff.length} data-autofocus onClick={() => send({ type: 'claude_setting_write', token: preview.token })}>
            Approve and write
          </button>
          <button type="button" class="btn" onClick={() => (known.preview.value = null)}>
            Don’t change it
          </button>
        </div>
      </Popover>
    );
  }
  return (
    <Popover anchor={anchor} align="end" role="dialog" label="Model and effort" class="menu pmodel" trigger="customize" onClose={onClose}>
      <div class="menu-title">Model and effort · {leaf(folder)}</div>
      <div class="menu-note" data-applies>
        Applies to new Claude tabs in this project. Running tabs keep their model and effort.
      </div>
      <label class="pf-row">
        Model
        <select value={custom ? '*' : m} onChange={(ev) => setModel(ev.currentTarget.value === '*' ? 'opus' : ev.currentTarget.value)} data-autofocus>
          <option value="">Claude’s own choice</option>
          {choices.map((c) => (
            <option value={c.id} key={c.id}>
              {c.id} · {c.label}
            </option>
          ))}
          <option value="*">Another model…</option>
        </select>
      </label>
      {custom && (
        <label class="pf-row">
          Name <input value={m} spellcheck={false} aria-label="Model name" onInput={(ev) => setModel(ev.currentTarget.value)} />
        </label>
      )}
      <label class="pf-row">
        Effort
        <select value={e} onChange={(ev) => setEffort(ev.currentTarget.value)}>
          <option value="">Not set</option>
          {(how === 'pin' ? known.efforts.value : LOCAL_EFFORTS).map((x) => (
            <option value={x} key={x}>
              {x}
            </option>
          ))}
        </select>
      </label>
      {how === 'pin' && e && (
        <div class="menu-note" data-fixed>
          Fixed for new tabs; /effort in the tab won’t override it.
        </div>
      )}
      <fieldset class="pm-how">
        <label>
          <input type="radio" name="pm-how" checked={how === 'pin'} onChange={() => (setHow('pin'), setEffort(null))} /> Fixed for new tabs (their environment; /effort in the tab won’t override it)
        </label>
        <label>
          <input type="radio" name="pm-how" checked={how === 'default'} onChange={() => (setHow('default'), setEffort(null))} /> This project’s Claude default (.claude/settings.local.json; /effort can still change it). Kaava asks first.
        </label>
      </fieldset>
      {entry?.local_effort && <div class="menu-note">This project’s Claude settings set effortLevel {entry.local_effort}.</div>}
      {entry?.profile_sets?.length ? <div class="menu-note pm-warn">This project’s launch profile sets {entry.profile_sets.join(', ')}: this replaces it for new tabs.</div> : null}
      {entry?.settings_win?.length ? <div class="menu-note pm-warn">Your Claude settings set {entry.settings_win.join(', ')} in their env block, which wins over this.</div> : null}
      {known.refused.value && (
        <div class="menu-note pm-warn" role="alert">
          {known.refused.value}
        </div>
      )}
      {known.written.value && <div class="menu-note" role="status" data-written>Written: {writeWords(known.written.value)}.</div>}
      <div class="pf-row">
        <button type="button" class="btn btn-quiet" onClick={save}>
          Save
        </button>
      </div>
      {mine.length > 0 && (
        <>
          <div class="menu-sep" />
          <div class="menu-title">Changes Kaava made here</div>
          {mine.map((w) => (
            <div class="menu-note" key={w.id} data-write={w.id}>
              {writeWords(w)} · {DATE.format(new Date(w.at))}
            </div>
          ))}
        </>
      )}
    </Popover>
  );
}
