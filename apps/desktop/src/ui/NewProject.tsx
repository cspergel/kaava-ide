// New project… (docs/plans/2026-11-29-new-project.md), the `NewProject` chunk, opened from the
// projects menu and Start: a greenfield project started entirely inside Kaava.
//
// - **The sheet:** Name, Parent folder (the parent of the most recent project, or Choose…),
//   **Create a git repository** (checked), a drop zone for plans and mockups (Tauri's own drag-drop
//   gives a dropped file's path; a picked file's bytes go as base64), and **Create**.
// - **Create** sends one `project_create`. The supervisor makes the folder (never one that
//   exists), runs exactly `git init` there when the box is checked (the user's one exception to
//   "Kaava never runs mutating git", decided 2026-11-29), copies the plans into `docs/plans/` and
//   the mockups into the Chief of Staff's `docs/cos/mockups/`, and adds it as a project. Nothing is
//   committed.
// - **Then:** a Claude tab in the folder, started as the + menu starts one (`claude`, exactly as
//   typed today); once it is there, the Chief of Staff sheet opens on the new project with the
//   plans attached as the goal's brief. That is a draft in the sheet only: the user fills the
//   composer and sends everything. Kaava never types into the tab.
//
// No timer: a drop, a click or a reply moves it on.
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { listen } from '@tauri-apps/api/event';
import { newProjectLink } from '../newProject';
import { profilesLink } from '../profiles';
import { runsLink } from '../runs';
import { folderKey } from '../state/projects';
import { createMsg, fileRefusal, goalFor, hasMockups, joinPath, kindOf, nameProblem, parentOf, parseReply, PICKED_MAX_BYTES, plansOf, REFUSED, type CreateReply, type Dropped } from '../state/newProject';
import type { Actions, Store } from '../state/store';
import type { CloseReason } from './Popover';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import studioCss from './studio.css?inline';

interface Props {
  store: Store;
  actions: Actions;
  onClose: (reason: CloseReason) => void;
}

/** The view waiting for the create's reply (one at a time). */
let waiting: ((r: CreateReply) => void) | null = null;

/** The two replies, read here (main's parser doesn't know them). */
newProjectLink.take = (raw) => {
  let m: unknown;
  try {
    m = JSON.parse(raw);
  } catch {
    return false;
  }
  const r = m && typeof m === 'object' ? parseReply(m as Record<string, unknown>) : null;
  if (!r) return false;
  waiting?.(r);
  return true;
};

/** Bytes as base64, in slices (a 20 MB picture's spread would overflow the stack). */
function base64(buf: ArrayBuffer): string {
  const b = new Uint8Array(buf);
  let s = '';
  for (let i = 0; i < b.length; i += 0x8000) s += String.fromCharCode(...b.subarray(i, i + 0x8000));
  return btoa(s);
}

const sizeWords = (b: number): string => (b >= 1e6 ? `${(b / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(b / 1e3))} KB`);

/** Stops waiting for the last create's Claude tab. */
let unwatch: (() => void) | null = null;

/**
 * After a create: once the Claude tab started in `path` is there, the Chief of Staff sheet opens on
 * its project, the tab as the lead, with `brief` attached (a draft: nothing is filled or sent).
 */
export function cosOnceTheTabIsThere(store: Store, path: string, name: string, files: readonly string[]): void {
  unwatch?.();
  const key = folderKey(path);
  const plans = plansOf(files);
  const brief = { plans, mockups: hasMockups(files) };
  let done = false;
  const look = (): void => {
    const tab = store.sessions.peek().find((f) => f.alive && f.program === 'claude' && f.folder !== null && folderKey(f.folder) === key);
    if (!tab || done) return;
    done = true;
    queueMicrotask(() => unwatch?.());
    void import('./CosStart').then((m) => {
      m.cosDrafts.set(tab.project, { goal: goalFor(name, plans), typed: null, pick: tab.id, skills: false, chosen: null, lead: null, after: 0, brief });
      runsLink.studio.value = runsLink.team.value = null;
      runsLink.cos.value = { project: tab.project, folder: path };
    });
  };
  unwatch = store.sessions.subscribe(look);
}

