// Kaava Remote's views (docs/design/phone-remote/DESIGN.md, 18c): Home, a project (its agents' chats as
// one or one by one, its terminals), a chat's terminal, a task, the sheets, Settings, first run and the
// PIN. Everything shown comes from `Client`; everything done goes through it.
import { AWAY_MS, HISTORY_MOST, refusalWords, type Chat, type Client, pinWords, type Key, type Kind, type Project, type Tab } from './client';
import { commandEl, answerEl, codeEl, copyEl, diffEl, fill, h, hanging, icon, inlineText, linesEl, rowEl, spot, stepEl, wordsEl, type Icon } from './dom';
import { alertsEnd, alertsOn, alertsPossible } from './alerts';
import { batch } from './batch';
import { choiceWords, isSmart, joinRows, plain, rowText, type Menu, type Row } from './text';
import { promptLine, type Shell } from './shell';
import { alsoWords, cardWords, inOrder, MAX_TASK, NAME, notATask, stageMark, stageMore, stageWords, summary, type Agent, type Changed, type Task } from './tasks';
import { afterSend, current, helpersWords, lastOf, lineOf, merged, newest, opensOn, PAIR, pressing, PROGRAM, type Line, type One, type Side } from './together';
import { DUO, duoLine, duoSub, LATE, notADuo, type DuoKind } from './duo';
import { bits, callMore, callWords, sumWords, type Call, type Step } from './talk';
import type { pairViews } from './pair';
import type { Photos } from './photos';
import type { Link } from '../channel/run';

export interface Env {
  /** Opened from the Home Screen. */
  installed: boolean;
  ios: boolean;
  camera: boolean;
  kept: Storage | null;
}
type View = { v: 'home' } | { v: 'tab'; project: string; side: Side; /** The chats it shows, so that Back is to these whatever was opened above. */ ids?: number[] } | { v: 'term'; id: number } | { v: 'tasks'; project: string } | { v: 'task'; id: number } | { v: 'settings' } | { v: 'pin'; first: boolean; /** To remove it. */ off?: boolean };
type SheetName = 'chats' | 'new' | 'add' | 'to' | 'more' | 'close' | 'quit' | 'link' | 'why' | 'lines' | 'give' | 'duo';
type Policy = 'auto' | 'pc' | 'phone';
/** How a tab is shown; kept while the app runs. */
interface Look {
  /** A terminal's: its commands, or its screen. */
  view: 'read' | 'screen';
  /** The user picked the view: it is theirs until the app is opened again. */
  chosen: boolean;
  more: boolean;
  direct: boolean;
  stick: boolean;
  /** When a tap on this tab may first count (a tap meant for what was there before must not). */
  armed: number;
}
/** The message box of a project's two chats: whom it goes to, and what came of the last send. */
interface Both {
  draft: string;
  to: 'both' | Agent;
  /** `to` was narrowed to the one that didn't get the last message, not by the user. */
  narrowed: boolean;
  note: string;
}

const AGENTS = Object.keys(NAME) as Agent[];
const GRID: Array<[number, number]> = [[11, 15], [12, 17], [13, 18], [15, 21], [17, 24], [20, 28]];
const READ = [15, 17, 19, 22, 25];
/** The five always in reach; every other key is one tap away, behind the dots. */
const KEYS: Array<[Key, string, string, Kind?]> = [['ctrl_c', 'Ctrl C', 'Control C, stop', 'shell'], ['esc', 'Esc', 'Escape', 'claude'], ['tab', 'Tab', 'Tab'], ['up', '↑', 'Up'], ['down', '↓', 'Down'], ['enter', 'Enter', 'Enter']];
const MORE: Array<[Key | string, string, string, Kind?]> = [['ctrl_c', '^C', 'Control C, stop', 'claude'], ['esc', 'Esc', 'Escape', 'shell'], ['shift_tab', '⇧Tab', 'Shift Tab'], ['left', '←', 'Left'], ['right', '→', 'Right'], ['/', '/', 'Slash'], [' ', 'Space', 'Space'], ['y', 'y', 'y'], ['n', 'n', 'n'], ['1', '1', '1'], ['2', '2', '2'], ['3', '3', '3'], ['4', '4', '4'], ['page_up', 'PgUp', 'Page up'], ['page_down', 'PgDn', 'Page down'], ['home', 'Home', 'Home'], ['end', 'End', 'End'], ['backspace', '⌫', 'Backspace'], ['delete', 'Del', 'Delete'], ['ctrl_d', '^D', 'Control D'], ['ctrl_z', '^Z', 'Control Z'], ['ctrl_l', '^L', 'Control L'], ['ctrl_r', '^R', 'Control R'], ['ctrl_o', '^O', 'Control O']];
/** The most tasks a tab may have open (`MAX_TAB_TASKS`, crates/kaava-ipc/src/remote.rs). */
const MOST_TASKS = 6;
/** More tasks than this stand on one card. */
const CARDS = 3;
const hhmm = (ms: number | null): string => (ms === null ? '' : new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }));
/** When something was said: the time, and the day when it isn't today. */
const stamp = (ms: number): string => (new Date(ms).toDateString() === new Date().toDateString() ? hhmm(ms) : `${new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' })}, ${hhmm(ms)}`);
/** A pause in the conversation long enough to say when it went on. */
const PAUSE_MS = 15 * 60_000;
const ago = (ms: number): string => {
  const m = Math.floor((Date.now() - ms) / 60_000);
  return m < 1 ? 'now' : m < 60 ? `${m} min` : m < 1440 ? `${Math.floor(m / 60)} h` : `${Math.floor(m / 1440)} d`;
};
const smooth = !matchMedia('(prefers-reduced-motion: reduce)').matches;
const tabsOf = (p: Project | null | undefined): Tab[] => p?.groups.flatMap((g) => g.tabs) ?? [];

