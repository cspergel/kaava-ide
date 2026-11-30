// New project (docs/plans/2026-11-29-new-project.md): the sheet's model, pure, in the `NewProject`
// chunk. The name check is kaava_ipc::new_project's `name_problem`, word for word (the supervisor
// checks again); a dropped file is a plan or a mockup by its extension; the request is the
// contract's `project_create` (crates/kaava-ipc/fixtures/new_project_msgs.json).

export const NAME_MAX = 64;
export const FILES_MAX = 10;
export const FILE_MAX_BYTES = 20 * 1024 * 1024;
/** Picked files travel as base64 in the one message: at most this much of them (a dropped file is a path). */
export const PICKED_MAX_BYTES = 20 * 1024 * 1024;

export const PLAN_TYPES = ['.md', '.markdown', '.txt', '.pdf', '.docx'];
export const MOCKUP_TYPES = ['.png', '.jpg', '.jpeg', '.webp', '.gif', '.svg', '.html', '.htm'];

const RESERVED = ['CON', 'PRN', 'AUX', 'NUL', 'CONIN$', 'CONOUT$'];

/** Why `name` is no Windows-safe folder name, in the sheet's words; null: it is one. */
export function nameProblem(name: string): string | null {
  if (name === '') return 'a name, please';
  if ([...name].length > NAME_MAX) return '64 characters at most';
  // eslint-disable-next-line no-control-regex
  if (/[<>:"/\\|?*\u0000-\u001f\u007f]/.test(name)) return 'no < > : " / \\ | ? * or control characters';
  if (name === '.' || name === '..') return 'not . or ..';
  if (/[. ]$/.test(name) || name.startsWith(' ')) return 'no space or dot at the end, no space at the start';
  const stem = name.split('.')[0].replace(/ +$/, '').toUpperCase();
  if (RESERVED.includes(stem) || /^(COM|LPT)[0-9¹²³]$/.test(stem)) return 'a name Windows keeps for a device (CON, NUL, COM1…)';
  return null;
}

export type FileKind = 'plan' | 'mockup';

const extOf = (name: string): string => /\.[^.\\/]+$/.exec(name.toLowerCase())?.[0] ?? '';

/** A dropped file's kind by its extension; null: neither. */
export function kindOf(name: string): FileKind | null {
  const ext = extOf(name);
  return PLAN_TYPES.includes(ext) ? 'plan' : MOCKUP_TYPES.includes(ext) ? 'mockup' : null;
}

/** A screen name from a file name: "Themes v2.PNG" → "themes-v2" (the supervisor's own rule). */
export const screenOf = (name: string): string =>
  name.replace(/\.[^.]+$/, '').toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '').slice(0, 40).replace(/-+$/, '') || 'screen';

/** One dropped or picked file in the sheet. */
export interface Dropped {
  name: string;
  kind: FileKind;
  /** A dropped file's path (Tauri's drag-drop), or a picked one's bytes as base64. */
  from: { path: string } | { bytes: string };
  bytes?: number;
}

/** Why `name` (of `bytes`, if known) can't be added as the `count`th file; null: it can. */
export function fileRefusal(name: string, bytes: number | undefined, count: number): string | null {
  if (!kindOf(name)) return `${name}: only plans (${PLAN_TYPES.join(' ')}) and mockups (images, HTML)`;
  if (bytes !== undefined && bytes > FILE_MAX_BYTES) return `${name}: over 20 MB`;
  if (count >= FILES_MAX) return `${name}: 10 files at most`;
  return null;
}

/** The parent folder of `folder` (`C:\Work\App` → `C:\Work`; a drive root is itself); '' for none. */
export function parentOf(folder: string | undefined): string {
  if (!folder) return '';
  const f = folder.replace(/\//g, '\\').replace(/\\+$/, '');
  const i = f.lastIndexOf('\\');
  if (i < 0) return '';
  const p = f.slice(0, i);
  return /^[a-z]:$/i.test(p) ? `${p}\\` : p;
}

/** The new folder's path as the sheet shows it before the create. */
export const joinPath = (parent: string, name: string): string => (parent.endsWith('\\') ? parent + name : `${parent.replace(/[\\/]+$/, '')}\\${name}`);

/** The `project_create` message (the contract's shape: `files` left out when there are none). */
export function createMsg(parent: string, name: string, initGit: boolean, files: readonly Dropped[]): Record<string, unknown> & { type: 'project_create' } {
  const list = files.map((f) => ({ name: f.name, from: f.from, kind: f.kind, ...(f.kind === 'mockup' ? { screen: screenOf(f.name) } : {}) }));
  return { type: 'project_create', parent: parent.trim(), name, init_git: initGit, ...(list.length ? { files: list } : {}) };
}

/** The supervisor's two replies, checked (anything else: null). */
export type CreateReply =
  | { type: 'project_created'; path: string; git: boolean; binder_id?: string; files: string[] }
  | { type: 'project_create_refused'; reason: string; path?: string; detail?: string };

export function parseReply(m: Record<string, unknown>): CreateReply | null {
  const str = (v: unknown): v is string => typeof v === 'string';
  const opt = (v: unknown): boolean => v === undefined || str(v);
  if (m.type === 'project_created' && str(m.path) && typeof m.git === 'boolean' && opt(m.binder_id) && (m.files === undefined || (Array.isArray(m.files) && m.files.every(str)))) {
    return { type: 'project_created', path: m.path, git: m.git, ...(str(m.binder_id) ? { binder_id: m.binder_id } : {}), files: (m.files as string[] | undefined) ?? [] };
  }
  if (m.type === 'project_create_refused' && str(m.reason) && opt(m.path) && opt(m.detail)) return m as CreateReply;
  return null;
}

/** A refusal in the sheet's words. */
export const REFUSED: Record<string, string> = {
  bad_name: 'That name won’t do as a folder',
  bad_parent: 'The parent folder isn’t right',
  kaava_data: 'That is Kaava’s own data folder',
  exists: 'Something is already there by that name: Kaava never reuses a folder',
  inside_repo: 'That folder is inside a git repository',
  bad_file: 'A file can’t be copied',
  create_failed: 'The folder couldn’t be made',
  no_git: 'Git isn’t installed on this PC',
  git_failed: 'The repository couldn’t be made',
  incomplete: 'The folder was made, but not everything followed',
};

/** The plans copied in (`docs/plans/…`), as the Chief of Staff's brief names them. */
export const plansOf = (files: readonly string[]): string[] => files.filter((f) => f.startsWith('docs/plans/'));

/** Whether mockups were copied in (their index is written beside them). */
export const hasMockups = (files: readonly string[]): boolean => files.includes('docs/cos/mockups/index.md');

/** The goal a new project's Chief of Staff sheet starts with (the user edits it). */
export const goalFor = (name: string, plans: readonly string[]): string => (plans.length ? `build ${name} as its plans describe` : '');
