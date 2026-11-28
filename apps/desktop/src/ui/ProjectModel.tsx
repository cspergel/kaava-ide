// A project's Model and Effort (docs/plans/2026-11-27-agent-adapters-and-profiles.md, "Decided
// 2026-11-27 (the user): per-project model and effort" and "… model and effort, easy to change"):
// one lazy chunk, a compact picker opened from the project's chip (its sidebar row, a Claude tab's
// strip: ui/ModelChip.tsx), its menu or Customize.
// - **For new Claude tabs only.** The model and a fixed effort go into a new tab's environment
//   (ANTHROPIC_MODEL, CLAUDE_CODE_EFFORT_LEVEL), over its launch profile's, as soon as they are
//   picked. A running tab keeps what it started with, and this says "applies to new tabs".
// - **The effort: Fixed, Adjustable or Unset.** Fixed is CLAUDE_CODE_EFFORT_LEVEL: no file, no
//   approval, and /effort can't change it in the tab. Adjustable is Claude's settings key
//   effortLevel in the project's .claude/settings.local.json, which /effort can still change: the
//   supervisor's exact `-`/`+` lines show right under the picker, and only Approve, with the
//   preview's token, writes them. Unset is neither. Never Claude's global settings.
// - **Undo last change** is a preview and Approve too: the file back to exactly its bytes from
//   before (the supervisor's record keeps them), refused if it changed since.
// Its messages are its own: main.ts hands it every control message its own parse doesn't know.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import { signal } from '@preact/signals';
import css from './projectModel.css?inline';
import { adoptCss } from './adopt-css';
import { Popover, type CloseReason } from './Popover';
import type { Actions, Rect, Store } from '../state/store';
import { modelLink, profilesLink, setLabels, type ProfileMsg } from '../profiles';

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
  /** It undoes the write with this id. */
  undo?: number;
  /** The file would be deleted (the undo of the write that created it). */
  removes?: boolean;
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
  /** The last change to its file, and its record keeps what an undo needs. */
  undoable?: boolean;
  /** It undid the write with this id. */
  undoes?: number;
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
const optNum = (v: unknown): boolean => v === undefined || num(v);
const optBool = (v: unknown): boolean => v === undefined || typeof v === 'boolean';
const all = <T,>(v: unknown, ok: (x: unknown) => x is T): v is T[] => Array.isArray(v) && v.every(ok);
const names = (v: unknown): boolean => v === undefined || all(v, text);
const isEntry = (v: unknown): v is ProjectModel => isObj(v) && text(v.project) && opt(v.model) && opt(v.effort) && opt(v.local_effort) && names(v.profile_sets) && names(v.settings_win);
const isChoice = (v: unknown): v is ModelChoice => isObj(v) && text(v.id) && text(v.label);
const isWrite = (v: unknown): v is SettingWrite =>
  isObj(v) && num(v.id) && text(v.project) && text(v.file) && v.key === 'effortLevel' && opt(v.before) && opt(v.after) && num(v.at) && optBool(v.undoable) && optNum(v.undoes);
const isLine = (v: unknown): v is DiffLine => isObj(v) && (v.op === '+' || v.op === '-' || v.op === ' ') && text(v.text);
const GIT = ['ignored', 'not_ignored', 'no_repo', 'unknown'];
const isPreview = (v: unknown): v is SettingPreview =>
  isObj(v) &&
  text(v.token) &&
  text(v.project) &&
  text(v.file) &&
  v.key === 'effortLevel' &&
  opt(v.value) &&
  optBool(v.creates) &&
  optNum(v.undo) &&
  optBool(v.removes) &&
  all(v.diff, isLine) &&
  GIT.includes(v.git as string) &&
  num(v.expires_at);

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
      setLabels(m.list); // the chips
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

/** What the approval says it would do to the file. */
function changeWords(p: SettingPreview): string {
  if (p.undo !== undefined) return p.removes ? 'Undo: Kaava would delete the file it created, ' : 'Undo: Kaava would put back exactly what was in ';
  return p.creates ? 'Kaava would create ' : 'Kaava would change ';
}