export function createApp(app: HTMLElement, c: Client, link: Link, env: Env): { openWhenKnown(id: number): void; update(): void } {
  const get = (k: string, d: string): string => env.kept?.getItem(`kaava.remote.${k}`) ?? d;
  const put = (k: string, v: string): void => env.kept?.setItem(`kaava.remote.${k}`, v);
  let policy = get('size', 'auto') as Policy;
  let gridStep = Number(get('grid', '2'));
  let readStep = Number(get('read', '1'));

  const view = h('div.view');
  const toastAt = h('div');
  const sheets = h('div');
  const live = h('div.sr', { role: 'status', 'aria-live': 'polite' });
  const probe = h('span.probe', { 'aria-hidden': 'true' }, 'M'.repeat(20));
  const dyn = h('span.dyn', { 'aria-hidden': 'true' }, 'a');
  app.replaceChildren(view, toastAt, sheets, live, probe, dyn);

  // ---- where we are. Only a screen above another is a history entry, pushed inside the tap; a sheet is
  // none (Back closes it first), and nor is the switch between a project's chats. ----
  let stack: View[] = [{ v: 'home' }];
  let sheet: { name: SheetName; data?: string } | null = null;
  /** The tab in hand: the one shown; of two shown as one, the one that asks. 0: none. */
  let tabId = 0;
  /** A tab being started: its view is open, its number not known yet. */
  let starting: { req: string; kind: Kind } | null = null;
  let wanted: number | null = null;
  /** Counts the tab views opened: one that is only given its number is still the same view. */
  let visit = 0;
  const top = (): View => stack[stack.length - 1];
  /** A chat or a terminal is shown. */
  const inTab = (): boolean => top().v === 'tab' || top().v === 'term';
  const looks = new Map<number, Look>();
  const look = (): Look => {
    let l = looks.get(tabId);
    if (!l) looks.set(tabId, (l = { view: 'screen', chosen: false, more: false, direct: false, stick: true, armed: 0 }));
    return l;
  };
  /** The chat picked for each agent of a project, by project and kind. */
  const picked = new Map<string, number>();
  /** Remembered as the project's chat of its agent; a task's own has its card, and is left to it. */
  const keep = (p: Project | null, t: Tab): void => {
    if (p && !c.tasks().some((x) => x.tab === t.id)) picked.set(p.id + t.kind, t.id);
  };
  const boxes = new Map<string, Both>();
  const project = (id: string): Project | null => c.projects().find((p) => p.id === id) ?? null;
  const projectOf = (tab: number): Project | null => c.projects().find((p) => tabsOf(p).some((t) => t.id === tab)) ?? null;
  /** The project shown, of a chat or of its terminal. */
  const here = (): Project | null => {
    const v = top();
    return v.v === 'tab' || v.v === 'tasks' ? project(v.project) : v.v === 'term' ? projectOf(v.id) : v.v === 'task' ? taskProject(v.id) : null;
  };
  const chatFor = (p: Project | null, kind: Kind, opening = false): Tab | null => (p ? current(tabsOf(p), kind, c.tasks(), picked.get(p.id + kind), opening) : null);
  const side = (): Side | null => {
    const v = top();
    return v.v === 'tab' ? v.side : v.v === 'term' ? (c.tab(v.id)?.kind ?? null) : null;
  };
  const isBoth = (): boolean => side() === 'both';
  /** The tabs shown: two when they are shown as one. */
  const shownTabs = (): Tab[] => (isBoth() ? c.pair : [tabId]).flatMap((id) => c.tab(id) ?? []);
  const boxOf = (): Both => {
    const id = (top() as { project: string }).project;
    let b = boxes.get(id);
    if (!b) boxes.set(id, (b = { draft: '', /* Never both unasked: two agents would do the same work in one folder. */ to: 'claude', narrowed: false, note: '' }));
    return b;
  };
  /** Whom the message box goes to. */
  const targets = (): Tab[] => shownTabs().filter((t) => !isBoth() || boxOf().to === 'both' || t.kind === boxOf().to);
  const push = (v: View): void => {
    leave();
    stack.push(v);
    history.pushState({ kaava: 1 }, '');
    arrive();
  };
  const back = (): void => history.back();
  addEventListener('popstate', () => {
    if (sheet) {
      sheet = null;
      history.pushState({ kaava: 1 }, '');
    } else if (stack.length > 1) {
      leave();
      stack.pop();
      return arrive();
    }
    draw(true);
  });
  const leave = (): void => {
    if (!inTab()) return;
    c.closeView();
    tabId = 0;
    starting = null;
  };
  /** Opens what the top view shows: again, when it was left for something above it. */
  function arrive(): void {
    const v = top();
    if (v.v === 'term') {
      if (!c.tab(v.id)) return back();
      enter(v.id);
    } else if (v.v === 'tab') enterSide();
    draw(true);
    if (inTab()) autoFit();
  }
  /** A project from Home: what asks in it or answered since is shown, whichever chat was picked before. */
  function openProject(id: string): void {
    const tabs = tabsOf(project(id));
    const [has, news]: [Kind[], Kind[]] = [[], []];
    for (const kind of [...AGENTS, 'shell'] as Kind[]) {
      const t = chatFor(project(id), kind, true);
      if (!t) continue;
      has.push(kind);
      if (t.mark !== 'need' && !t.unseen) continue;
      picked.set(id + kind, t.id);
      if (kind !== 'shell') news.push(kind);
    }
    const agents = has.filter((k) => k !== 'shell');
    push({ v: 'tab', project: id, side: opensOn(agents, news) ?? (tabs.length > 0 ? 'shell' : 'claude') });
  }
  /** The chat or terminal `id`, in its project. */
  function open(id: number): void {
    const t = c.tab(id);
    const p = projectOf(id);
    if (!t || !p) return;
    wanted = null;
    if (c.pair.includes(id)) return c.ask(id);
    if (tabId === id && inTab()) return;
    keep(p, t);
    if (top().v === 'term') {
      leave();
      stack.pop();
    }
    if (top().v === 'tab') turn(t.kind, p.id, [id]);
    else push({ v: 'tab', project: p.id, side: t.kind, ids: [id] });
  }
  /** One chat by itself, whatever is shown now. */
  const pickChat = (id: number): void => {
    if (!isBoth() && tabId === id && top().v === 'tab') return;
    c.pair = [];
    tabId = 0;
    open(id);
  };
  /** The project's other chat, or both, in the same place. */
  function turn(to: Side, id = (top() as { project: string }).project, ids?: number[]): void {
    Object.assign(top(), { side: to, project: id, ids });
    tabId = 0;
    starting = null;
    arrive();
  }
  function enterSide(): void {
    const v = top();
    if (v.v !== 'tab') return;
    const p = project(v.project);
    const was = (v.ids ?? []).filter((id) => tabsOf(p).some((t) => t.id === id));
    if (v.side === 'both') {
      const ids = was.length === 2 ? was : PAIR.flatMap((a) => chatFor(p, a)?.id ?? []);
      if (ids.length === 2) {
        visit += 1;
        fitted = true;
        tabId = ids[0];
        looks.set(0, { ...look(), direct: false, more: false });
        c.both(ids);
        tabId = c.askers()[0] ?? ids[0];
        look().armed = Date.now() + 500;
        // The switch then goes between these very two.
        v.ids = ids;
        for (const t of shownTabs()) keep(p, t);
        for (const id of ids) c.sawTab(id);
        return;
      }
      v.side = c.tab(ids[0])?.kind ?? 'claude';
    }
    const t = (was.length === 1 ? c.tab(was[0]) : null) ?? chatFor(p, v.side);
    if (t) {
      Object.assign(v, { side: t.kind, ids: [t.id] });
      return enter(t.id);
    }
    visit += 1;
    tabId = 0;
    c.closeView();
  }
  const show = (name: SheetName, data?: string): void => {
    sheet = { name, data };
    drawSheet();
  };
  const shut = (): void => {
    if (!sheet) return;
    sheet = null;
    drawSheet();
  };

  // ---- one line to say ----
  let toastOff: ReturnType<typeof setTimeout> | null = null;
  function say(words: string, act?: [string, () => void], cls = ''): void {
    if (toastOff) clearTimeout(toastOff);
    toastAt.replaceChildren(h(`div.toast${cls}`, { role: 'status' }, h('span', null, words), act ? h('button', { type: 'button', onclick: () => (toastAt.replaceChildren(), act[1]()) }, act[0]) : null));
    place();
    toastOff = setTimeout(() => toastAt.replaceChildren(), act ? 9000 : 4200);
  }
  function place(): void {
    const t = toastAt.firstElementChild as HTMLElement | null;
    if (!t) return;
    const over = [...view.querySelectorAll<HTMLElement>('.ask, .dock, .foot, .new')].find((e) => e.offsetHeight > 0 && !(land() && e.classList.contains('ask')));
    t.style.bottom = `${over ? app.getBoundingClientRect().bottom - over.getBoundingClientRect().top + 10 : 24}px`;
  }
  // ---- photos for a message: their chunk is loaded with the first one ----
  let photos: Photos | null = null;
  /** The message box shown. */
  const boxKey = (): string => (isBoth() ? `both/${here()?.id}` : String(tabId));
  async function addPhotos(files: File[]): Promise<void> {
    const key = boxKey();
    if (files.length === 0) return;
    try {
      photos ??= new (await import('./photos')).Photos(c, say, () => c.onChange());
    } catch {
      return say("Photos couldn't be opened. Check the connection and try again.");
    }
    void photos.add(key, files);
  }
  const picker = h('input', { type: 'file', accept: 'image/*,video/*', multiple: true, onchange: () => {
    const files = [...((picker as HTMLInputElement).files ?? [])];
    (picker as HTMLInputElement).value = '';
    void addPhotos(files);
  } });
  const picsWords = (n: number): string => (n === 1 ? '1 photo' : `${n} photos`);
  c.onSay = (w) => say(w, /^Sent: /.test(w) && aside() ? ['Next question', () => open(aside()!.id)] : undefined);

  // Home's row turns green by itself; anywhere else it is said once, in the same colour.
  c.onDone = (t) => {
    if (top().v !== 'home') say(`${PROGRAM[t.kind]} is done in ${t.project}`, ['Open', () => open(t.id)], '.done');
  };

  /** What needs the user and is not on the screen. */
  const aside = (): Tab | undefined => c.needs().find((t) => !shownTabs().some((s) => s.id === t.id));

  // ---- strips that say one true thing ----
  function strip(): HTMLElement | null {
    if (c.conn === 'live' || c.conn === 'off' || c.conn === 'old') return null;
    if (c.conn === 'connecting') return h('div.strip.calm', { role: 'status' }, h('span', null, `Connecting to ${c.pcName}…`));
    const at = c.asOf === null ? '' : ` since ${new Date(c.asOf).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' })}`;
    return c.conn === 'asleep'
      ? h('div.strip', { role: 'status' }, h('span', null, `PC asleep${at}. It can't be woken from here.`), h('button', { type: 'button', onclick: retry }, 'Try now'))
      : h('div.strip', { role: 'status' }, h('span', null, `Disconnected${at}. Retrying.`), h('button', { type: 'button', onclick: () => show('why') }, 'Connection help'));
  }
  const retry = (): void => {
    shut();
    void link.start();
  };

  // ---- Home: a line a project ----
  let find: string | null = null;
  const when = (at: number): string => (at > 0 ? ago(at) : '');
  /** A task that went wrong and has no chat to say so. */
  const badTask = (p: Project): string | null => {
    const t = c.tasks().find((x) => taskProject(x.id)?.id === p.id && ['failed', 'conflict', 'gone'].includes(x.stage));
    return t ? `“${t.title}”: ${stageWords(t).replace(/^./, (x) => x.toLowerCase())}` : null;
  };
  interface HomeRow { p: Project; t: Tab | null; line: string; cls: string; /** Its time: a project's is its newest chat's. */ at: number; /** The search found this chat, not its project. */ own: boolean }
  function homeRows(): HomeRow[] {
    const text = (find ?? '').trim().toLowerCase();
    const has = (s: string): boolean => s.toLowerCase().includes(text);
    const rows = newest(c.projects(), tabsOf).flatMap((p): HomeRow[] => {
      const all = pressing(tabsOf(p));
      const row = (t: Tab | null, own = false): HomeRow => {
        const a = t && c.answers.get(t.id);
        const line = t ? lineOf(t, a === undefined ? null : a !== null, own ? 0 : all.filter((x) => x.mark === 'need').length - 1) : 'Nothing open';
        const bad = t && (t.mark === 'need' || t.mark === 'work' || t.unseen) ? null : badTask(p);
        return { p, t, line: own && t ? (line.startsWith(t.name) ? line : `${t.name} · ${line}`) : (bad ?? line), cls: t?.mark === 'need' ? '.need' : t?.mark === 'fail' || bad ? `.fail${t?.unseen ? '.unread' : ''}` : t?.unseen ? '.unread' : t?.mark === 'work' || (t && t.helpers > 0) ? '.work' : '', at: t?.mark === 'need' || own ? (t?.since ?? 0) : lastOf(all), own };
      };
      const first = row(all[0] ?? null);
      if (!text || has(p.name) || has(first.line)) return [first];
      return all.filter((t) => has(t.name) || p.groups.some((g) => g.mission && has(g.mission) && g.tabs.includes(t))).map((t) => row(t, true));
    });
    return [...rows.filter((r) => r.t?.mark === 'need'), ...rows.filter((r) => r.t?.mark !== 'need')];
  }
  function home(): void {
    let list = view.querySelector<HTMLElement>('.list');
    if (!list) {
      const box = h('input.find', { type: 'search', placeholder: 'Search', 'aria-label': 'Search projects and chats', autocomplete: 'off', autocapitalize: 'off', oninput: () => ((find = box.value), home()) }) as HTMLInputElement;
      const seek = h('button.ib.seek', { type: 'button', 'aria-label': 'Search', onclick: () => {
        find = find === null ? '' : null;
        box.value = '';
        home();
        if (find !== null) box.focus({ preventScroll: true });
      } }, icon('find'));
      box.value = find ?? '';
      view.replaceChildren(
        h('header.hhead', null, h('h1', null, 'Kaava'), seek, h('button.ib', { type: 'button', 'aria-label': 'Settings', onclick: () => push({ v: 'settings' }) }, icon('gear'))),
        h('div.off'),
        h('main.scroll.hbody', null, box, (list = h('div.list'))),
        h('button.new', { type: 'button', 'aria-label': 'New chat', onclick: () => show('new') }, icon('plus'), 'New'),
      );
    }
    const box = q<HTMLInputElement>('.find');
    box.hidden = find === null;
    q('.seek').setAttribute('aria-expanded', String(find !== null));
    fill(q('.off'), c.conn + c.asOf, () => [strip()]);
    const rows = homeRows();
    q('.hbody').classList.toggle('old', c.conn !== 'live');
    fill(list, JSON.stringify([rows.map((r) => [r.p.id, r.p.name, r.t?.id, when(r.at), r.line, r.cls, r.own]), c.conn, find !== null]), () => [
      ...rows.map((r) =>
        h(`button.row${r.cls}`, { type: 'button', 'data-project': r.p.id, onclick: () => (r.own ? open(r.t!.id) : openProject(r.p.id)) },
          h('span.rh', null, h('span.n', null, r.p.name), r.cls.includes('unread') ? h('span.dot', { role: 'img', 'aria-label': 'New' }) : null, h('span.w', null, when(r.at))),
          h('span.d', null, r.line),
        ),
      ),
      rows.length === 0 ? h('p.empty', null, find ? 'Nothing found.' : c.conn === 'live' ? `No projects open on ${c.pcName}.` : c.conn === 'connecting' ? 'Your projects appear here once the PC answers.' : 'Nothing to show yet.') : null,
    ]);
    q<HTMLButtonElement>('.new').disabled = !c.live;
  }

  // ---- tasks ----
  const taskProject = (id: number): Project | null => {
    const t = c.tasks().find((x) => x.id === id);
    return t ? (projectOf(t.lead ?? -1) ?? projectOf(t.tab ?? -1)) : null;
  };
  const tasksIn = (p: Project | null): Task[] => (p ? inOrder(c.tasks().filter((t) => taskProject(t.id)?.id === p.id)) : []);
  const from = (t: Task): string => {
    const lead = t.lead === null ? null : c.tab(t.lead);
    return lead ? ` · from ${lead.name}` : '';
  };
  /** As on the PC: one with something to look at opens what it changed; else its chat. */
  function openTask(t: Task): void {
    if (t.tab !== null && c.tab(t.tab) && t.files === 0 && ['making', 'not_begun', 'working', 'needs_you', 'unknown'].includes(t.stage)) open(t.tab);
    else push({ v: 'task', id: t.id });
  }
  const taskRow = (t: Task): HTMLElement =>
    h('button.row.trow', { type: 'button', onclick: () => openTask(t) },
      h('span.rh', null, h('span.n', null, t.title), t.files > 0 ? linesEl(t.added, t.removed) : null),
      h('span.d', null, h(`span.c-${stageMark(t)}`, null, stageWords(t)), `${t.agent ? ` · ${PROGRAM[t.agent]}` : ''}${from(t)}`),
      t.same.length > 0 ? h('span.d.also', null, `Same files as ${named(t.same.map((s) => s.title))}`) : null,
    );
  const named = (titles: string[]): string => {
    const q = [...new Set(titles)].map((x) => `“${x}”`);
    return q.length < 2 ? (q[0] ?? '') : `${q.slice(0, -1).join(', ')} and ${q[q.length - 1]}`;
  };
  const givers = (p: Project | null): Tab[] => tabsOf(p).filter((t) => t.gives.length > 0);
  /** A screen above Home or a chat: its header, a body of its own scroll, and a foot. */
  function page(title: string, sub = ''): HTMLElement {
    let body = view.querySelector<HTMLElement>('.tbody');
    if (!body) view.replaceChildren(h('header.head', null, h('button.ib', { type: 'button', 'aria-label': 'Back', onclick: back }, icon('back')), h('div.name', null, h('b'), h('span.sub')), h('span.ib')), h('div.off'), (body = h('main.scroll.tbody')), h('div.foot'));
    q('.name b').textContent = title;
    q('.name .sub').textContent = sub;
    fill(q('.off'), c.conn + c.asOf, () => [strip()]);
    body.classList.toggle('old', c.conn !== 'live');
    return body;
  }
  /** What the closed window means here; the phone can't open it. */
  const closedNote = (): HTMLElement | null => (c.live && !c.windowOpen ? h('p.tnote', { role: 'status' }, "Kaava's window is closed on the PC. Agents go on, but counts may be old, and a new task needs the window open.") : null);
  function tasksView(id: string): void {
    const p = project(id);
    const all = tasksIn(p);
    const body = page('Tasks', p?.name ?? '');
    fill(body, JSON.stringify([all, all.map(from), c.windowOpen, c.live]), () => [
      closedNote(),
      ...all.map(taskRow),
      all.length === 0 ? h('p.empty', null, 'No tasks open.') : null,
      h('p.tfoot', null, 'Each task is worked on in its own copy of the project. Bringing work into your folder, and removing a copy, is done on the PC.'),
    ]);
    const can = c.live && c.windowOpen && givers(p).length > 0;
    fill(q('.foot'), `${can}`, () => [btn('Give a task', () => show('give'), '.gold.full1', !can)]);
  }
  const KIND: Record<Changed['kind'], string> = { changed: '', new: 'New', deleted: 'Deleted', renamed: 'Renamed' };
  const fileEl = (t: Task, f: Changed): HTMLElement => {
    const el = fold(`f${t.id}/${f.path}`, h('details.tfile', null, h('summary', null, h('span.t', null, h('span.n', null, f.path.slice(f.path.lastIndexOf('/') + 1))), f.added === null ? null : linesEl(f.added, f.removed ?? 0)))) as HTMLDetailsElement;
    // Its lines are drawn when it is opened: a diff can be long.
    const more = (): void => {
      if (!el.open || el.childElementCount > 1) return;
      el.append(
        h('p.where', null, [KIND[f.kind] && (f.was ? `Renamed from ${f.was}` : KIND[f.kind]), f.path].filter(Boolean).join(' · ')),
        f.diff && f.diff.length > 0 ? diffEl(f.path, f.diff) : h('p.rsrc', null, f.added === null ? 'Not text, so there are no lines to show.' : f.kind === 'renamed' || f.added + (f.removed ?? 0) === 0 ? 'No lines changed.' : 'Its lines are too long to send. They are on the PC.'),
      );
    };
    el.addEventListener('toggle', more);
    more();
    return el;
  };
  /** The tasks whose agent's last words were asked for, as they stood. */
  const heard = new Map<number, string>();
  function taskView(id: number): void {
    const t = c.tasks().find((x) => x.id === id);
    if (!t) {
      // Removed on the PC. Said once the PC is there to say it.
      const body = page('Task');
      fill(body, `gone${c.live}`, () => [h('p.empty', null, c.live ? 'This task is no longer open on the PC.' : 'Nothing to show yet.')]);
      fill(q('.foot'), 'gone', () => []);
      return;
    }
    if (t.stage !== 'making') c.lookAt(t);
    const s = c.looked.get(id);
    const chat = t.tab !== null && c.tab(t.tab) ? t.tab : null;
    // Its answer is read here.
    if (chat !== null && document.visibilityState === 'visible') c.sawTab(chat);
    if (chat !== null && c.live && heard.get(id) !== t.stage) {
      heard.set(id, t.stage);
      c.askAnswer(chat);
    }
    const said = chat === null ? null : (c.answers.get(chat) ?? null);
    const body = page('');
    const reading = c.looking === id;
    const also = alsoWords(t);
    const more = stageMore(t);
    const at = body.scrollTop;
    const done = stageMark(t) === 'done' || t.stage === 'nothing' || t.stage === 'brought_in';
    const all = `r${id}`;
    const drew = fill(body, JSON.stringify([t, s, c.live, c.windowOpen, chat, reading && !s, said, opened.has(all)]), () => {
      const n = s ? s.files.length + s.more : 0;
      const long = !!said && said.text.length > 420 && !opened.has(all);
      return [
        closedNote(),
        h('section.sum', null,
          h('h1', null, t.title),
          h(`p.stage.c-${stageMark(t)}`, null, `${t.agent ? `${PROGRAM[t.agent]} · ` : ''}${stageWords(t)}`),
          done && said ? h(`div.result${long ? '.long' : ''}`, null, answerEl(said.text), said.cut ? h('p.rsrc', null, 'The rest is on the PC.') : null) : null,
          done && long ? h('button.plain', { type: 'button', onclick: () => (opened.add(all), taskView(id)) }, 'Show all') : null,
          more ? h('p', null, more) : null,
          also ? h('p.warn', null, also) : null,
          chat === null ? null : h('button.plain', { type: 'button', onclick: () => open(chat) }, 'Open its chat'),
        ),
        !s
          ? h('p.empty', { role: 'status' }, t.stage === 'making' ? 'What it changes shows up here.' : c.live ? 'Reading what it changed…' : 'What it changed is read once the PC answers.')
          : s.why
            ? h('div.tnone', null, h('p', null, `${s.why}.`), s.gone ? null : h('button.plain', { type: 'button', disabled: !c.live, onclick: () => c.lookAt(t, true) }, 'Try again'))
            : n === 0
              ? h('p.empty', null, t.stage === 'brought_in' ? 'Everything it changed is in your folder.' : 'Nothing changed so far.')
              : h('section', { 'aria-label': 'What it changed' }, h('h2.sr', null, n === 1 ? '1 file changed' : `${n} files changed`), ...s.files.map((f) => fileEl(t, f)), s.more > 0 || s.cut ? h('p.tfoot', null, s.more > 0 ? `${s.more} more files are on the PC.` : 'Part of the changes is only on the PC.') : null),
      ];
    });
    if (drew) body.scrollTop = at;
    fill(q('.foot'), 'task', () => [h('p', null, 'Bring this into your folder at the PC.')]);
  }
  /** Under a chat: the tasks given from it, or the task it is. */
  function taskCards(tabs: Tab[]): Array<{ key: string; make: () => HTMLElement }> {
    const all = c.tasks();
    const ids = tabs.map((t) => t.id);
    const card = (key: string, title: string, words: string, state: string, to: () => void): { key: string; make: () => HTMLElement } => ({ key: `k${key}/${title}/${words}/${state}`, make: () => h(`button.go.c-${state}`, { type: 'button', onclick: to }, h('span', null, h('b', null, title), h('small', null, words)), icon('fold')) });
    const own = all.filter((t) => t.tab !== null && ids.includes(t.tab)).map((t) => card(`o${t.id}`, 'What this task changed', cardWords(t), stageMark(t), () => push({ v: 'task', id: t.id })));
    const given = inOrder(all.filter((t) => t.lead !== null && ids.includes(t.lead)));
    if (given.length > CARDS) return [...own, card('all', `${given.length} tasks`, summary(given), stageMark(given[0]), () => push({ v: 'tasks', project: here()?.id ?? '' }))];
    return [...own, ...given.map((t) => card(String(t.id), t.title, cardWords(t), stageMark(t), () => openTask(t)))];
  }

  // Giving one. What is written stays until it is given, whatever closes the sheet.
  let gift: { lead: number; agent: Agent; text: string } = { lead: 0, agent: 'codex', text: '' };
  let giftNote = '';
  let giftFill: () => void = () => {};
  function giveSheet(): [string, HTMLElement[], string?] {
    const p = here();
    const seen = shownTabs().map((t) => t.id);
    const can = givers(p);
    const first = can.find((t) => seen.includes(t.id)) ?? can[0];
    if (first && !can.some((t) => t.id === gift.lead && (seen.length === 0 || seen.includes(t.id)))) gift.lead = first.id;
    const lead = c.tab(gift.lead);
    if (!gift.text && lead) gift.agent = lead.gives.find((a) => a !== lead.kind) ?? lead.gives[0] ?? gift.agent;
    giftNote = '';
    const box = h('textarea.words', { id: 'gift', rows: 3, maxlength: MAX_TASK, 'aria-label': 'What should it do?', placeholder: 'What should it do?', autocapitalize: 'sentences' }) as HTMLTextAreaElement;
    box.value = gift.text;
    const [who, which, note] = [h('div'), h('div'), h('div', { role: 'status' })];
    const go = btn('Start', give, '.gold.full1') as HTMLButtonElement;
    box.addEventListener('input', () => ((gift.text = box.value), (giftNote = ''), giftFill()));
    function give(): void {
      const { lead, agent, text } = gift;
      const open = c.give(lead, agent, text, (why) => {
        if (why === null) {
          if (gift.text === text) gift.text = '';
          shut();
          say(`${PROGRAM[agent]} has the task.`);
          return;
        }
        giftNote = why === 'late' ? 'The PC has not answered, so it may have the task. Look at the tasks before you give it again.' : why === 'bad' ? "The PC didn't take these words." : refusalWords(why);
        if (sheet?.name === 'give') giftFill();
        else say(giftNote);
      });
      if (open) giftNote = '';
      giftFill();
    }
    giftFill = (): void => {
      const can = givers(here());
      const lead = can.find((t) => t.id === gift.lead) ?? can[0];
      if (lead) {
        gift.lead = lead.id;
        if (!lead.gives.includes(gift.agent)) gift.agent = lead.gives[0];
      }
      const full = shownTabs().some((s) => c.tasks().filter((t) => t.lead === s.id).length >= MOST_TASKS);
      fill(who, JSON.stringify([can.map((t) => [t.id, t.name, t.project]), gift.lead]), () =>
        can.length < 2 ? [lead ? h('p.gfrom', null, `From ${lead.name}, in its own copy of ${lead.project}.`) : null] : [field('From'), h('div.chips', null, ...can.map((t) => h('button', { type: 'button', 'aria-pressed': String(t.id === gift.lead), onclick: () => ((gift.lead = t.id), giftFill()) }, t.name)))],
      );
      fill(which, JSON.stringify([lead?.gives, gift.agent]), () => (lead ? [seg(lead.gives.map((a): [string, string] => [a, PROGRAM[a]]), gift.agent, (a) => ((gift.agent = a as Agent), giftFill()))] : []));
      const stop = !c.live ? "The PC can't be reached. Your words are kept here." : !c.windowOpen ? "Kaava's window is closed on the PC. Open it there to give a task." : !lead ? (full ? `This chat has ${MOST_TASKS} tasks open, the most it can. Remove one on the PC first.` : 'No open chat here can be given a task now.') : notATask(gift.text);
      const words = stop ?? giftNote;
      fill(note, words, () => (words ? [h('p.gnote', null, words)] : []));
      go.disabled = stop !== null || c.giving || !gift.text.trim();
      go.textContent = c.giving ? 'Giving it…' : 'Start';
    };
    giftFill();
    return ['Give a task', [which, box, who, note, go], 'gift'];
  }

  // Build, then critique; Let them discuss it. The PC's window does both.
  let duoFill: () => void = () => {};
  /** Who would take part, from what is shown: whom the box goes to builds (Claude, when it goes to both). */
  const duoOf = (kind: DuoKind): { first: Tab; other: Tab | null; critic: Agent } | null => {
    if (!c.canDuo) return null;
    const both = isBoth() ? shownTabs().filter((t) => t.alive) : [];
    const first = kind === 'discuss' ? both[0] : targets().find((t) => t.alive && t.kind !== 'shell');
    if (!first || (isBoth() && both.length < 2)) return null;
    const other = both.find((t) => t.id !== first.id) ?? null;
    const critic = (other?.kind as Agent | undefined) ?? first.critic;
    return critic ? { first, other, critic } : null;
  };
  const toDuo = (): HTMLElement[] =>
    (['critique', ...(isBoth() ? ['discuss'] : [])] as DuoKind[]).flatMap((k) => {
      const who = duoOf(k);
      return who ? [line(k === 'critique' ? 'ok' : 'chat', DUO[k].name, () => show('duo', k), { sub: c.windowOpen ? duoSub(k, who.first.kind as Agent, who.critic) : 'Kaava must be open on the PC', off: !c.live || !c.windowOpen })] : [];
    });
  function duoSheet(data?: string): [string, HTMLElement[], string?] {
    const kind = data as DuoKind;
    const who = duoOf(kind);
    const id = tabId;
    const b = isBoth() ? boxOf() : null;
    /** The message box's words are taken along, and leave it once they are on their way. */
    const kept = (): string => b?.draft ?? c.drafts.get(id) ?? '';
    const keepAs = (words: string): void => {
      if (b) b.draft = words;
      else words ? c.drafts.set(id, words) : c.drafts.delete(id);
      if (inTab() && (b ? isBoth() && boxOf() === b : tabId === id && !isBoth())) q<HTMLTextAreaElement>('#say').value = words;
    };
    const box = h('textarea.words', { id: 'duo', rows: 3, maxlength: MAX_TASK, 'aria-label': DUO[kind].ask, placeholder: DUO[kind].ask, autocapitalize: 'sentences' }) as HTMLTextAreaElement;
    box.value = kept();
    let after = '';
    const note = h('div', { role: 'status' });
    const go = btn('Start', () => {
      const text = box.value;
      if (!who) return;
      const open = c.duo(kind, who.first.id, who.other?.id ?? null, text, (why, late) => {
        const here = sheet?.name === 'duo' && box.isConnected;
        if (why === null && !late) {
          if (kept() === text) keepAs('');
          if (here) shut();
          return tabFill();
        }
        after = late ? LATE : why!;
        here ? duoFill() : say(after);
      });
      if (open) after = '';
      duoFill();
    }, '.gold.full1') as HTMLButtonElement;
    box.addEventListener('input', () => {
      keepAs(box.value);
      after = '';
      duoFill();
    });
    duoFill = (): void => {
      const stop = !c.live ? "The PC can't be reached. Your words are kept here." : !c.windowOpen ? "Kaava's window is closed on the PC. Open it there first." : !who || !c.tab(who.first.id)?.alive ? 'That chat is gone.' : notADuo(box.value);
      const words = stop ?? after;
      fill(note, words, () => (words ? [h('p.gnote', null, words)] : []));
      go.disabled = stop !== null || c.pairing || !box.value.trim();
      go.textContent = c.pairing ? 'Starting…' : 'Start';
    };
    duoFill();
    return [DUO[kind].name, [who ? h('p.gfrom', null, `${duoSub(kind, who.first.kind as Agent, who.critic)}.`) : h('div'), box, note, go], 'gift'];
  }
  /** How it goes, in the PC's words, with Stop; or how it ended. */
  function duoCards(tabs: Tab[]): Array<{ key: string; at: number | null; make: () => HTMLElement }> {
    return c.duos(tabs.map((t) => t.id)).map((d) => {
      const words = duoLine(d, c.windowOpen);
      const stop = d.on && c.live && c.windowOpen;
      return { key: `u${d.run}${d.on}${stop}${words}`, at: d.on ? null : d.at, make: () => h(`div.bit.now.duo${d.on ? '' : '.over'}`, { role: 'status' }, h('i'), h('span', null, words), stop ? h('button.plain', { type: 'button', 'aria-label': `Stop: ${d.words}`, onclick: () => c.stopDuo(d.run) }, 'Stop') : null) };
    });
  }

  // ---- a chat or a terminal ----
  /** Makes `id` the tab shown. */
  function enter(id: number): void {
    const t = c.tab(id)!;
    tabId = id;
    visit += 1;
    starting = null;
    const l = look();
    Object.assign(l, { more: false, direct: false, stick: true, armed: Date.now() + 500 });
    if (!l.chosen) l.view = c.shells.get(id) ? 'read' : 'screen';
    fitted = false;
    c.view(id);
    c.sawTab(id);
    if (t.kind !== 'shell') keep(projectOf(id), t);
  }
  /** An agent with no conversation the PC can tell: just started, or asking before it begins. Its screen says more. */
  const bare = (t: Tab): boolean => !chatOf(t.id) && ((t.state === null && !c.tasks().some((x) => x.lead === t.id) && c.duos([t.id]).length === 0) || (c.screen?.id === t.id && t.mark !== 'need' && c.menu() !== null));
  /** The screen itself is shown: a chat's terminal, a terminal without its commands, an agent just begun. */
  const onScreen = (): boolean => {
    if (top().v === 'term') return true;
    if (starting) return true;
    const t = c.tab(tabId);
    if (!t || isBoth() || t.mark === 'need') return false;
    return t.kind === 'shell' ? look().view === 'screen' : bare(t);
  };
  let fitted = false;
  const land = (): boolean => app.classList.contains('land');
  const q = <T extends HTMLElement>(s: string): T => view.querySelector<T>(s)!;
  function cell(): number {
    probe.style.font = `400 ${GRID[gridStep][0]}px/1 ${getComputedStyle(app).getPropertyValue('--mono')}`;
    return probe.getBoundingClientRect().width / 20;
  }
  /** The grid this phone shows with its keyboard closed. */
  function phoneSize(): [number, number] {
    const mid = view.querySelector<HTMLElement>('.tmid');
    const covered = fullH - app.clientHeight;
    return [Math.max(20, Math.floor(((mid?.clientWidth ?? app.clientWidth) - 16) / cell())), Math.max(8, Math.floor(((mid?.clientHeight ?? app.clientHeight - 170) + Math.max(0, covered) - 16) / GRID[gridStep][1]))];
  }
  function fit(quiet = false): void {
    if (!c.fits(tabId)) return;
    fitted = true;
    look().stick = true;
    const [cols, rows] = phoneSize();
    c.fit(tabId, cols, rows);
    if (!quiet) say(`Fitted: ${cols} columns, on the PC too, until someone uses this tab there.`);
  }
  /** A shell that may turn out to be cards: whether to fit it is settled once the PC has said. */
  let fitWaits = false;
  /** Once per visit, on Screen: when the setting says always, or nobody is at the PC. Never for a shell
   *  seen as cards: they need no fitting, and what a narrow shell prints is cut for good. */
  function autoFit(): void {
    const id = tabId;
    fitWaits = c.shellUnsaid(id);
    if (fitWaits) return;
    const ok = (): boolean => {
      const t = c.tab(id);
      return tabId === id && !fitted && inTab() && !isBoth() && onScreen() && (top().v === 'term' || look().chosen || !c.shells.get(id)) && c.fits(tabId) && !!t?.alive && t.mark !== 'need' && !c.screen?.phone;
    };
    if (!ok() || policy === 'pc') return;
    if (policy === 'phone') fit(true);
    else c.ifAway(() => ok() && fit(true));
  }

  let armedMenu: { key: string; menu: Menu } | null = null;
  const rowEls = new Map<number, { row: Row; el: HTMLElement }>();
  let drawnCell = 0;
  let held = false;
  let asked = false;

  function tabView(): void {
    const dock = h('div.dock');
    const term = top().v === 'term';
    const box = h('textarea', { rows: 1, id: 'say' }) as HTMLTextAreaElement;
    const key = (k: Key | string, words: string, label: string, only?: Kind): HTMLElement => h(`button${words.length === 1 ? '.arrow' : ''}${only ? `.for-${only === 'shell' ? 'shell' : 'agent'}` : ''}`, { type: 'button', 'aria-label': label, 'data-key': k, onclick: (e: Event) => press(k, e.currentTarget as HTMLElement) }, h('span', null, words));
    dock.append(
      h('div.noteat'),
      h('div.keys', { role: 'group', 'aria-label': 'Keys' }, ...KEYS.map(([k, w, l, only]) => key(k, w, l, only)), h('button.all', { type: 'button', 'aria-label': 'More keys', onclick: () => ((look().more = !look().more), look().more && box.blur(), tabFill(), sizeUp()) }, icon('dots'))),
      h('div.more', null, ...MORE.map(([k, w, l, only]) => key(k, w, l, only)), h('button.wide', { type: 'button', onclick: () => send(false) }, 'Insert without Enter'), h('button.wide.dir', { type: 'button', onclick: direct }, 'Type directly')),
      h('div.box', null, h('div.tray', { hidden: true }), box,
        h('div.tools', null,
          h('button.ib.add', { type: 'button', 'aria-label': 'Add', onclick: () => show('add') }, icon('plus')),
          h('button.ib.pic', { type: 'button', 'aria-label': 'Add photos or a video', onclick: () => picker.click() }, icon('photo')),
          h('button.to', { type: 'button', onclick: () => show('to') }, h('span'), icon('open')),
          h('span.sp'),
          h('button.send', { type: 'button', onclick: () => (stopping().length > 0 ? stop() : send()) }, h('span', null, icon('up'))),
        )),
    );
    const head = h(
      'header.head',
      null,
      h('button.ib.back', { type: 'button', onclick: back }, icon('back'), h('i.dot')),
      term ? h('div.name', null, h('b'), h('span.sub')) : h('button.name', { type: 'button', onclick: () => Date.now() - swiped > 300 && show('chats') }, h('b'), h('span.sub')),
      h('button.ib.opt', { type: 'button', 'aria-label': 'More', onclick: () => show('more') }, icon('dots')),
    );
    const sides = h('div.side', { role: 'group', 'aria-label': 'Whose chat' }, ...(['both', ...AGENTS] as Side[]).map((x) => h('button', { type: 'button', 'data-side': x, onclick: () => toSide(x) }, x === 'both' ? 'Together' : PROGRAM[x])));
    view.replaceChildren(head, sides, h('div.off'), h('div.tmid', null, h('div.term', { role: 'group', tabindex: 0, 'aria-label': 'Screen' }, h('div.grid', null, h('div.cur'))), h('div.read', { tabindex: 0 }), h('div.pills')), h('div.askat'), dock);
    rowEls.clear();
    box.value = isBoth() ? boxOf().draft : (c.drafts.get(tabId) ?? '');
    box.addEventListener('input', (e) => typed(e as InputEvent));
    box.addEventListener('paste', (e) => {
      const files = [...(e.clipboardData?.files ?? [])].filter((f) => f.type.startsWith('image/'));
      if (files.length === 0 || q('.pic').hidden) return;
      e.preventDefault();
      void addPhotos(files);
    });
    box.addEventListener('compositionend', () => look().direct && typed(null));
    box.addEventListener('focus', () => ((look().more = false), tabFill(), kb(true)));
    box.addEventListener('blur', () => (kb(false), setTimeout(tabFill, 250)));
    box.addEventListener('keydown', hardware);
    const screen = q('.term');
    screen.addEventListener('scroll', () => {
      const l = look();
      l.stick = screen.scrollTop + screen.clientHeight >= screen.scrollHeight - 30;
      const s = c.screen;
      // The oldest row kept is in sight: ask for what is above it, once.
      if (s && !l.stick && screen.scrollTop < 60 && s.history < HISTORY_MOST && !s.alt && s.version > 0) c.view(s.id, HISTORY_MOST, true);
      pills();
    }, { passive: true });
    q('.read').addEventListener('scroll', () => pills(), { passive: true });
    drag(screen);
    // Swipe the title sideways for the project's next chat; never from the edge, which is the phone's own Back.
    let x0: number | null = null;
    head.addEventListener('pointerdown', (e) => (x0 = e.clientX > 30 && innerWidth - e.clientX > 30 ? e.clientX : null));
    head.addEventListener('pointerup', (e) => {
      const d = x0 === null ? 0 : e.clientX - x0;
      x0 = null;
      const all = tabsOf(here());
      if (term || Math.abs(d) <= 60 || all.length < 2) return;
      swiped = Date.now();
      c.pair = [];
      open(all[(all.findIndex((t) => t.id === tabId) + (d < 0 ? 1 : -1) + all.length) % all.length].id);
    });
    asked = false;
    armedMenu = null;
    drawnChat = drawnShell = null;
    tabFill(true);
  }
  let swiped = 0;
  /** What the switch does: an agent that asks in a chat not shown brings that one. */
  function toSide(to: Side): void {
    const p = here();
    if (!p || (to === side() && !asksAside(p, to))) return;
    if (to !== 'both' && asksAside(p, to)) picked.set(p.id + to, chatFor(p, to, true)!.id);
    turn(to);
  }
  /** That agent asks, and its question is not on the screen. */
  const asksAside = (p: Project, a: Side): boolean => a !== 'both' && tabsOf(p).some((t) => t.kind === a && t.mark === 'need' && !shownTabs().some((s) => s.id === t.id));
  /** Shows a tab's own terminal, above its chat. */
  const toTerm = (id: number): void => {
    shut();
    const t = c.tab(id);
    if (t?.kind !== 'shell') return push({ v: 'term', id });
    Object.assign(look(), { view: look().view === 'read' ? 'screen' : 'read', chosen: true, stick: true });
    tabFill(true);
    autoFit();
  };
  /**
   * A full screen program keeps no history here: it scrolls itself. A finger drawn up or down its
   * screen is told to it, line by line, and glides on a little when let go, as a page does.
   */
  function drag(term: HTMLElement): void {
    let [x0, y0, y, at, speed, rest, glide] = [0, 0, 0, 0, 0, 0, 0];
    let own: boolean | null = null;
    const tell = batch(() => tabId, (id, n) => c.scroll(id, n), (f) => setTimeout(f, 50));
    const move = (px: number): void => {
      rest += px;
      const lh = GRID[gridStep][1];
      const n = Math.trunc(rest / lh);
      rest -= n * lh;
      tell(-n);
    };
    // The row under the finger is drawn anew as the screen moves, and what is told to a row taken away
    // never reaches the terminal: the row passes it on itself.
    const passOn = (from: EventTarget | null): void => {
      const on = (e: Event): void => {
        if (!term.contains(from as Node)) e.type === 'touchmove' ? moved(e as TouchEvent) : e.type === 'touchend' && ended(e as TouchEvent);
        if (e.type !== 'touchmove') for (const k of KINDS) from!.removeEventListener(k, on);
      };
      const KINDS = ['touchmove', 'touchend', 'touchcancel'];
      if (from !== term) for (const k of KINDS) from?.addEventListener(k, on, { passive: false });
    };
    term.addEventListener('touchstart', (e) => {
      passOn(e.target);
      cancelAnimationFrame(glide);
      [x0, y0, y, at, speed, rest] = [e.touches[0].clientX, e.touches[0].clientY, e.touches[0].clientY, e.timeStamp, 0, 0];
      own = e.touches.length === 1 ? null : false;
    }, { passive: true });
    const moved = (e: TouchEvent): void => {
      if (own === false || !c.screen?.alt || e.touches.length !== 1 || !getSelection()?.isCollapsed) return;
      const [nx, ny] = [e.touches[0].clientX, e.touches[0].clientY];
      if (own === null) {
        if (Math.max(Math.abs(nx - x0), Math.abs(ny - y0)) < 6) return;
        // Sideways, or while there is more of a tall screen to see: the page's own scrolling.
        const room = ny > y0 ? term.scrollTop > 0 : term.scrollTop + term.clientHeight < term.scrollHeight - 1;
        own = Math.abs(ny - y0) > Math.abs(nx - x0) && !room;
        if (!own) return;
      }
      if (e.cancelable) e.preventDefault();
      const dt = Math.max(1, e.timeStamp - at);
      speed = 0.6 * ((ny - y) / dt) + 0.4 * speed;
      move(ny - y);
      [y, at] = [ny, e.timeStamp];
    };
    term.addEventListener('touchmove', moved, { passive: false });
    const ended = (e: TouchEvent): void => {
      if (!own || e.timeStamp - at > 80) return;
      let was = performance.now();
      const step = (now: number): void => {
        const dt = Math.min(40, now - was);
        was = now;
        speed *= 0.95 ** (dt / 16);
        if (Math.abs(speed) < 0.06 || !term.isConnected || !c.live) return;
        move(speed * dt);
        glide = requestAnimationFrame(step);
      };
      if (smooth) glide = requestAnimationFrame(step);
    };
    term.addEventListener('touchend', ended, { passive: true });
  }

  function tabFill(jump = false): void {
    if (!inTab() || !view.querySelector('.term')) return;
    const v = top();
    const p = here();
    if (v.v === 'tab' && !starting && c.conn === 'live') {
      const has = PAIR.map((a) => chatFor(p, a));
      // One of the two was closed, or the chat that was missing is there: the view follows.
      if (v.side === 'both' && (c.pair.length !== 2 || c.pair.some((id) => !c.tab(id)))) {
        if (!has[0] && !has[1]) return back();
        return arrive();
      }
      if (v.side !== 'both' && tabId === 0 && chatFor(p, v.side)) return arrive();
    }
    const end = q('.read');
    atEnd = !end.hidden && end.scrollTop + end.clientHeight >= end.scrollHeight - 60;
    if (isBoth()) tabId = c.askers()[0] ?? targets()[0]?.id ?? c.pair[0];
    const t = c.tab(tabId);
    const l = look();
    if (!t && !starting && tabId !== 0) {
      // It is gone (closed here or at the PC).
      if (c.conn === 'live') {
        leave();
        back();
      }
      return;
    }
    // An agent begun in a terminal, or ended there: it is a chat now, or a terminal again.
    if (v.v === 'tab' && v.side !== 'both' && t && t.kind !== v.side) {
      v.side = t.kind;
      keep(p, t);
    }
    const both = isBoth();
    const kind = t?.kind ?? starting?.kind ?? ((v as { side: Kind }).side);
    const need = t?.mark === 'need';
    const shown = shownTabs();
    if (document.visibilityState === 'visible') for (const s of shown) c.sawTab(s.id);
    const waits = c.needs().filter((x) => !shown.some((s) => s.id === x.id));
    const mine = waits.filter((x) => tabsOf(p).some((y) => y.id === x.id));
    const others = waits.length - mine.length;
    // Those the switch marks are not said twice.
    const inside = mine.filter((x) => v.v !== 'tab' || v.side === 'both' || v.side === 'shell' || x.kind === v.side).length;
    q('.back .dot').hidden = others === 0;
    q('.back').setAttribute('aria-label', `Back${others > 0 ? `. ${others} more ${others > 1 ? 'need' : 'needs'} you` : ''}`);
    const title = p?.name ?? t?.project ?? '';
    const sub = v.v === 'term' ? `${kind === 'shell' ? (t?.name ?? '') : `${PROGRAM[kind]}'s`} terminal` : both ? 'Claude and Codex' : (t?.name ?? 'New chat');
    const chats = v.v !== 'term';
    fill(q('.name b'), `${title}/${chats}/${inside}`, () => [h('span', null, title), chats ? icon('open') : null, chats && inside > 0 ? h('i.dot') : null]);
    q('.name .sub').textContent = sub;
    if (chats) q('.name').setAttribute('aria-label', `${title}, ${sub}. All chats${inside > 0 ? `. ${inside} more ${inside > 1 ? 'need' : 'needs'} you` : ''}`);
    // The switch: for a project with an agent in it.
    const agents = AGENTS.filter((a) => chatFor(p, a) || starting?.kind === a);
    const pair = PAIR.every((a) => agents.includes(a));
    q('.side').hidden = v.v !== 'tab' || kind === 'shell' || agents.length === 0;
    for (const b of view.querySelectorAll<HTMLButtonElement>('.side button')) {
      const x = b.dataset.side as Side;
      b.setAttribute('aria-pressed', String(v.v === 'tab' && v.side === x));
      // Of an agent that is seldom here, only once it has a chat.
      b.hidden = x !== 'both' && x !== 'shell' && !PAIR.includes(x) && !agents.includes(x);
      b.disabled = x === 'both' && !pair;
      const asks = !!p && asksAside(p, x);
      b.classList.toggle('asks', asks);
      b.setAttribute('aria-label', x === 'both' ? (!pair ? 'Together, once Claude and Codex both have a chat' : 'Together') : `${PROGRAM[x]}${asks ? ', needs you' : ''}`);
    }
    fill(q('.off'), `${c.conn}${c.asOf}`, () => [strip()]);
    // A shell is its commands, except while one of them has the whole screen.
    if (kind === 'shell' && !l.chosen && shellOf()) l.view = whole() ? 'screen' : 'read';
    const reading = !onScreen();
    q('.term').hidden = reading;
    q('.read').hidden = !reading;
    q('.tmid').classList.toggle('stale', c.conn !== 'live');
    if (fitWaits && !c.shellUnsaid(tabId)) autoFit();
    card(v.v === 'term' ? null : t);
    dockFill(t, kind);
    if (reading) read(t);
    else grid(jump);
    pills();
    if (need !== wasNeed) requestAnimationFrame(place);
    wasNeed = need;
  }
  let wasNeed = false;
  /** The chat was at its end before a question or the keys took some of its room. */
  let atEnd = false;

  /** Only rows that changed are touched, and none while text is selected in the screen. */
  function grid(jump: boolean): void {
    const s = c.screen;
    const g = q('.grid');
    const term = q('.term');
    const sel = getSelection();
    held = !jump && !!sel && !sel.isCollapsed && g.contains(sel.anchorNode);
    if (held) return;
    if (!s || s.version === 0) {
      rowEls.clear();
      g.replaceChildren(h('div.cur', { hidden: true }), h('p.wait', null, 'Loading the screen…'));
      return;
    }
    const w = cell();
    if (w !== drawnCell || g.querySelector('.wait')) {
      rowEls.clear();
      g.replaceChildren(h('div.cur'));
      drawnCell = w;
    }
    g.style.width = `${Math.ceil(s.cols * w)}px`;
    const order = [...s.lines.keys()].filter((at) => at < s.top + s.rows).sort((a, b) => a - b);
    const keep = new Set(order);
    const from = term.scrollHeight;
    let gone = 0;
    for (const [at, e] of rowEls) {
      if (keep.has(at)) continue;
      e.el.remove();
      rowEls.delete(at);
      gone += 1;
    }
    let after: Element = g.querySelector('.cur')!;
    for (const at of order) {
      const row = s.lines.get(at)!;
      let e = rowEls.get(at);
      if (!e || e.row !== row) {
        const el = rowEl(row, w);
        if (e) e.el.replaceWith(el);
        rowEls.set(at, (e = { row, el }));
      }
      if (after.nextElementSibling !== e.el) after.after(e.el);
      after = e.el;
    }
    const cur = g.querySelector<HTMLElement>('.cur')!;
    cur.hidden = !s.cursor;
    if (s.cursor) {
      const lh = GRID[gridStep][1];
      const y = order.length - s.rows + s.cursor[1];
      Object.assign(cur.style, { width: `${w}px`, height: `${lh}px`, transform: `translate(${s.cursor[0] * w}px, ${y * lh}px)` });
    }
    if (jump || look().stick) term.scrollTop = term.scrollHeight;
    // Rows added above while reading back: what was being read stays where it was.
    else if (gone === 0 && s.history >= HISTORY_MOST && term.scrollTop < 60 && term.scrollHeight > from) term.scrollTop += term.scrollHeight - from;
    if (jump) term.scrollLeft = 0;
  }

  const allRows = (): Row[] => (c.screen ? [...c.screen.lines.entries()].filter(([at]) => at < c.screen!.top + c.screen!.rows).sort((a, b) => a[0] - b[0]).map(([, r]) => r) : []);
  function read(t: Tab | null): void {
    const el = q('.read');
    const s = c.screen?.id === tabId ? c.screen : null;
    const near = !el.dataset.k || el.scrollTop + el.clientHeight >= el.scrollHeight - 30;
    const need = t?.mark === 'need';
    const shown = shownTabs();
    const ones = shown.flatMap((x): One[] => {
      const chat = x.kind === 'shell' ? null : chatOf(x.id);
      return chat ? [{ tab: x.id, chat }] : [];
    });
    const chat = need && land() ? false : ones.length > 0;
    el.classList.toggle('over', need && !land() && !chat);
    const shell = t?.kind === 'shell' ? shellOf() : null;
    el.classList.toggle('chatting', chat || !!shell);
    if (chat) return ((drawnShell = null), chatFill(el, shown, ones));
    drawnChat = null;
    if (shell) return shellFill(el, shell);
    drawnShell = null;
    const wrapped = (rows: Row[]): HTMLElement => h('div.rtext', null, ...hanging(joinRows(rows, s?.cols).trim()));
    const m = need && s ? c.menu() : null;
    const answer = isBoth() ? null : c.answers.get(tabId);
    const byAnswer = !need && t?.kind !== 'shell' && !!answer;
    // Nothing has been said here yet, as far as the PC knows; or the PC has yet to say.
    const fresh = !need && !byAnswer && t?.kind !== 'shell' && (isBoth() || !t || (!c.sent.has(tabId) && (answer === undefined || c.chats.get(tabId) === undefined || t.mark !== 'done')));
    if (fresh) {
      const waits = c.live && shown.some((x) => c.chats.get(x.id) === undefined && c.answers.get(x.id) === undefined);
      const name = here()?.name ?? 'this project';
      const kind = side();
      const duos = waits ? [] : duoCards(shown);
      const cards = waits ? [] : [...duos, ...taskCards(shown)];
      fill(el, `f${t?.id}/${name}/${waits}/${c.live}/${kind}/${cards.map((x) => x.key).join()}`, () => [
        duos.length > 0 ? null : h('div.hint', null,
          h('p', null, waits ? 'Loading…' : `Say what you want done in ${name}.`),
          !t && kind !== null && kind !== 'both' ? btn(`Start ${PROGRAM[kind]}`, () => start(here()!.id, kind), '.gold', !c.live || !here()?.id) : null),
        ...cards.map((x) => x.make()),
      ]);
      return;
    }
    const key = byAnswer ? `a${answer.at}${answer.text.length}${t?.mark === 'work'}` : `s${s?.id}/${s?.version}/${need}/${m?.top}/${land()}/${t?.kind}`;
    const at = el.scrollTop;
    const drew = fill(el, key, () => {
      if (byAnswer)
        return [
          h(
            'div.in',
            null,
            h('div.rsrc', null, `${PROGRAM[t!.kind]}'s last answer${answer.at ? ` · ${hhmm(answer.at)}` : ''}${t!.mark === 'work' ? ' · working on the next one' : ''}`),
            answer.prompt ? h('div.ruser', null, 'You: ', ...inlineText(answer.prompt)) : null,
            answerEl(answer.text),
            answer.cut ? h('p.rsrc', null, 'The rest is on the PC: it is too long to send whole.') : null,
          ),
        ];
      if (!s || s.version === 0) return [h('div.in', null, h('div.rsrc', null, 'Loading the screen…'))];
      const rows = allRows();
      const above = rows.length - s.rows;
      if (need) {
        const before = rows.slice(Math.max(0, above - 40), m ? above + m.top : land() ? undefined : Math.max(0, rows.length - 18)).filter((r) => !/^\s*[─━═]{8,}\s*$/.test(rowText(r)));
        const any = before.some((r) => rowText(r).trim() !== '');
        return [
          h(
            'div.in',
            null,
            any ? h('div.rsrc', null, m || !land() ? 'Before the question' : 'The screen, wrapped') : null,
            any ? h('div.before', null, ...joinRows(before, s.cols).trim().split(/\n\s*\n/).map((x) => wordsEl(x))) : null,
            land() && m ? h('div.rq', null, h('div.rsrc', null, 'The question'), ...questionEls(m)) : null,
          ),
        ];
      }
      return [h('div.in', null, h('div.rsrc', null, t?.kind === 'shell' ? "The screen's text, wrapped to this phone" : "No finished answer yet. This is the screen's text, wrapped to this phone."), wrapped(rows))];
    });
    if (!drew) return;
    el.scrollTop = need || (!byAnswer && near) ? el.scrollHeight : byAnswer ? 0 : at;
    const question = el.querySelector<HTMLElement>('.rq');
    if (question) el.scrollTop = Math.min(el.scrollTop, question.offsetTop - el.offsetTop);
  }

  // ---- a shell's commands ----
  const shellOf = (): Shell | null => (tabId > 0 && c.tab(tabId)?.kind === 'shell' ? (c.shells.get(tabId) ?? null) : null);
  /** Its running command has the whole screen. */
  const whole = (): boolean => {
    const x = shellOf()?.commands.at(-1);
    return !!x && x.ended === null && x.screen;
  };
  let drawnShell: { tab: number; run: string; parts: Map<number, { key: string; el: HTMLElement }> } | null = null;
  /** Only cards that changed are drawn again, and none while text in them is selected. */
  function shellFill(el: HTMLElement, sh: Shell): void {
    const fresh = !drawnShell || drawnShell.tab !== tabId || drawnShell.run !== sh.run || !el.querySelector('.cmds');
    const sel = getSelection();
    if (!fresh && sel && !sel.isCollapsed && el.contains(sel.anchorNode)) return;
    if (fresh) {
      delete el.dataset.k;
      el.replaceChildren(h('div.in.cmds', { role: 'log', 'aria-label': 'Commands' }));
      drawnShell = { tab: tabId, run: sh.run, parts: new Map() };
    }
    const list = el.querySelector<HTMLElement>('.cmds')!;
    const parts = drawnShell!.parts;
    // A command begun since is what is looked at now, wherever this was scrolled to.
    const newest = sh.commands.at(-1)?.n ?? -1;
    const near = fresh || (parts.size > 0 && !parts.has(newest)) || atEnd;
    const id = tabId;
    const have = new Set(sh.commands.map((x) => x.n));
    for (const [n, p] of parts) if (!have.has(n)) (p.el.remove(), parts.delete(n));
    list.querySelector('.none')?.remove();
    if (sh.commands.length === 0) list.append(h('p.rsrc.none', null, 'Commands you run here show up as cards.'));
    let after: Element | null = null;
    sh.commands.forEach((x, i) => {
      const last = i === sh.commands.length - 1;
      const name = `x${id}/${sh.run}/${x.n}`;
      const before = sh.commands[i - 1]?.folder ?? null;
      const key = [x.version, last, opened.has(name), before, x.ended === null ? ago(x.at) + Math.floor((Date.now() - x.at) / 1000) : ''].join('/');
      let p = parts.get(x.n);
      if (p?.key !== key) {
        const to = commandEl(x, {
          most: last ? 14 : 6,
          open: opened.has(name),
          before,
          now: Date.now(),
          unfold: () => (opened.add(name), tabFill()),
          reuse: (line) => {
            const box = q<HTMLTextAreaElement>('#say');
            box.value = line;
            box.dispatchEvent(new Event('input'));
            box.focus({ preventScroll: true });
          },
          terminal: () => (Object.assign(look(), { view: 'screen', chosen: true }), tabFill(true), autoFit()),
        });
        // A listing moved sideways stays where it was.
        const side = p?.el.querySelector('.printed')?.scrollLeft ?? 0;
        if (p) p.el.replaceWith(to);
        parts.set(x.n, (p = { key, el: to }));
        if (after ? after.nextElementSibling !== to : list.firstElementChild !== to) after ? after.after(to) : list.prepend(to);
        if (side) to.querySelector('.printed')!.scrollLeft = side;
      }
      after = p.el;
    });
    // The prompt as it stands: the arrows and Tab change it, and so does someone at the PC.
    const at = sh.commands.at(-1)?.ended === null ? '' : promptLine(c.screen);
    let line = list.querySelector('.atp');
    if (!at) line?.remove();
    else {
      if (!line) line = h('p.atp', { 'aria-label': 'The prompt' });
      if (line.textContent !== at) line.textContent = at;
      if (list.lastElementChild !== line) list.append(line);
    }
    if (near) el.scrollTop = el.scrollHeight;
  }

  // ---- the conversation ----
  /** A tab's chat, once there is something in it. */
  const chatOf = (id: number): Chat | null => {
    const x = id > 0 ? c.chats.get(id) : null;
    return x && (x.items.length > 0 || c.sent.has(id)) ? x : null;
  };
  /** Send is Stop for those at work, while nothing is written. */
  const stopping = (): Tab[] => (c.live && top().v === 'tab' && !onScreen() && !look().direct && !q<HTMLTextAreaElement>('#say').value.trim() ? targets().filter((t) => t.kind !== 'shell' && t.mark === 'work' && !c.sending(t.id)) : []);
  const stop = (): void => stopping().forEach((t) => c.key(t.id, 'esc', `Asked ${isBoth() ? PROGRAM[t.kind] : t.name} to stop`));
  /** The calls and messages opened by hand. */
  const opened = new Set<string>();
  let drawnChat: { of: string; parts: Array<{ key: string; el: HTMLElement }> } | null = null;
  const fold = (key: string, el: HTMLElement): HTMLElement => {
    const d = el as HTMLDetailsElement;
    d.open = opened.has(key);
    d.addEventListener('toggle', () => (d.open ? opened.add(key) : opened.delete(key)));
    return d;
  };
  const asking = (id: number): boolean => c.tab(id)?.mark === 'need';
  const callEl = (x: Call, id: number): HTMLElement => {
    const more = callMore(x);
    // Show a single edit path in its diff header. Until the details arrive, keep the original path.
    const isEditPath = more && !more.includes('\n') && /^(Edit|Write|MultiEdit|NotebookEdit|apply_patch)$/.test(x.tool);
    const line = [h('span.cw', null, callWords(x)), x.state === 'failed' ? h('span.cf', null, 'failed') : x.state === 'open' ? h('span.co', null, asking(id) ? 'waiting for you' : 'running') : null];
    if (!more && !c.canStep) return h('div.call', null, h('div.cl', null, ...line));
    const el = fold(x.id, h('details.call', null, h('summary', null, ...line, icon('fold')), more ? h(isEditPath ? 'pre.edit-path' : 'pre', { tabindex: 0 }, more) : null));
    if (c.canStep) {
      const key = c.stepKey(id, x.id, x.state);
      const out = stepEl(c.steps.get(key), x.state === 'open');
      out.dataset.step = key;
      hideRepeatedPath(el, c.steps.get(key));
      out.dataset.open = x.state === 'open' ? '1' : '';
      out.dataset.wait = c.steps.get(key) === undefined ? '1' : '';
      el.append(out);
      const ask = (): void => c.askStep(id, x.id, x.state);
      el.addEventListener('toggle', () => (el as HTMLDetailsElement).open && ask());
      if ((el as HTMLDetailsElement).open) ask();
    }
    return el;
  };
  function hideRepeatedPath(el: HTMLElement, step: Step | null | undefined): void {
    const path = el.querySelector<HTMLElement>('pre.edit-path');
    if (path) path.hidden = step?.changes.length === 1 && step.changes[0].path === path.textContent;
  }
  /** Opened calls the PC has answered for since. */
  const stepsFill = (list: HTMLElement): void => {
    for (const out of list.querySelectorAll<HTMLElement>('.out[data-wait="1"]')) {
      const s = c.steps.get(out.dataset.step!);
      if (s === undefined) continue;
      out.replaceChildren(...stepEl(s, out.dataset.open === '1').childNodes);
      hideRepeatedPath(out.parentElement!, s);
      out.dataset.wait = '';
    }
  };
  const bitEl = (l: Extract<Line, { kind: 'bit' }>, key: string, both: boolean): HTMLElement => {
    const b = l.bit;
    const who = both && l.named ? speaker(l.tab) : null;
    if (b.kind === 'said') return h('div.bit.said-by', null, who, answerEl(b.text));
    if (b.kind === 'noted') return h('div.bit.noted', null, who, ...inlineText(b.text));
    if (b.kind === 'you') {
      const long = b.text.length > 700 || b.text.split('\n').length > 12;
      const el = h(`div.bit.you${long && !opened.has(key) ? '.long' : ''}`, null, h('div.bub', null, h('span.sr', null, 'You: '), b.pics > 0 ? h('span.pics', null, icon('photo'), picsWords(b.pics)) : null, ...inlineText(b.text)));
      if (long && !opened.has(key)) {
        const all = h('button.plain', { type: 'button', onclick: () => (opened.add(key), el.classList.remove('long'), all.remove()) }, 'Show all');
        el.append(all);
      }
      if (both) el.append(h('small', null, `To ${toWords(l.to)}`));
      return el;
    }
    if (b.calls.length === 1) return h('div.bit.did', null, who, callEl(b.calls[0], l.tab));
    const failed = b.calls.filter((x) => x.state === 'failed').length;
    const open = b.calls.some((x) => x.state === 'open') && asking(l.tab);
    return h('div.bit.did', null, who, fold(`g${b.calls[0].id}`, h('details.call.many', null, h('summary', null, h('span.cw', null, sumWords(b.calls)), failed > 0 ? h('span.cf', null, `${failed} failed`) : open ? h('span.co', null, 'waiting for you') : null, icon('fold')), h('div.calls', null, ...b.calls.map((x) => callEl(x, l.tab))))));
  };
  const speaker = (tab: number): HTMLElement => {
    const kind = c.tab(tab)?.kind ?? 'shell';
    return h(`div.who.a-${kind}`, null, PROGRAM[kind]);
  };
  const toWords = (to: number[]): string => (to.length > 1 ? 'both' : PROGRAM[c.tab(to[0])?.kind ?? 'shell']);
  /** Only what changed is drawn again: what is open, selected or being read stays. */
  function chatFill(el: HTMLElement, tabs: Tab[], ones: One[]): void {
    const both = isBoth();
    const of = ones.map((o) => `${o.tab}/${o.chat.conv}`).join();
    const fresh = !drawnChat || drawnChat.of !== of || !el.querySelector('.chat');
    if (fresh) {
      delete el.dataset.k;
      el.replaceChildren(h('div.in.chat', { role: 'log', 'aria-label': `Conversation with ${tabs.map((t) => PROGRAM[t.kind]).join(' and ')}` }));
      drawnChat = { of, parts: [] };
    }
    const near = atEnd;
    const list = el.querySelector<HTMLElement>('.chat')!;
    const want: Array<{ key: string; make: () => HTMLElement }> = [];
    const all = merged(ones, both ? c.rounds : []);
    const duos = duoCards(tabs);
    // One that is over stands where it ended.
    const over = duos.filter((d) => d.at !== null).sort((a, b) => a.at! - b.at!);
    let before: number | null = null;
    for (const l of all) {
      while (over.length > 0 && l.kind === 'bit' && l.at !== null && l.at > over[0].at!) want.push(over.shift()!);
      if (l.kind === 'more') {
        const can = c.canEarlier(l.tab);
        const whose = both ? ` from ${PROGRAM[c.tab(l.tab)?.kind ?? 'shell']}` : '';
        want.push({ key: `more${l.tab}${can}`, make: () => (can ? h('button.plain.earlier', { type: 'button', onclick: () => c.earlier(l.tab) }, `Show earlier${whose}`) : h('p.rsrc.earlier', null, `${both ? `What ${PROGRAM[c.tab(l.tab)?.kind ?? 'shell']} said before this` : 'The rest'} is on the PC.`)) });
        continue;
      }
      const b = l.bit;
      if (b.kind !== 'did' && b.at !== null) {
        const at = b.at;
        if (b.kind === 'you' && (before === null || at - before > PAUSE_MS)) want.push({ key: `t${at}`, make: () => h('p.rsrc.time', null, stamp(at)) });
        before = at;
      }
      const key = `${l.tab}${l.named ? '!' : ''}${l.to.length}` + (b.kind === 'did' ? `d${b.calls.map((x) => x.id + x.state).join()}${asking(l.tab) && b.calls.some((x) => x.state === 'open')}` : `${b.kind}${b.at ?? l.n}/${b.text.length}/${b.text.slice(0, 40)}`);
      want.push({ key, make: () => bitEl(l, key, both) });
    }
    const end = all[all.length - 1];
    const last = end?.kind === 'bit' && end.bit.kind === 'said' ? end.bit : null;
    // The answer it ended on, to take along.
    if (last && tabs.every((t) => t.mark !== 'work') && last.text.length > 60) want.push({ key: `c${last.at}/${last.text.length}`, make: () => copyEl('.cpa', '', () => last.text, 'Copy answer') });
    // Sent, but not taken up: it is waiting its turn, or was no message (a menu's answer).
    const told = new Set<unknown>();
    for (const t of tabs)
      for (const s of c.sent.get(t.id) ?? []) {
        if (t.mark !== 'work' && Date.now() - s.at >= 10_000) continue;
        const r = both ? c.rounds.find((x) => x.text === s.text && x.tabs.size > 1 && x.tabs.has(t.id)) : undefined;
        // To both: once, and not at all when the other has it in its conversation.
        if (r && (told.has(r) || all.some((l) => l.kind === 'bit' && l.bit.kind === 'you' && l.to.length > 1 && l.bit.text.trim() === r.text.trim() && (l.at ?? 0) > r.tabs.get(l.tab)!))) continue;
        if (r) told.add(r);
        const got = r ? [...r.tabs.keys()] : [t.id];
        const to = both ? `To ${toWords(got)}` : 'Sent';
        const work = got.some((id) => c.tab(id)?.mark === 'work');
        want.push({ key: `w${t.id}/${s.at}/${work}${to}`, make: () => h('div.bit.you.wait-its-turn', null, h('div.bub', null, s.pics > 0 ? h('span.pics', null, icon('photo'), picsWords(s.pics)) : null, s.text), h('small', null, work ? (both ? `${to} · waits to be read` : `${to}. It reads this when it can.`) : to)) });
      }
    want.push(...over, ...taskCards(tabs), ...duos.filter((d) => d.at === null));
    for (const t of tabs) {
      if (t.mark !== 'work') continue;
      const own = bits(c.chats.get(t.id)?.items ?? []);
      const tail = own[own.length - 1];
      // One call alone already says it is running, in its own line.
      const now = tail?.kind === 'did' && tail.calls.length > 1 ? tail.calls.filter((x) => x.state === 'open').pop() : undefined;
      const words = `${PROGRAM[t.kind]} is working${t.since > 0 && ago(t.since) !== 'now' ? ` · ${ago(t.since)}` : ''}${now ? ` · ${callWords(now)}` : ''}`;
      want.push({ key: `now${words}`, make: () => h('div.bit.now', { role: 'status' }, h('i'), h('span', null, words)) });
    }
    stepsFill(list);
    const parts = drawnChat!.parts;
    let same = 0;
    while (same < parts.length && same < want.length && parts[same].key === want[same].key) same += 1;
    // More was put before: what is being read keeps its place.
    const fromEnd = el.scrollHeight - el.scrollTop;
    const grewAbove = !fresh && same === 0 && parts.length > 0 && !near;
    if (same < parts.length || same < want.length) {
      for (const p of parts.splice(same)) p.el.remove();
      for (const w of want.slice(same)) {
        const x = w.make();
        parts.push({ key: w.key, el: x });
        list.append(x);
      }
    }
    if (fresh) {
      el.scrollTop = el.scrollHeight;
      // A long last answer is read from its start.
      const end = [...list.querySelectorAll<HTMLElement>('.said-by')].pop();
      const after = end?.nextElementSibling;
      if (tabs.every((t) => t.mark !== 'work') && end && (!after || after.matches('.cpa, .go')) && end.offsetHeight > el.clientHeight - 40) el.scrollTop = end.offsetTop - el.offsetTop - 12;
    } else if (near) el.scrollTop = el.scrollHeight;
    else if (grewAbove) el.scrollTop = el.scrollHeight - fromEnd;
  }

  function pills(): void {
    const s = c.screen;
    const l = look();
    const t = c.tab(tabId);
    const on = !q('.term').hidden && !!s;
    const wide = on && c.live && c.fits(tabId) && !!t?.alive && !s.phone && s.cols * cell() > q('.term').clientWidth + 8;
    const r = q('.read');
    const back = !r.hidden && r.classList.contains('chatting') && r.scrollTop + r.clientHeight < r.scrollHeight - 200;
    fill(q('.pills'), [on, held, wide, l.stick, back].join(), () =>
      !on ? [back ? h('button.pill.end', { type: 'button', 'aria-label': 'Latest', onclick: () => r.scrollTo({ top: 1e7, behavior: smooth ? 'smooth' : 'auto' }) }, icon('down')) : null] : [
        held ? h('button.pill.l', { type: 'button', onclick: () => (getSelection()?.removeAllRanges(), tabFill()) }, 'Paused while you select') : wide ? h('button.pill.l', { type: 'button', onclick: () => fit() }, icon('fit'), 'Fit phone') : null,
        !held && !l.stick ? h('button.pill.end', { type: 'button', 'aria-label': 'Latest', onclick: () => ((l.stick = true), q('.term').scrollTo({ top: 1e7 }), pills()) }, icon('down')) : null,
      ],
    );
  }

  function dockFill(t: Tab | null, kind: Kind): void {
    const l = look();
    const both = isBoth();
    const term = top().v === 'term';
    const need = t?.mark === 'need';
    const dead = !!t && !t.alive && !both;
    const to = targets();
    const box = q<HTMLTextAreaElement>('#say');
    // With no chat to write to there is only the button that starts one.
    const none = !t && !starting;
    const ok = c.live && to.length > 0 && to.every((x) => x.alive);
    const keys = !none && !dead && (term || kind === 'shell' || onScreen());
    q('.dock').hidden = (need && !term) || none;
    q('.keys').hidden = !keys;
    q('.more').hidden = !keys || !l.more;
    q('.keys .all').setAttribute('aria-expanded', String(l.more));
    // A chat's terminal is for looking and for keys; its box comes with the other keys.
    q('.box').hidden = dead || (term && kind !== 'shell' && !l.more && !l.direct && !box.value && document.activeElement !== box);
    q('.box').className = `box${kind === 'shell' ? ' cmd' : ''}${l.direct ? ' direct' : ''}`;
    q('.dir').textContent = l.direct ? 'Stop typing directly' : 'Type directly';
    q('.dir').setAttribute('aria-pressed', String(l.direct));
    for (const e of view.querySelectorAll<HTMLElement>('.for-agent')) e.hidden = kind === 'shell';
    for (const e of view.querySelectorAll<HTMLElement>('.for-shell')) e.hidden = kind !== 'shell';
    for (const b of view.querySelectorAll<HTMLButtonElement>('.keys button:not(.all), .more button')) b.disabled = !ok;
    // A shell's box is plain: no capitals, no corrections. An agent's is for prose.
    const shell = kind === 'shell';
    for (const [k, v] of Object.entries({ autocapitalize: shell ? 'off' : 'sentences', autocorrect: shell ? 'off' : 'on', autocomplete: 'off', spellcheck: String(!shell) })) if (box.getAttribute(k) !== v) box.setAttribute(k, v);
    const whom = both ? (to.length > 1 ? 'both' : PROGRAM[to[0]?.kind ?? kind]) : shell ? (t?.name ?? PROGRAM.shell) : PROGRAM[kind];
    const words = l.direct ? `Keys go straight to ${whom}` : shell ? 'Type a command' : `Message ${whom}`;
    box.placeholder = words;
    box.setAttribute('aria-label', shell && !l.direct ? `Type a command for ${whom}` : words);
    q('.add').hidden = term;
    q('.pic').hidden = term || shell || l.direct || !c.canPhoto;
    const pics = photos?.state(boxKey()) ?? 'none';
    q('.tray').hidden = pics === 'none' || q('.pic').hidden;
    fill(q('.tray'), boxKey() + (photos?.mark(boxKey()) ?? ''), () => photos?.els(boxKey()) ?? []);
    q('.to').hidden = !both;
    q('.to span').textContent = `To ${whom}`;
    q('.to').setAttribute('aria-label', `To ${whom}. Change`);
    const sendB = q<HTMLButtonElement>('.send');
    const halt = stopping();
    const slow = Math.max(0, ...to.map((x) => (c.sending(x.id) ? Date.now() - c.sending(x.id)!.at : 0)));
    sendB.disabled = halt.length === 0 && (!ok || need || l.direct || pics === 'wait' || (!box.value.trim() && pics === 'none') || to.some((x) => c.sending(x.id)));
    sendB.setAttribute('aria-label', halt.length > 0 ? `Stop ${halt.length > 1 ? 'both' : PROGRAM[halt[0].kind]}` : `Send to ${whom}`);
    if (sendB.classList.contains('halt') !== halt.length > 0) {
      sendB.classList.toggle('halt', halt.length > 0);
      sendB.firstElementChild!.replaceChildren(icon(halt.length > 0 ? 'stop' : 'up'));
    }
    const act = (words: string, f: () => void): HTMLElement => h('button', { type: 'button', onclick: f }, words);
    const half = both ? boxOf().note : '';
    const [k, note]: [string, () => HTMLElement | null] = dead
      ? ['dead' + c.live, () => h('div.endd', null, h('p', null, `Ended${t.exitCode === null ? '' : ` with code ${t.exitCode}`}. Its text stays until you close it.`), h('button.btn', { type: 'button', disabled: !c.live, onclick: () => show('close') }, 'Close it…'))]
      : half
        ? [`half${half}`, () => h('div.note.warn', { role: 'alert' }, h('p', null, half), act('OK', () => ((boxOf().note = ''), tabFill())))]
        : !both && c.unsure === tabId
          ? ['unsure', () => h('div.note.warn', { role: 'alert' }, h('p', null, 'The connection dropped while this was being sent. It may have arrived. Check the screen before you send it again.'), act('OK', () => ((c.unsure = null), tabFill())))]
          : c.conn !== 'live' && box.value.trim()
            ? ['kept', () => h('div.note', null, h('p', null, 'Your text is kept here. It is never sent by itself.'))]
            : need
              ? ['need', () => h('div.note.warn', null, h('p', null, 'Enter selects the highlighted answer. Message sending is paused.'), act('Show choices', back))]
              : slow > 400
                ? [`slow${Math.floor(slow / 500)}`, () => h('div.note', null, h('p', null, `Sending… ${(slow / 1000).toFixed(1)} s`))]
                : !both && c.screen?.fast
                  ? ['fast', () => h('div.note', null, h('p', null, 'Printing fast. You see 2 pictures a second; the PC keeps every line.'))]
                  : l.direct
                    ? ['direct', () => h('div.note', null, h('p', null, 'Each key goes at once. There is no Send and no undo.'))]
                    : ['', () => null];
    fill(q('.noteat'), k, () => [note()]);
    grow(box);
  }
  function grow(box: HTMLTextAreaElement): void {
    const k = box.value + box.clientWidth;
    if (box.dataset.g === k) return;
    box.dataset.g = k;
    box.style.height = '0';
    box.style.height = `${Math.min(120, Math.max(26, box.scrollHeight))}px`;
  }

  // ---- the question: the program's own words, read from its screen ----
  /** What is asked about in a box of its own; the last words, the question itself, the strongest. */
  const questionEls = (m: Menu): HTMLElement[] => m.parts.map((p, i) => (p.code ? codeEl(p.text) : wordsEl(p.text, i === m.parts.length - 1 ? '.asks-it' : '')));
  function card(t: Tab | null): void {
    const at = q('.askat');
    const mid = q('.tmid');
    if (t?.mark !== 'need') {
      at.replaceChildren();
      mid.querySelector('.ask')?.remove();
      mid.classList.remove('asking');
      asked = false;
      armedMenu = null;
      return;
    }
    const l = look();
    // Of two chats the PC sends one screen at a time: this one's may still be on its way.
    const here = c.screen?.id === t.id && c.screen.version > 0;
    const m = here ? c.menu() : null;
    const second = isBoth() ? c.tab(c.askers()[1] ?? 0) : null;
    const words = `${t.id}/${m ? m.body + m.choices.map((x) => x.text + x.sub).join('|') : 'none'}`;
    const text = m || !here ? '' : joinRows(c.shown().slice(-18), c.screen?.cols).trim();
    const key = [words, here, text, c.live, c.picking, ago(t.since), land(), second?.id, l.armed > Date.now()].join('/');
    const old = view.querySelector<HTMLElement>('.ask');
    if (old?.dataset.k === key) return;
    const moved = armedMenu !== null && m !== null && armedMenu.key !== words;
    // Buttons count only half a second after they appear or change under the finger.
    if (moved || !old || (m && !armedMenu)) {
      l.armed = Date.now() + 500;
      setTimeout(tabFill, 520);
    }
    const same = armedMenu?.key.startsWith(`${t.id}/`);
    armedMenu = m ? { key: words, menu: m } : null;
    const scrolled = old?.querySelector('.ab')?.scrollTop ?? 0;
    const who = `${PROGRAM[t.kind]} ${t.label ? t.label.replace(/^asks to run\b.*/s, 'wants to run a command').replace(/^asks to\b/, 'wants to') : 'is asking'}`;
    const off = !c.live || c.picking !== null;
    const btn = (k: Key, w: string, label: string, cls = ''): HTMLElement => h(`button.btn${cls}`, { type: 'button', disabled: off, 'aria-label': label, onclick: (e: Event) => press(k, e.currentTarget as HTMLElement) }, w);
    const body = h('div.ab', { tabindex: 0 });
    if (m) {
      if (!land()) body.append(h('div.qt', null, ...questionEls(m)));
      const end = m.choices.length - 1;
      body.append(h('div.cs', null, ...m.choices.map((x, i) => h(`button.ch${c.picking === i ? '.on' : i === 0 ? '.yes' : i === end && /^no\b/i.test(x.text) ? '.other' : ''}`, { type: 'button', disabled: off, onclick: () => Date.now() >= l.armed && c.pick(t.id, i, m) }, h('span', null, c.picking === i ? `Choosing: ${choiceWords(x.text)}` : choiceWords(x.text), x.sub ? h('small', null, x.sub) : null)))));
    } else if (!here) body.append(h('p.rsrc', null, 'Loading the question…'));
    else if (!land()) body.append(h('div.qt.raw', null, ...hanging(text)));
    const fold = h('div.morebelow', { hidden: true }, 'More below');
    const next = h(
      'section.ask',
      { 'aria-label': who },
      h('div.ah', null, h('h2', null, who), h('span.w', null, ago(t.since) === 'now' ? 'just now' : ago(t.since))),
      body,
      fold,
      h(
        'div.af',
        null,
        m || !here ? null : h('p', null, "Kaava can't tell these choices apart, so it shows no buttons for them. Move with the arrows, then Enter."),
        m || !here ? null : h('div.duo', null, btn('up', '↑', 'Up'), btn('down', '↓', 'Down'), btn('esc', 'Esc', 'Escape'), btn('enter', 'Enter', 'Enter', '.gold')),
        second ? h('button.plain.second', { type: 'button', disabled: c.picking !== null, onclick: () => c.ask(second.id) }, `${PROGRAM[second.kind]} is asking too. Show it`) : null,
        m || !here ? null : h('button.plain.keysof', { type: 'button', onclick: () => toTerm(t.id) }, 'All the keys'),
      ),
    );
    next.dataset.k = key;
    if (land()) {
      at.replaceChildren();
      old?.remove();
      mid.append(next);
    } else {
      mid.querySelector('.ask')?.remove();
      at.replaceChildren(next);
    }
    mid.classList.add('asking');
    const see = (): void => {
      const below = body.scrollHeight - body.scrollTop - body.clientHeight > 12;
      fold.hidden = !below;
    };
    body.scrollTop = m ? (moved ? 0 : scrolled) : body.scrollHeight;
    body.addEventListener('scroll', see, { passive: true });
    requestAnimationFrame(see);
    if (moved && same && c.picking === null) say('The question changed. Read it again.');
    if (!asked) live.textContent = `${who}. ${m ? m.body.slice(0, 200) : ''}`;
    asked = true;
  }

  // ---- keys and typing ----
  let lastCtrlC = 0;
  function press(k: Key | string, el?: HTMLElement): void {
    const t = c.tab(tabId);
    if (!t || !c.live) return;
    el?.classList.add('hit');
    setTimeout(() => el?.classList.remove('hit'), 140);
    look().stick = true;
    if (k.length === 1) return c.type(tabId, k);
    if (k === 'ctrl_c') {
      // A second one soon after can make an agent exit.
      if (t.kind !== 'shell' && Date.now() - lastCtrlC < 3000) return show('quit');
      lastCtrlC = Date.now();
      return c.key(tabId, 'ctrl_c', `Ctrl+C sent to ${t.name}`);
    }
    c.key(tabId, k as Key);
  }
  function typed(e: InputEvent | null): void {
    const box = q<HTMLTextAreaElement>('#say');
    // Direct: only finished text goes, so a keyboard that builds a syllable in steps isn't cut up.
    if (look().direct) {
      if (e?.isComposing) return;
      const v = box.value;
      box.value = '';
      if (v) c.type(tabId, plain(v));
      return;
    }
    // iOS turns " into curly quotes and -- into a dash, and a page can't switch that off. One typed
    // character is put back at once; dictated and pasted text isn't touched while it goes in.
    if (e?.inputType === 'insertText' && e.data && [...e.data].length === 1 && isSmart(e.data) && !e.isComposing) {
      const at = box.selectionStart;
      box.setRangeText(plain(e.data), at - e.data.length, at, 'end');
    }
    if (e?.inputType === 'insertFromPaste') pasted = true;
    if (isBoth()) boxOf().draft = box.value;
    else {
      c.drafts.set(tabId, box.value);
      if (c.unsure === tabId) c.unsure = null;
    }
    tabFill();
  }
  let pasted = false;
  /** Whether a word may be sent in one tap: all at rest, and nothing written. */
  const canQuick = (): boolean => c.live && targets().length > 0 && targets().every((t) => t.alive && t.mark !== 'work' && t.mark !== 'need' && chatOf(t.id) !== null && !c.sending(t.id)) && !q<HTMLTextAreaElement>('#say').value;
  /** A command that changes the conversation is only written, for Send. */
  function write(words: string): void {
    const box = q<HTMLTextAreaElement>('#say');
    shut();
    if (box.value.trim()) return say('Send or clear what is written first.');
    box.value = words;
    c.drafts.set(tabId, words);
    tabFill();
  }
  function send(enter = true, lines = false): void {
    const box = q<HTMLTextAreaElement>('#say');
    const l = look();
    let text = box.value.replace(/\s+$/, '');
    const pics = photos && !q('.pic').hidden ? photos.state(boxKey()) : 'none';
    if ((!text && pics === 'none') || pics === 'wait' || Date.now() < l.armed) return;
    if (enter && targets().some((t) => t.mark === 'need')) return;
    if (!pasted) text = plain(text);
    l.stick = true;
    const with_ = pics === 'ready' ? photos!.take(boxKey()) : undefined;
    // Which of the pictures are a video's stills is said with the words.
    if (with_?.words) text = [text, with_.words].filter(Boolean).join('\n\n');
    if (isBoth() ? sendBoth(text, with_) : c.sendText(tabId, text, { enter, lines, photos: with_?.names, went: with_?.went })) {
      box.value = '';
      pasted = false;
      tabFill();
    } else with_?.went('bad');
  }
  /** To each it is addressed to; whoever didn't get it keeps the text here, and whoever has it never gets it again. */
  function sendBoth(text: string, pics?: ReturnType<Photos['take']>): boolean {
    const b = boxOf();
    const to = targets();
    const sent = c.sendAll(to.map((t) => t.id), text, (went) => {
      const r = afterSend(text, went.map((w) => ({ ...w, name: PROGRAM[to.find((t) => t.id === w.tab)!.kind] })));
      pics?.went(went.find((w) => w.how !== 'has')?.how ?? 'has');
      // What was written meanwhile is not lost for it.
      b.draft = [r.draft, b.draft].filter(Boolean).join('\n');
      b.note = r.note;
      if (r.to.length === 1 && to.length > 1) Object.assign(b, { to: to.find((t) => t.id === r.to[0])!.kind, narrowed: true });
      else if (r.to.length === 0 && b.narrowed) Object.assign(b, { to: 'both', narrowed: false });
      const box = view.querySelector<HTMLTextAreaElement>('#say');
      if (isBoth() && boxOf() === b && box) box.value = b.draft;
      else if (r.note) say(r.note);
      c.onChange();
    }, pics?.names);
    if (sent) Object.assign(b, { draft: '', note: '' });
    return sent;
  }
  function direct(): void {
    const l = look();
    const box = q<HTMLTextAreaElement>('#say');
    l.direct = !l.direct;
    l.more = false;
    box.value = l.direct ? '' : (c.drafts.get(tabId) ?? '');
    tabFill();
    box.focus({ preventScroll: true });
  }
  /** A real keyboard: Ctrl+Enter sends; while typing directly its keys go as keys. */
  function hardware(e: KeyboardEvent): void {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) return send();
    const k = look().direct && !e.isComposing ? ({ Enter: 'enter', Backspace: 'backspace', Escape: 'esc', Tab: 'tab', ArrowUp: 'up', ArrowDown: 'down', ArrowLeft: 'left', ArrowRight: 'right' } as Record<string, Key>)[e.key] : undefined;
    if (k) {
      e.preventDefault();
      press(k);
    }
  }
  c.onDraft = (id) => {
    if (id !== tabId || isBoth() || !inTab()) return;
    const box = view.querySelector<HTMLTextAreaElement>('#say');
    if (box && !look().direct) box.value = c.drafts.get(id) ?? '';
  };
  c.onLines = (id) => id === tabId && !isBoth() && show('lines');

  // ---- sheets ----
  function start(id: string, kind: Kind): void {
    if (!project(id) || !c.live) return;
    shut();
    if (top().v !== 'tab') {
      leave();
      while (stack.length > 1 && top().v !== 'tab') stack.pop();
      if (top().v !== 'tab') {
        stack.push({ v: 'tab', project: id, side: kind });
        history.pushState({ kaava: 1 }, '');
      }
    }
    c.closeView();
    Object.assign(top(), { project: id, side: kind, ids: undefined });
    tabId = 0;
    visit += 1;
    looks.delete(0);
    c.drafts.delete(0);
    starting = { req: '', kind };
    draw(true);
    const [cols, rows] = phoneSize();
    starting.req = c.start(id, kind, cols, rows);
    // Inside the tap: iOS opens the keyboard for nothing else.
    q<HTMLTextAreaElement>('#say').focus({ preventScroll: true });
  }
  c.onStarted = (req, id) => {
    if (starting?.req !== req) return;
    const box = q<HTMLTextAreaElement>('#say');
    c.drafts.set(id, box.value);
    looks.set(id, { ...look(), view: 'screen', armed: 0 });
    picked.set((top() as { project: string }).project + starting.kind, id);
    Object.assign(top(), { ids: [id] });
    starting = null;
    tabId = id;
    fitted = true;
    c.view(id);
    tabFill(true);
  };
  c.onStartRefused = (req, why) => {
    if (starting?.req !== req) return;
    back();
    say(refusalWords(why));
  };
  const field = (words: string): HTMLElement => h('div.fld', null, words);
  const opts = (list: Array<[string, string]>, cur: string, f: (v: string) => void, cls = '.opts'): HTMLElement => h(`div${cls}`, { role: 'group' }, ...list.map(([v, w]) => h('button', { type: 'button', 'aria-pressed': String(v === cur), onclick: () => f(v) }, w)));
  const seg = (list: Array<[string, string]>, cur: string, f: (v: string) => void): HTMLElement => opts(list, cur, f, '.seg');
  /** The two sizes A− and A+ step together: a chat's or a command list's text, and the terminal's. */
  const sizesNow = (): HTMLElement[] => [h('span', null, `Text ${READ[readStep]}`), h('span', null, `Terminal ${GRID[gridStep][0]}`)];
  const sizes = (): HTMLElement => h('div.opts', null, h('button', { type: 'button', 'aria-label': 'Smaller text', onclick: () => step(-1) }, 'A−'), h('span.now', { role: 'status' }, ...sizesNow()), h('button.big', { type: 'button', 'aria-label': 'Larger text', onclick: () => step(1) }, 'A+'));
  function step(by: number): void {
    gridStep = Math.min(GRID.length - 1, Math.max(0, gridStep + by));
    readStep = Math.min(READ.length - 1, Math.max(0, readStep + by));
    put('grid', String(gridStep));
    put('read', String(readStep));
    textSizes();
    app.querySelector('.now')?.replaceChildren(...sizesNow());
    if (!inTab()) return;
    if (c.screen?.phone) fit(true);
    tabFill(true);
  }
  const copy = (text: string): void => {
    shut();
    (navigator.clipboard?.writeText(text) ?? Promise.reject(new Error('none'))).then(
      () => say('Copied.'),
      () => say('Copying was refused. Press and hold the text instead.'),
    );
  };
  const btn = (words: string, f: () => void, cls = '', disabled = false): HTMLElement => h(`button.btn${cls}`, { type: 'button', disabled, onclick: f }, words);
  /** A line of a sheet. */
  const line = (pic: Icon | null, words: string, f: () => void, o: { sub?: string; cls?: string; on?: boolean; off?: boolean } = {}): HTMLElement =>
    h(`button.o${o.cls ?? ''}`, { type: 'button', disabled: o.off, 'aria-current': o.on && 'true', onclick: f }, pic ? icon(pic) : null, h('span', null, words, o.sub ? h('small', null, o.sub) : null), o.on ? icon('ok') : null);
  const chatSub = (t: Tab): string => [PROGRAM[t.kind], !t.alive ? (t.mark === 'fail' ? `failed${t.exitCode ? ` with code ${t.exitCode}` : ''}` : 'ended') : t.mark === 'need' ? 'needs you' : t.mark === 'work' ? 'working' : t.helpers > 0 ? helpersWords(t) : t.unseen ? (t.mark === 'done' ? 'done, new answer' : 'new answer') : t.kind !== 'shell' && t.state === null ? 'starting' : ''].filter(Boolean).join(' · ');
  const toTerms = (): HTMLElement[] =>
    shownTabs().filter((t) => t.alive || t.kind === 'shell').map((t) =>
      line('term', isBoth() ? `Show ${PROGRAM[t.kind]}'s terminal` : t.kind !== 'shell' || look().view === 'read' ? 'Show the terminal' : shellOf() ? 'Show the commands' : 'Show as text', () => toTerm(t.id)));
  const toGive = (sub = ''): HTMLElement[] => (c.canTask && side() !== 'shell' && tabsOf(here()).some((t) => t.kind !== 'shell') ? [line('task', 'Give a task', () => show('give'), { sub, off: !c.live })] : []);
  let kindNew: Kind = 'claude';
  /** The sizes and the copy that belong to a screen. */
  const forScreen = (): HTMLElement[] => {
    const s = c.screen;
    return [
      ...(c.fits(tabId)
        ? [field('Terminal width'), opts([['pc', 'PC width'], ['phone', 'Fit phone']], s?.phone ? 'phone' : 'pc', (v) => {
            shut();
            if (v === 'phone') {
              if (top().v !== 'term') Object.assign(look(), { view: 'screen', chosen: true });
              draw();
              fit();
            } else {
              c.unfit(tabId);
              say("Back to the PC's width.");
            }
          })]
        : []),
      field('Text size'),
      sizes(),
    ];
  };
  const SHEETS: Record<SheetName, (data?: string) => [string, HTMLElement[], string?]> = {
    give: giveSheet,
    duo: duoSheet,
    chats: () => {
      const p = here();
      const now = shownTabs().map((t) => t.id);
      return [
        `Chats in ${p?.name ?? 'this project'}`,
        [
          // Those with no mission have no title over them, so they stay first.
          ...[...(p?.groups ?? []).filter((g) => !g.mission), ...newest((p?.groups ?? []).filter((g) => g.mission), (g) => g.tabs)].flatMap((g) => [g.mission ? h('h3.mis', null, g.mission) : null, ...newest(g.tabs, (t) => [t]).map((t) => line(null, t.name, () => (shut(), pickChat(t.id)), { sub: chatSub(t), cls: `.chat-${t.mark === 'done' && !t.unseen ? 'idle' : t.mark}`, on: !isBoth() && now.includes(t.id) }))]).filter((x) => x !== null),
          line('plus', 'New chat', () => show('new'), { off: !c.live }),
        ],
        'list',
      ];
    },
    new: () => {
      const all = c.projects().filter((x) => x.id !== '');
      const p = inTab() && here()?.id ? here() : null;
      if (all.length === 0) return ['New chat', [h('p', null, 'Open Kaava on the PC once, so this phone knows your projects.')]];
      const kinds = seg([...AGENTS.filter((a) => PAIR.includes(a) || all.some((x) => x.groups.some((g) => g.tabs.some((t) => t.kind === a || t.gives.includes(a))))), 'shell' as const].map((k): [string, string] => [k, PROGRAM[k]]), kindNew, (k) => ((kindNew = k as Kind), show('new')));
      return [
        p ? `New chat in ${p.name}` : 'New chat',
        p ? [kinds, btn('Start', () => start(p.id, kindNew), '.gold.full1', !c.live)] : [kinds, h('div.lines', null, ...all.map((x) => line(kindNew === 'shell' ? 'term' : 'chat', `In ${x.name}`, () => start(x.id, kindNew), { off: !c.live })))],
      ];
    },
    add: () => {
      const one = isBoth() ? null : c.tab(tabId);
      const now = canQuick();
      const whom = targets().length > 1 ? 'both' : PROGRAM[targets()[0]?.kind ?? 'shell'];
      return [
        'Add',
        [
          one?.kind !== 'shell' && now ? h('div.quick', { role: 'group', 'aria-label': 'Quick replies' }, ...['Yes', 'Continue'].map((w) => h('button', { type: 'button', 'aria-label': `Send ${w} to ${whom} now`, onclick: () => {
            shut();
            if (isBoth()) sendBoth(w);
            else c.sendText(tabId, w, { enter: true });
            tabFill();
          } }, icon('up'), w))) : null,
          ...toDuo(),
          ...toGive('Another agent does it in its own copy'),
          ...toTerms(),
          ...(one && one.kind !== 'shell' ? [line('small', 'Compact the conversation', () => write('/compact')), line('clear', 'Clear the conversation', () => write('/clear'))] : []),
        ].filter((x) => x !== null),
        'list.bare',
      ];
    },
    to: () => {
      const b = boxOf();
      const pick = (to: Both['to']): void => (Object.assign(b, { to, narrowed: false }), shut(), tabFill());
      return ['Send to', [...PAIR.map((a) => line(null, PROGRAM[a], () => pick(a), { on: b.to === a })), line(null, 'Both', () => pick('both'), { sub: 'Best for questions. Asked for a change, both would make it.', on: b.to === 'both' })], 'list'];
    },
    more: () => {
      const t = c.tab(tabId);
      const a = c.answers.get(tabId);
      const term = top().v === 'term';
      const one = !isBoth() && t;
      const screen = term || t?.kind === 'shell' || (!isBoth() && onScreen());
      const tasks = tasksIn(here());
      return [
        term ? 'This terminal' : 'More',
        [
          ...(term ? [] : [line('chat', `All chats in ${here()?.name ?? 'this project'}`, () => show('chats')), ...toTerms()]),
          ...(!term && tasks.length > 0 ? [line('task', tasks.length === 1 ? 'The task here' : `The ${tasks.length} tasks here`, () => (shut(), push({ v: 'tasks', project: here()!.id })), { sub: summary(tasks) })] : []),
          ...(term ? [] : toGive()),
          ...(one && t.kind !== 'shell' && a ? [line('copy', 'Copy the last answer', () => copy(a.text))] : []),
          ...(screen ? [line('copy', 'Copy the screen', () => copy(allRows().map(rowText).join('\n').trim()), { off: !c.screen }), h('div.sizes', null, ...forScreen())] : []),
          ...(one ? [line('x', t.kind === 'shell' ? 'Close this terminal' : 'Close this chat', () => show('close'), { off: !c.live, cls: '.bad' })] : []),
        ],
        'list.bare',
      ];
    },
    close: () => {
      const t = c.tab(tabId);
      const name = t?.name ?? 'it';
      return [
        `Close ${name}?`,
        [
          h('p', null, !t?.alive ? 'It has already ended. Closing removes its text.' : t.mark === 'work' || t.mark === 'need' ? h('b', null, `${PROGRAM[t.kind]} is still running. `) : '', t?.alive ? 'Closing ends its program on the PC.' : '', t ? ` It is in ${t.project}.` : ''),
          h('div.stack', null, btn(`Close ${name}`, () => (shut(), c.close(tabId)), '.bad', !c.live), btn('Keep it open', shut)),
        ],
      ];
    },
    quit: () => ['Send Ctrl+C again?', [h('p', null, `The first Ctrl+C was sent. A second one can make ${PROGRAM[c.tab(tabId)?.kind ?? 'shell']} exit.`), h('div.stack', null, btn('Send it again', () => (shut(), c.key(tabId, 'ctrl_c', 'Ctrl+C sent again')), '.bad'), btn("Don't send", shut))]],
    lines: () => {
      const n = (c.drafts.get(tabId) ?? '').split('\n').length;
      return [`Run ${n} lines?`, [h('p', null, 'This program runs each line as it arrives.'), h('div.stack', null, btn(`Send ${n} lines`, () => (shut(), send(true, true)), '.gold'), btn("Don't send", shut))]];
    },
    link: (u = '') => {
      const local = /^https?:\/\/(localhost|127\.|\[::1\]|0\.0\.0\.0)/.test(u);
      return ['Open this link?', [h('p.url', null, u), local ? h('p', null, "This address is on the PC. It won't open on your phone.") : '', h('div.stack', null, local ? null : h('a.btn.gold', { href: u, target: '_blank', rel: 'noopener noreferrer', onclick: shut }, 'Open in the browser'), btn('Copy link', () => copy(u)))].filter((x): x is HTMLElement => x !== '')];
    },
    why: () => ["Can't reach the PC", [h('p', null, 'Check these in order.'), h('ol.ck', null, h('li', null, h('b', null, 'Tailscale is off on this phone.'), ' Open the Tailscale app and connect.'), h('li', null, h('b', null, 'The phone has no internet.')), h('li', null, h('b', null, 'The PC is asleep or off.'), " It can't be woken from here."), h('li', null, h('b', null, 'Kaava Remote was turned off on the PC.'))), h('p', null, 'If the PC is on, your tabs keep running there.'), h('div.stack', null, btn('Try now', retry, '.gold'))]],
  };
  function drawSheet(): void {
    view.inert = sheet !== null;
    if (!sheet) {
      sheets.replaceChildren();
      return;
    }
    const first = sheets.childElementCount === 0;
    const [title, body, cls] = SHEETS[sheet.name](sheet.data);
    const el = h(`div.sheet${first && smooth ? '.in' : ''}`, { role: 'dialog', 'aria-modal': 'true', 'aria-label': title, tabindex: -1 }, h('div.sh', null, h('h2', null, title, sheet.name === 'chats' ? spot(here()?.color ?? null) : null), h('button.ib', { type: 'button', 'aria-label': 'Close this panel', onclick: shut }, icon('x'))), h(`div.sb${cls ? `.${cls}` : ''}`, null, ...body));
    sheets.replaceChildren(h('div.shade', { onclick: shut }), el);
    if (first) el.focus({ preventScroll: true });
  }

  // ---- Settings ----
  let words = '';
  function settings(): void {
    const on = c.push?.on === true;
    const row = (title: string, sub: string, state: boolean, f: () => void, disabled = false): HTMLElement => h('button.li', { type: 'button', role: 'switch', 'aria-checked': String(state), disabled, onclick: f }, h('span.t', null, title, h('small', null, sub)), h('span.flip'));
    const key = JSON.stringify([policy, on, c.live, c.conn, c.pinSet, words, gridStep, readStep, c.pcName]);
    fill(view, key, () => [
      h('header.head', null, h('button.ib', { type: 'button', 'aria-label': 'Back', onclick: back }, icon('back')), h('h1.name', null, h('b', null, 'Settings')), h('span.ib')),
      h(
        'main.scroll.set',
        null,
        h('h2.sec', null, 'Terminal width'),
        h(
          'div.in16',
          null,
          opts([['auto', 'Auto'], ['pc', 'PC width'], ['phone', 'Fit phone']], policy, (v) => ((policy = v as Policy), put('size', v), draw())),
          h('p', null, { auto: `Fits a terminal to this phone as you open it, when nobody has used the PC for ${AWAY_MS / 60_000} minutes. Otherwise it keeps the PC's width.`, pc: "Keeps the PC's width. You can still fit one at a time.", phone: 'Always fits a terminal to this phone, even while someone is at the PC. The PC shows it narrow too.' }[policy]),
        ),
        h('h2.sec', null, 'Text size'),
        h('div.in16', null, sizes()),
        alertsPossible(env)
          ? row('Alerts', words || 'When a chat needs you, finishes or fails.', on, () => void toggleAlerts(!on), !c.live || !c.push)
          : h('div.li', null, h('span.t', null, 'Alerts', h('small', null, env.ios ? 'Only from the Home Screen: Share, then Add to Home Screen. Pair there.' : 'This browser has no notifications.'))),
        row('Ask for a PIN', 'After 5 minutes away. Five wrong tries lock this phone out until the PIN is removed on the PC.', c.pinSet, () => ((pinWay = null), push({ v: 'pin', first: false, off: c.pinSet })), !c.live),
        h('div.li', null, h('span.t', null, c.pcName, h('small', null, `${c.conn === 'live' ? 'Connected' : 'Not connected'}, over your Tailscale network`)), btn('Unpair…', unpair)),
      ),
    ]);
  }
  let sure = 0;
  function unpair(): void {
    if (Date.now() - sure < 4000) {
      sure = 0;
      void unpairNow();
      return;
    }
    sure = Date.now();
    say('Press Unpair again to unpair this phone.');
  }
  /** Alerts first, while the PC can still be told; done only once the pairing is erased. */
  async function unpairNow(): Promise<void> {
    say('Unpairing…');
    const quiet = await alertsEnd(c);
    if (!(await link.unpair())) return say("Still paired: this phone couldn't erase it.", ['Try again', () => void unpairNow()]);
    stack = [{ v: 'home' }];
    if (!quiet) say("Unpaired. Alerts may still come: remove this phone in Kaava's Settings on the PC.");
  }
  async function toggleAlerts(on: boolean): Promise<void> {
    words = '';
    words = on ? ((await alertsOn(c)) ?? '') : (await alertsEnd(c)) ? '' : 'Not turned off. Try again.';
    draw();
  }

  // ---- the PIN: asked of a locked phone, or set ----
  let pin = '';
  /** How far setting or removing the PIN is; null: not begun. */
  let pinWay: { old: string; first: string; busy: boolean; note: string } | null = null;
  let pads = 0;
  /** `wrong`: the last one was refused, so the dots shake their head once. */
  function pinPad(title: string, sub: string, done: (p: string) => void, { skip, wrong = false }: { skip?: [string, () => void]; wrong?: boolean } = {}): void {
    fill(view, `pin${pads}${title}${sub}`, () => {
      pin = '';
      let sent = false;
      const dots = h(`div.dots${wrong ? '.no' : ''}`, { 'aria-hidden': 'true' }, ...Array.from({ length: 6 }, () => h('i')));
      const del = h('button.del', { type: 'button', 'aria-label': 'Delete' }, icon('del'));
      const show6 = (): void => {
        [...dots.children].forEach((d, i) => d.classList.toggle('f', i < pin.length));
        del.classList.toggle('none', pin === '');
      };
      const tap = (d: string): void => {
        // The six are on their way: a seventh is no part of the next try.
        if (sent) return;
        pin = d === 'x' ? pin.slice(0, -1) : pin + d;
        show6();
        if (pin.length < 6) return;
        sent = true;
        dots.classList.add('sent');
        // Long enough to see the last dot fill.
        setTimeout(() => done(pin), 140);
      };
      // A key counts as the finger lands, as the phone's own passcode does: a click waits for it to
      // lift, and is lost when it slides or a second thumb is down already.
      const key = (el: HTMLElement, d: string): HTMLElement => {
        let landed = false;
        el.addEventListener('pointerdown', (e) => {
          if (e.button !== 0) return;
          landed = true;
          // Lit from the first instant, fading after: the shortest tap is still seen.
          el.classList.remove('lit');
          void el.offsetWidth;
          el.classList.add('lit');
          tap(d);
        });
        // A keyboard or VoiceOver clicks without landing.
        el.addEventListener('click', (e) => {
          if (!landed || e.detail === 0) tap(d);
          landed = false;
        });
        return el;
      };
      const num = (d: string): HTMLElement => key(h('button', { type: 'button' }, d), d);
      show6();
      return [h('main.full.mid.pin', null, h('div.ask6', null, h('h1', null, title), h(`p${wrong ? '.bad' : ''}`, { role: 'status' }, sub), dots), h('div.pad', { role: 'group', 'aria-label': 'PIN' }, ...'123456789'.split('').map(num), skip ? h('button.skip', { type: 'button', onclick: skip[1] }, skip[0]) : h('span'), num('0'), key(del, 'x')))];
    });
  }
  /** The PIN there is, if there is one; then the new one twice, unless it is to go. */
  function setPin(first: boolean, off = false): void {
    const w = (pinWay ??= { old: '', first: '', busy: false, note: '' });
    // On its way: the six dots stay as they are until the PC has said how it went.
    if (w.busy) return;
    const leave = (): void => (first ? ((stack = [{ v: 'home' }]), draw(true)) : back());
    const skip: [string, () => void] = [first ? 'Not now' : 'Cancel', leave];
    const from = (note: string): void => {
      Object.assign(w, { old: '', first: '', busy: false, note });
      pads += 1;
      draw(true);
    };
    const send = (pin: string | null): void => {
      w.busy = true;
      c.setPin(pin, w.old || null, (went) => {
        // Left meanwhile: only said.
        const here = pinWay === w && top().v === 'pin';
        if (went && here && c.locked === null) return from(pinWords(went));
        if (here) leave();
        say(pinWords(went) || `PIN ${pin ? 'set' : 'removed'}.`);
      });
    };
    const o = { skip, wrong: w.note !== '' };
    const next = (): void => ((w.note = ''), draw(true));
    if ((off || c.pinSet) && !w.old)
      return pinPad('Enter your PIN', w.note || 'The one you have now.', (p) => ((w.old = p), off ? send(null) : next()), o);
    if (!w.first) return pinPad('Choose a PIN', w.note || 'Six digits. Whoever holds this phone unlocked can run commands on your PC; the PIN is asked after 5 minutes away.', (p) => ((w.first = p), next()), o);
    pinPad('The same PIN again', 'So it is the one you meant.', (p) => {
      if (p === w.first) return send(p);
      w.first = '';
      say("They weren't the same. Start again.");
      next();
    });
  }

  // ---- drawing ----
  // First run's screens are loaded for a phone that isn't paired: every other start does without them.
  let pairs: ReturnType<typeof pairViews> | null = null;
  let fetching = false;
  let missed = false;
  function pairing(fresh: boolean): boolean {
    const now = link.state.peek().kind;
    if (pairs && now !== 'loading') return pairs.draw(fresh);
    if (now !== 'loading' && now !== 'unpaired' && now !== 'pairing') return false;
    if (now !== 'loading' && !fetching && !missed) {
      fetching = true;
      import('./pair')
        .then((m) => {
          pairs = m.pairViews(view, link, c, env, () => {
            pinWay = null;
            stack = [{ v: 'pin', first: true }];
            draw(true);
          });
        }, () => (missed = true))
        .finally(() => ((fetching = false), draw(true)));
    }
    fill(view, `loading${missed}`, () => [h('main.full', null, h('p', { role: 'status' }, missed ? "This page couldn't be loaded. Check that Tailscale is connected." : 'Opening…'), missed ? btn('Try again', () => location.reload()) : null)]);
    return true;
  }
  let shown = '';
  function draw(fresh = false): void {
    // Not paired, a phone away behind its PIN, or a PC with nothing to show: before everything else.
    if (pairing(fresh)) {
      shown = 'pair';
      return;
    }
    const v = top();
    const whole = c.conn === 'off' || c.conn === 'old' ? 'word' : c.locked !== null ? 'locked' : v.v;
    const key = whole + (whole === 'tab' || whole === 'term' ? visit : whole === 'task' ? (v as { id: number }).id : '');
    if (key !== shown || (fresh && whole !== 'home')) {
      if (key !== shown) {
        view.replaceChildren();
        delete view.dataset.k;
        toastAt.replaceChildren();
      }
      const build = key !== shown;
      shown = key;
      if ((whole === 'tab' || whole === 'term') && build) tabView();
    }
    if (whole === 'word') {
      const [t, p] = c.conn === 'off' ? [`Kaava Remote is off on ${c.pcName}`, "Turn it on in Kaava's Settings on the PC, then open this again."] : ['Update Kaava on the PC', "This phone's app is newer than the Kaava running there."];
      fill(view, t, () => [h('main.full.mid', null, h('h1', null, t), h('p', null, p), h('div.sp'), btn('Try again', () => location.reload(), '.gold'))]);
    } else if (whole === 'locked') {
      if (c.locked === 0) fill(view, 'out', () => [h('main.full.mid', null, h('h1', null, 'This phone is locked out'), h('p', null, "Too many wrong PINs. Remove the PIN in Kaava's Settings on the PC, then try again."), h('div.sp'), btn('Try again', () => location.reload(), '.gold'))]);
      else pinPad('Enter your PIN', c.locked === 5 ? `To open ${c.pcName}.` : `Wrong PIN. ${c.locked} ${c.locked === 1 ? 'try' : 'tries'} left.`, (p) => c.unlock(p), { wrong: c.locked !== 5 });
    } else if (v.v === 'home') home();
    else if (v.v === 'tasks') tasksView(v.project);
    else if (v.v === 'task') taskView(v.id);
    else if (v.v === 'settings') settings();
    else if (v.v === 'pin') setPin(v.first, v.off);
    else tabFill(fresh);
    // A chat's own sheets go with it.
    if (sheet && whole !== 'tab' && whole !== 'term' && ['chats', 'add', 'to', 'more', 'close', 'quit', 'lines', 'duo'].includes(sheet.name)) shut();
    if (sheet?.name === 'give') giftFill();
    if (sheet?.name === 'duo') duoFill();
    if (wanted !== null && c.live && c.tab(wanted)) again(wanted);
    sizeUp();
  }

  // ---- the visible viewport: iOS shrinks it for the keyboard, and may shift it ----
  const vv = window.visualViewport;
  let fullH = innerHeight;
  let lastW = innerWidth;
  function sizeUp(): void {
    const height = vv?.height ?? innerHeight;
    // A chat read at its end stays there when the keyboard takes its room.
    const chat = view.querySelector<HTMLElement>('.read:not([hidden])');
    const stay = chat && chat.scrollTop + chat.clientHeight >= chat.scrollHeight - 60;
    app.style.setProperty('--vvh', `${height}px`);
    app.style.setProperty('--vvt', `${vv?.offsetTop ?? 0}px`);
    const turned = Math.abs(innerWidth - lastW) > 40;
    if (height > fullH || turned) fullH = height;
    lastW = innerWidth;
    app.classList.toggle('kbopen', fullH - height > 120);
    app.classList.toggle('short', height < 420);
    if (stay) chat.scrollTop = chat.scrollHeight;
    const sideways = innerWidth > 560 && fullH < 520;
    if (sideways !== land()) {
      app.classList.toggle('land', sideways);
      if (inTab()) tabFill(true);
    }
    // Turned while fitted: fitted again once the turn has settled.
    if (turned && c.screen?.phone) setTimeout(() => inTab() && c.screen?.phone && fit(true), 500);
    if (inTab() && look().stick) requestAnimationFrame(() => {
      const t = view.querySelector('.term');
      if (t) t.scrollTop = t.scrollHeight;
      place();
    });
  }
  /** A known iOS fault: after the keyboard closes the height can stay short. Asked again a little later. */
  function kb(on: boolean): void {
    sizeUp();
    setTimeout(sizeUp, 350);
    if (!on) setTimeout(() => (scrollTo(0, 0), sizeUp()), 600);
  }
  vv?.addEventListener('resize', sizeUp);
  vv?.addEventListener('scroll', sizeUp);
  addEventListener('resize', sizeUp);

  /** The text size iOS gives its own text, against its usual 17 px: the controls follow it to 1.35. */
  function textSizes(): void {
    const v = parseFloat(getComputedStyle(dyn).fontSize) || 17;
    const k = CSS.supports('font', '-apple-system-body') ? v / 17 : 1;
    document.documentElement.style.fontSize = `${16 * Math.min(1.35, Math.max(0.9, k))}px`;
    if (env.kept && env.kept.getItem('kaava.remote.read') === null) readStep = k > 1.7 ? 4 : k > 1.35 ? 3 : k > 1.12 ? 2 : 1;
    app.style.setProperty('--fs', `${GRID[gridStep][0]}px`);
    app.style.setProperty('--lh', `${GRID[gridStep][1]}px`);
    app.style.setProperty('--rs', `${READ[readStep]}px`);
  }

  // A tap on a key or Send never closes the keyboard; a link shows its whole address first.
  document.addEventListener('mousedown', (e) => (e.target as HTMLElement).closest('.keys, .more, .box .send') && e.preventDefault());
  app.addEventListener('click', (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>('[data-url]');
    if (!a) return;
    e.preventDefault();
    show('link', a.dataset.url);
  });
  addEventListener('keydown', (e) => e.key === 'Escape' && shut());
  document.addEventListener('selectionchange', () => held && getSelection()?.isCollapsed && tabFill());
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState !== 'visible') return;
    c.woke();
    draw();
  });

  // One drawing a frame, however much comes in.
  // A newer page is on the PC: taken as soon as nothing would be lost by it, and back at the same tab.
  let newer = false;
  /** A tapped alert's chat; after a newer page loaded, both chats if both were shown. */
  function again(id: number): void {
    const both = get('together', '') === String(id) ? projectOf(id) : null;
    put('together', '');
    wanted = null;
    if (both) openProject(both.id);
    else open(id);
  }
  function renew(): void {
    // Still to be paired: only while nothing has been typed or scanned.
    const idle = link.state.peek().kind === 'unpaired' && !view.querySelector('video') && !view.querySelector<HTMLInputElement>('#pcode')?.value;
    if (!newer || photos?.any || (shown === 'pair' && !idle) || top().v === 'pin' || sheet || starting || c.pending || c.picking !== null || c.unsure !== null || look().direct || app.classList.contains('kbopen') || [...c.drafts.values(), ...[...boxes.values()].map((b) => b.draft)].some((d) => d.trim() !== '')) return;
    newer = false;
    if (inTab() && tabId > 0) {
      put('together', isBoth() ? String(tabId) : '');
      history.replaceState(history.state, '', `#session=${tabId}`);
    }
    location.reload();
  }
  let due = false;
  c.onChange = () => {
    if (due) return;
    due = true;
    requestAnimationFrame(() => {
      due = false;
      photos?.pump();
      draw();
      renew();
    });
  };
  link.state.subscribe(() => c.onChange());
  setInterval(() => document.visibilityState === 'visible' && (c.pending !== null || top().v === 'home' || c.tab(tabId)?.mark === 'need') && c.onChange(), 1000);
  textSizes();
  draw(true);
  return {
    openWhenKnown: (id) => {
      wanted = id;
      c.onChange();
    },
    update: () => {
      newer = true;
      c.onChange();
    },
  };
}