export function NewProject({ store, actions, onClose }: Props): JSX.Element {
  adoptCss('studio', studioCss);
  const [name, setName] = useState('');
  const [parent, setParent] = useState(() => parentOf(store.recent.peek()[0] ?? store.projects.peek().find((p) => p.key === store.current.peek())?.folder ?? undefined));
  const [git, setGit] = useState(true);
  const [files, setFiles] = useState<Dropped[]>([]);
  const [note, setNote] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [refused, setRefused] = useState<string | null>(null);
  const filesNow = useRef(files);
  filesNow.current = files;
  const add = (got: Dropped[]): void => {
    let list = filesNow.current;
    for (const f of got) {
      const why = fileRefusal(f.name, f.bytes, list.length);
      if (why) setNote(why);
      else list = [...list, f];
    }
    setFiles(list);
  };
  const dropped = useRef<(paths: readonly string[]) => void>(() => undefined);
  dropped.current = (paths) => add(paths.map((p) => ({ name: p.split(/[\\/]/).pop() ?? p, kind: kindOf(p) ?? 'plan', from: { path: p } })));
  useEffect(() => {
    let off: (() => void) | undefined;
    let gone = false;
    try {
      void listen<{ paths?: string[] }>('tauri://drag-drop', (e) => dropped.current(e.payload?.paths ?? []))
        .then((u) => (gone ? u() : (off = u)))
        .catch(() => undefined);
    } catch {
      /* no Tauri here (the tests): the picker still works */
    }
    return () => {
      gone = true;
      off?.();
      waiting = null;
    };
  }, []);
  const picked = async (list: FileList | null): Promise<void> => {
    const all = Array.from(list ?? []);
    let total = filesNow.current.reduce((n, f) => n + ('bytes' in f.from ? (f.bytes ?? 0) : 0), 0);
    const got: Dropped[] = [];
    for (const f of all) {
      const kind = kindOf(f.name);
      if (!kind) {
        setNote(fileRefusal(f.name, f.size, 0));
        continue;
      }
      if (total + f.size > PICKED_MAX_BYTES) {
        setNote(`${f.name}: picked files are 20 MB in all; drop larger ones from Explorer instead`);
        continue;
      }
      total += f.size;
      got.push({ name: f.name, kind, bytes: f.size, from: { bytes: base64(await f.arrayBuffer()) } });
    }
    add(got);
  };
  const problem = nameProblem(name);
  const ok = !problem && parent.trim().length > 0 && !busy;
  const create = (): void => {
    if (!ok || !profilesLink.send) return;
    setBusy(true);
    setRefused(null);
    waiting = (r) => {
      waiting = null;
      setBusy(false);
      if (r.type === 'project_create_refused') return setRefused(`${REFUSED[r.reason] ?? r.reason}${r.detail ? `: ${r.detail}` : ''}.`);
      // A Claude tab in the folder, exactly as the + menu starts one; then the Chief of Staff sheet.
      cosOnceTheTabIsThere(store, r.path, name, r.files);
      actions.spawn('claude', false, r.path);
      onClose('done');
    };
    profilesLink.send(createMsg(parent, name, git, files));
  };
  const choose = (): void => void actions.pickFolder().then((p) => p && setParent(p));
  return (
    <section class="studio np-sheet" role="dialog" aria-label="New project" tabIndex={-1} onKeyDown={(e) => e.key === 'Escape' && (e.stopPropagation(), onClose('escape'))}>
      <header class="st-head">
        <h2>New project</h2>
        <button type="button" class="icon-btn" aria-label="Close New project" onClick={() => onClose('escape')}>
          <Icon name="x" />
        </button>
      </header>
      <p class="st-row">
        <input class="grow" aria-label="Name" maxLength={64} placeholder="Name, e.g. my-app" value={name} onInput={(e) => setName(e.currentTarget.value)} />
      </p>
      {name !== '' && problem && <p class="st-warn">{`Name: ${problem}`}</p>}
      <p class="st-row">
        <input class="grow" aria-label="Parent folder" placeholder="Parent folder, e.g. C:\Projects" value={parent} onInput={(e) => setParent(e.currentTarget.value)} />
        <button type="button" class="btn" onClick={choose}>
          Choose…
        </button>
      </p>
      <p class="st-note">{!problem && parent.trim() ? `${joinPath(parent.trim(), name)} (a new folder: never one that exists)` : 'A new folder in the parent folder.'}</p>
      <p class="st-row">
        <label>
          <input type="checkbox" checked={git} onChange={(e) => setGit(e.currentTarget.checked)} /> Create a git repository
        </label>
        <span class="st-note">{git ? 'Kaava runs only this, in the new folder: nothing is added or committed' : 'A plain folder'}</span>
      </p>
      <div class="st-step" data-zone aria-label="Plans and mockups">
        <p class="st-note">
          {'Drop plans (.md .txt .pdf .docx) and mockups (images, HTML) here · '}
          <input type="file" multiple aria-label="Choose files…" onChange={(e) => (void picked(e.currentTarget.files), (e.currentTarget.value = ''))} />
        </p>
        {note && <p class="st-warn">{note}</p>}
        {files.length > 0 && (
          <ul>
            {files.map((f, i) => (
              <li key={i}>
                <b>{f.name}</b>
                <span class="st-note">{`${f.kind === 'plan' ? 'plan → docs/plans/' : 'mockup → docs/cos/mockups/'}${f.bytes ? ` · ${sizeWords(f.bytes)}` : ''}`}</span>
                <button type="button" class="btn btn-ghost" onClick={() => setFiles(files.filter((_, j) => j !== i))}>
                  Remove
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
      {refused && (
        <p class="st-warn" role="alert">
          {refused}
        </p>
      )}
      <footer class="st-foot">
        <span class="st-note">Then a Claude tab opens there, and the Chief of Staff with your plans as the brief. Nothing is sent until your Enter.</span>
        <button type="button" class="btn" onClick={() => onClose('escape')}>
          Cancel
        </button>
        <button type="button" class="btn btn-quiet" disabled={!ok} onClick={create}>
          {busy ? 'Creating…' : 'Create'}
        </button>
      </footer>
    </section>
  );
}