/** How the effort is set: Fixed (the tab's environment), Adjustable (the project's Claude settings, approved) or Unset. */
export type How = 'fixed' | 'adjustable' | 'unset';
const HOWS: Array<[How, string]> = [
  ['fixed', 'Fixed'],
  ['adjustable', 'Adjustable'],
  ['unset', 'Unset'],
];
const LOCAL_EFFORTS = ['low', 'medium', 'high', 'xhigh'];
const leaf = (p: string): string => p.split(/[\\/]/).filter(Boolean).pop() ?? p;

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
  const [picked, setHow] = useState<How | null>(null);
  /** "Another model…": a name is being typed (sent with Use). */
  const [typing, setTyping] = useState(false);
  useEffect(() => {
    known.refused.value = null;
    known.written.value = null;
    known.preview.value = null;
    if (folder) send({ type: 'project_models', project: folder });
  }, [folder]);
  // Adjustable, approved and written: the tab's environment no longer fixes an effort over it.
  const written = known.written.value;
  useEffect(() => {
    if (written && written.undoes === undefined && written.project === folder && picked === 'adjustable' && entry?.effort) set(m, undefined, true);
  }, [written]);
  const title = `Model and effort${folder ? ` · ${leaf(folder)}` : ''}`;
  if (!folder) {
    return (
      <Popover anchor={anchor} align="end" role="dialog" label="Model and effort" class="menu pmodel" trigger="project-model" onClose={onClose}>
        <div class="menu-note">Open a project first: its model and effort are its own.</div>
      </Popover>
    );
  }
  const how: How = picked ?? (entry?.effort ? 'fixed' : entry?.local_effort ? 'adjustable' : 'unset');
  const m = model ?? entry?.model ?? '';
  const e = how === 'unset' ? '' : (effort ?? (how === 'fixed' ? entry?.effort : entry?.local_effort) ?? '');
  const choices = known.models.value;
  const custom = typing || (m !== '' && !choices.some((c) => c.id === m));
  const preview = known.preview.value?.project === folder ? known.preview.value : null;
  const mine = known.writes.value.filter((w) => w.project === folder);
  const last = mine.find((w) => w.undoable);
  function set(mo: string, ef: string | undefined, keepWords = false): void {
    if (!keepWords) {
      known.refused.value = null;
      known.written.value = null;
    }
    // The model, and a fixed effort, go into new tabs' environment; nothing else is touched.
    send({ type: 'project_model_set', project: folder!, ...(mo ? { model: mo } : {}), ...(ef ? { effort: ef } : {}) });
  }
  /** Adjustable: the exact change to the project's own Claude settings, asked first. */
  const ask = (value: string): void => {
    known.refused.value = null;
    known.written.value = null;
    if (value !== (entry?.local_effort ?? '')) send({ type: 'claude_setting_preview', project: folder, key: 'effortLevel', ...(value ? { value } : {}) });
  };
  const pickModel = (v: string): void => {
    setTyping(v === '*');
    if (v === '*') return;
    setModel(v);
    set(v, how === 'fixed' ? e : undefined);
  };
  const pickEffort = (v: string): void => {
    setEffort(v);
    if (how === 'fixed') set(m, v);
    else ask(v);
  };
  const pickHow = (h: How): void => {
    setHow(h);
    setEffort(null);
    known.preview.value = null;
    // Fixed keeps the effort shown, now in the environment; Unset takes it out of it. Adjustable
    // waits for its approved write (then the environment's fixed effort goes: the effect above).
    if (h === 'fixed') set(m, e || undefined);
    else if (h === 'unset' && entry?.effort) set(m, undefined);
  };
  const note = preview && gitWords(preview.git);
  return (
    <Popover anchor={anchor} align="end" role="dialog" label={title} class="menu pmodel" trigger="project-model" onClose={onClose}>
      <div class="menu-title">{title}</div>
      <div class="menu-note" data-applies>
        Applies to new tabs in this project. Running tabs keep their model and effort.
      </div>
      <label class="pf-row">
        Model
        <select value={custom ? '*' : m} onChange={(ev) => pickModel(ev.currentTarget.value)} data-autofocus>
          <option value="">Claude’s own choice</option>
          {choices.map((c) => (
            <option value={c.id} key={c.id} title={c.label}>
              {c.id}
            </option>
          ))}
          <option value="*">Another model…</option>
        </select>
      </label>
      {custom && (
        <form class="pf-row" onSubmit={(ev) => (ev.preventDefault(), set(m, how === 'fixed' ? e : undefined))}>
          <input value={m} spellcheck={false} aria-label="Model name" onInput={(ev) => setModel(ev.currentTarget.value)} />
          <button type="submit" class="btn">
            Use
          </button>
        </form>
      )}
      <div class="pf-row">
        Effort
        <select value={e} disabled={how === 'unset'} aria-label="Effort" onChange={(ev) => pickEffort(ev.currentTarget.value)}>
          <option value="">{how === 'unset' ? 'Not set' : 'Choose…'}</option>
          {(how === 'fixed' ? known.efforts.value : LOCAL_EFFORTS).map((x) => (
            <option value={x} key={x}>
              {x}
            </option>
          ))}
        </select>
        <span class="pm-how" role="group" aria-label="How the effort is set">
          {HOWS.map(([h, word]) => (
            <button type="button" class={`btn${how === h ? ' btn-quiet' : ''}`} aria-pressed={how === h} data-how={h} key={h} onClick={() => pickHow(h)}>
              {word}
            </button>
          ))}
        </span>
      </div>
      {how === 'fixed' && (
        <div class="menu-note" data-fixed>
          Fixed for new tabs; /effort won’t override it.
        </div>
      )}
      {how === 'adjustable' && (
        <div class="menu-note" data-adjustable>
          This project’s Claude default: /effort can still change it. Kaava shows the change to .claude/settings.local.json and writes it only when you approve.
        </div>
      )}
      {how !== 'adjustable' && entry?.local_effort && <div class="menu-note">This project’s Claude settings still set effortLevel {entry.local_effort}.</div>}
      {entry?.profile_sets?.length ? <div class="menu-note pm-warn">This project’s launch profile sets {entry.profile_sets.join(', ')}: this replaces it for new tabs.</div> : null}
      {entry?.settings_win?.length ? <div class="menu-note pm-warn">Your Claude settings set {entry.settings_win.join(', ')} in their env block, which wins over this.</div> : null}
      {preview && (
        <div class="pm-approve" role="group" aria-label="The change to approve" data-approve>
          <div class="menu-note">
            {changeWords(preview)}
            <code>{preview.file}</code>
            {preview.undo !== undefined ? ':' : preview.creates ? ' with only this in it:' : ', this and nothing else:'}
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
          <div class="pf-row">
            <button type="button" class="btn btn-quiet" disabled={!preview.diff.length} onClick={() => send({ type: 'claude_setting_write', token: preview.token })}>
              Approve
            </button>
            <button type="button" class="btn btn-ghost" onClick={() => ((known.preview.value = null), setEffort(null))}>
              Cancel
            </button>
          </div>
        </div>
      )}
      {known.refused.value && (
        <div class="menu-note pm-warn" role="alert">
          {known.refused.value}
        </div>
      )}
      {written && <div class="menu-note" role="status" data-written>{written.undoes !== undefined ? `Undone: ${writeWords(written)}.` : `Written: ${writeWords(written)}.`}</div>}
      {last && !preview && (
        <div class="pf-row">
          <button type="button" class="btn btn-ghost" data-undo={last.id} onClick={() => send({ type: 'claude_setting_preview', project: folder, key: 'effortLevel', undo: last.id })}>
            Undo last change
          </button>
          <span class="menu-note pm-last">{writeWords(last)}</span>
        </div>
      )}
    </Popover>
  );
}
