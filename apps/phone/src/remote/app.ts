// Kaava Remote's views (docs/design/phone-remote/DESIGN.md; the prototype beside it): Home, a tab
// (Read, Screen, the question card, the keys and the text box), the sheets, Settings, first run and the
// PIN. Everything shown comes from `Client`; everything done goes through it.
import { AWAY_MS, HISTORY_MOST, refusalWords, type Chat, type Client, type Key, type Kind, type Tab } from './client';
import { commandEl, answerEl, codeEl, copyEl, diffEl, fill, h, hanging, icon, inlineText, linesEl, mark, rowEl, spot, stepEl, tabMark, tile, wordsEl } from './dom';
import { alertsOff, alertsOn, alertsPossible } from './alerts';
import { pairViews } from './pair';
import { isSmart, joinRows, plain, rowText, type Menu, type Row } from './text';
import { promptLine, type Shell } from './shell';
import { alsoBy, inOrder, MAX_TASK, notATask, stageMark, stageMore, stageWords, summary, type Agent, type Changed, type Task } from './tasks';
import { bits, callMore, callWords, sumWords, type Bit, type Call, type Step } from './talk';
import type { Link } from '../channel/run';

export interface Env {
  /** Opened from the Home Screen. */
  installed: boolean;
  ios: boolean;
  camera: boolean;
  kept: Storage | null;
}
type View = { v: 'home' } | { v: 'tab'; id?: number } | { v: 'tasks'; lead: number | null } | { v: 'task'; id: number } | { v: 'settings' } | { v: 'pin'; first: boolean };
type SheetName = 'tabs' | 'new' | 'menu' | 'close' | 'quit' | 'link' | 'why' | 'lines' | 'give';
type Policy = 'auto' | 'pc' | 'phone';
/** How a tab is shown; kept while the app runs. */
interface Look {
  view: 'read' | 'screen';
  /** The user picked the view: it is theirs until the app is opened again. */
  chosen: boolean;
  /** The question card put away for the keys. */
  keysOnly: boolean;
  more: boolean;
  direct: boolean;
  stick: boolean;
  /** When a tap on this tab may first count (a tap meant for what was there before must not). */
  armed: number;
}

const GRID: Array<[number, number]> = [[11, 15], [12, 17], [13, 18], [15, 21], [17, 24], [20, 28]];
const READ = [15, 17, 19, 22, 25];
/** The five always in reach (a shell has Tab where an agent has Esc); every other key is one tap away, in More. */
const KEYS: Array<[Key, string, string, Kind?]> = [['ctrl_c', 'Ctrl C', 'Control C, stop'], ['esc', 'Esc', 'Escape', 'claude'], ['tab', 'Tab', 'Tab', 'shell'], ['up', '↑', 'Up'], ['down', '↓', 'Down'], ['enter', 'Enter', 'Enter']];
/** Quick replies: what is said, and whether one tap sends it. */
const QUICK: Array<[string, boolean]> = [['Yes', true], ['Continue', true], ['/compact', false], ['/clear', false]];
const MORE: Array<[Key | string, string, string]> = [['esc', 'Esc', 'Escape'], ['tab', 'Tab', 'Tab'], ['left', '←', 'Left'], ['right', '→', 'Right'], ['/', '/', 'Slash'], [' ', 'Space', 'Space'], ['y', 'y', 'y'], ['n', 'n', 'n'], ['1', '1', '1'], ['2', '2', '2'], ['3', '3', '3'], ['4', '4', '4'], ['page_up', 'PgUp', 'Page up'], ['page_down', 'PgDn', 'Page down'], ['home', 'Home', 'Home'], ['end', 'End', 'End'], ['backspace', '⌫', 'Backspace'], ['delete', 'Del', 'Delete'], ['shift_tab', '⇧Tab', 'Shift Tab'], ['ctrl_d', '^D', 'Control D'], ['ctrl_z', '^Z', 'Control Z'], ['ctrl_l', '^L', 'Control L'], ['ctrl_r', '^R', 'Control R'], ['ctrl_o', '^O', 'Control O']];
const PROGRAM: Record<Kind, string> = { claude: 'Claude', codex: 'Codex', shell: 'Shell' };
/** The most tasks a tab may have open (`MAX_TAB_TASKS`, crates/kaava-ipc/src/remote.rs). */
const MOST_TASKS = 6;
const WORD = { need: 'Needs you', work: 'Working', done: 'Done', fail: 'Failed', idle: 'Idle' };
const hhmm = (ms: number | null): string => (ms === null ? '' : new Date(ms).toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' }));
/** When something was said: the time, and the day when it isn't today. */
const stamp = (ms: number): string => (new Date(ms).toDateString() === new Date().toDateString() ? hhmm(ms) : `${new Date(ms).toLocaleDateString([], { month: 'short', day: 'numeric' })}, ${hhmm(ms)}`);
/** A pause in the conversation long enough to say when it went on. */
const PAUSE_MS = 15 * 60_000;
const ago = (ms: number): string => {
  const m = Math.floor((Date.now() - ms) / 60_000);
  return m < 1 ? 'now' : m < 60 ? `${m} min` : m < 1440 ? `${Math.floor(m / 60)} h` : `${Math.floor(m / 1440)} d`;
};
const stateWord = (t: Tab): string => (!t.alive ? 'Ended' : t.kind === 'shell' ? 'Shell' : t.state === null ? 'Starting' : WORD[t.mark]);
const saying = (t: Tab): string => (!t.alive ? `${PROGRAM[t.kind]} · ended${t.exitCode ? ` with code ${t.exitCode}` : ''}` : t.mark === 'need' ? `${PROGRAM[t.kind]} ${t.label ?? 'is asking'}` : t.kind === 'shell' ? 'Shell' : `${PROGRAM[t.kind]} · ${stateWord(t)}`);
/** The agent a tab runs, unless it is a shell or its name has said it. */
const agentTag = (t: Tab): string | null => (t.kind === 'shell' || t.name.toLowerCase().split(/[^\p{L}\p{N}]+/u).includes(t.kind) ? null : PROGRAM[t.kind]);
const smooth = !matchMedia('(prefers-reduced-motion: reduce)').matches;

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

  // ---- where we are. Only Home to a screen is a history entry, pushed inside the tap; a sheet is none:
  // Back closes it first. ----
  let stack: View[] = [{ v: 'home' }];
  let sheet: { name: SheetName; data?: string } | null = null;
  let tabId = 0;
  /** A tab being started: its view is open, its number not known yet. */
  let starting: { req: string; kind: Kind; project: string } | null = null;
  let wanted: number | null = null;
  /** Counts the tab views opened: one that is only given its number is still the same view. */
  let visit = 0;
  const top = (): View => stack[stack.length - 1];
  const looks = new Map<number, Look>();
  const look = (): Look => {
    let l = looks.get(tabId);
    if (!l) looks.set(tabId, (l = { view: 'screen', chosen: false, keysOnly: false, more: false, direct: false, stick: true, armed: 0 }));
    return l;
  };
  const push = (v: View): void => {
    // A tab left for something above it is opened again by Back.
    const under = top();
    if (under.v === 'tab' && tabId > 0) {
      under.id = tabId;
      leave();
    }
    stack.push(v);
    history.pushState({ kaava: 1 }, '');
    draw(true);
  };
  const back = (): void => history.back();
  addEventListener('popstate', () => {
    if (sheet) {
      sheet = null;
      history.pushState({ kaava: 1 }, '');
    } else if (stack.length > 1) {
      const left = stack.pop()!;
      if (left.v === 'tab') leave();
      const now = top();
      if (now.v === 'tab' && now.id !== undefined && tabId === 0) {
        if (!c.tab(now.id)) return back();
        enter(now.id);
        draw(true);
        return autoFit();
      }
    }
    draw(true);
  });
  const leave = (): void => {
    c.closeView();
    tabId = 0;
    starting = null;
  };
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
  function say(words: string, act?: [string, () => void]): void {
    if (toastOff) clearTimeout(toastOff);
    toastAt.replaceChildren(h('div.toast', { role: 'status' }, h('span', null, words), act ? h('button', { type: 'button', onclick: () => (toastAt.replaceChildren(), act[1]()) }, act[0]) : null));
    place();
    toastOff = setTimeout(() => toastAt.replaceChildren(), act ? 9000 : 4200);
  }
  function place(): void {
    const t = toastAt.firstElementChild as HTMLElement | null;
    if (!t) return;
    const over = [...view.querySelectorAll<HTMLElement>('.ask, .dock, .home-actions')].find((e) => e.offsetHeight > 0 && !(land() && e.classList.contains('ask')));
    t.style.bottom = `${over ? app.getBoundingClientRect().bottom - over.getBoundingClientRect().top + 10 : 24}px`;
  }
  c.onSay = (w) => say(w, /^Sent: /.test(w) && c.needs().some((t) => t.id !== tabId) ? ['Next question', () => open(c.needs().find((t) => t.id !== tabId)!.id)] : undefined);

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

  // ---- Home ----
  const when = (t: Tab): string => (t.since > 0 && (t.mark === 'need' || t.mark === 'work' || t.unseen) ? ago(t.since) : '');
  const toTab = (t: Tab, cls: string, current: boolean, ...inside: HTMLElement[]): HTMLElement => h(`button.row${cls}`, { type: 'button', 'aria-current': current && 'true', onclick: () => (shut(), open(t.id)) }, tabMark(t), ...inside);
  /** Two lines, where tabs of several projects stand together. */
  const tabRow = (t: Tab, current = false): HTMLElement => toTab(t, '', current, h('span.t', null, h('span.n', null, t.name), h('span.d', null, spot(t.color), `${t.project} · ${saying(t)}`)), h('span.w', null, when(t)));
  /** The section heading already describes activity. Keep the project and program together. */
  const activityRow = (t: Tab): HTMLElement => toTab(t, '', false, h('span.t', null, h('span.n', null, t.name), h('span.d', null, spot(t.color), t.mark === 'done' || t.mark === 'work' ? `${t.project} · ${PROGRAM[t.kind]}` : `${t.project} · ${saying(t)}`), t.gist ? h('span.gist', null, t.gist) : null), h('span.w', null, when(t)));
  /** One line, under its project: which agent it runs is a tag by its name; a quiet tab has no state to say. */
  const lineRow = (t: Tab): HTMLElement => {
    const quiet = t.alive && t.mark === 'idle';
    const word = !quiet ? [stateWord(t), when(t)].filter(Boolean).join(' · ') : t.kind === 'shell' ? 'Shell' : t.state === null ? 'Starting' : '';
    const tag = agentTag(t);
    return toTab(t, '.one', false, h('span.t.nt', null, h('span.n', null, t.name), tag ? h('span.tag', null, tag) : null), word ? h(`span.w.c-${quiet ? 'none' : t.mark}`, null, word) : h('span'));
  };
  /** Which projects were opened or folded by hand; the others fold while all is quiet in them. */
  let folds: Record<string, boolean> = {};
  try {
    folds = (JSON.parse(get('folds', '{}')) as Record<string, boolean> | null) ?? {};
  } catch {
    /* a kept value that can't be read is none */
  }
  function home(): void {
    let body = view.querySelector<HTMLElement>('.hbody');
    if (!body) {
      view.replaceChildren(
        h('header.hhead', null, icon('kaava'), h('h1'), h('span.link', { role: 'img' }), h('button.ib', { type: 'button', 'aria-label': 'Settings', onclick: () => push({ v: 'settings' }) }, icon('gear'))),
        h('div.off'),
        (body = h('main.scroll.hbody')),
        h('div.home-actions', null,
          h('button.btn', { type: 'button', onclick: () => show('tabs') }, icon('tabs'), 'All tabs'),
          h('button.btn.gold.fab', { type: 'button', 'aria-label': 'New tab', onclick: () => show('new') }, icon('plus'), 'New tab'),
        ),
      );
    }
    const q = (s: string): HTMLElement => view.querySelector<HTMLElement>(s)!;
    q('h1').textContent = c.pcName;
    // Connected is a dot; anything else is said in words by the strip under it.
    q('.link').setAttribute('aria-label', c.conn === 'live' ? 'Connected' : 'Not connected');
    q('.link').classList.toggle('bad', c.conn !== 'live');
    fill(q('.off'), c.conn + c.asOf, () => [strip()]);
    const projects = c.projects();
    const needs = c.needs();
    const all = c.tasks();
    const tabs = projects.flatMap((p) => p.groups.flatMap((g) => g.tabs));
    const working = tabs.filter((t) => t.mark === 'work');
    const failures = tabs.filter((t) => t.unseen && t.mark === 'fail');
    const fresh = tabs.filter((t) => t.unseen && t.mark === 'done');
    const key = JSON.stringify([projects, all, c.live, folds, Math.floor(Date.now() / 60_000)]);
    body.classList.toggle('old', c.conn !== 'live');
    fill(body, key, () => {
      const out: HTMLElement[] = [];
      const heading = (name: string, count: number) => h('h2.sec', null, name, h('span.total', null, String(count)));
      if (needs.length > 0) out.push(heading('Needs you', needs.length), h('div.asks', null, ...needs.map((t) => tabRow(t))));
      if (failures.length) out.push(heading('Failed', failures.length), h('div.card.failures', null, ...failures.map(activityRow)));
      if (working.length > 0) out.push(heading('Working', working.length), h('div.card.running', null, ...working.map(activityRow)));
      if (fresh.length > 0) out.push(heading('Finished', fresh.length), h('div.card.fresh', null, ...fresh.map(activityRow)));
      if (all.length > 0)
        out.push(
          h('div.card.tasksrow', null,
            h('button.row', { type: 'button', onclick: () => push({ v: 'tasks', lead: null }) }, mark(stageMark(inOrder(all)[0])), h('span.t', null, h('span.n', null, all.length === 1 ? '1 task' : `${all.length} tasks`), h('span.d', null, summary(all))), icon('fold')),
          ),
        );
      // Activity is a shortcut. The project directory always retains every tab and its mission.
      if (projects.length) out.push(heading('All projects', projects.length));
      for (const p of projects) {
        const { groups } = p;
        const inIt = groups.flatMap((g) => g.tabs);
        const failed = inIt.filter((t) => t.mark === 'fail').length;
        const hasOtherTabs = inIt.some((t) => t.mark !== 'work' && t.mark !== 'need' && !t.unseen);
        const isOpen = folds[p.id] ?? (hasOtherTabs && (projects.length === 1 || failed > 0));
        const count = inIt.length === 0 ? 'No tabs' : `${inIt.length} ${inIt.length === 1 ? 'tab' : 'tabs'}`;
        const summary = failed ? `${failed} failed` : count;
        const flip = (): void => {
          folds = { ...folds, [p.id]: !isOpen };
          put('folds', JSON.stringify(folds));
          home();
        };
        out.push(
          h(
            `section.card.proj${isOpen ? '.open' : ''}`,
            { 'aria-label': p.name },
            h('div.phead', null, h('h2', null, h('button.fold', { type: 'button', 'aria-expanded': String(isOpen), onclick: flip }, tile(p.name, p.color), h('span.pn', null, p.name), h('span.pc', null, isOpen ? '' : summary), icon('fold')))),
            ...(isOpen ? groups.flatMap((g) => [g.mission ? h('h3.mis', null, g.mission) : null, ...g.tabs.map(lineRow)]) : []),
            isOpen && !groups.length ? h('p.none', null, 'No tabs') : null,
          ),
        );
      }
      if (projects.length === 0) out.push(h('p.empty', null, c.conn === 'live' ? `No tabs open on ${c.pcName}.` : c.conn === 'connecting' ? 'Your tabs appear here once the PC answers.' : 'Nothing to show yet.'));
      return out;
    });
    (q('.fab') as HTMLButtonElement).disabled = !c.live;
  }

  // ---- tasks ----
  const from = (t: Task): string => {
    const lead = t.lead === null ? null : c.tab(t.lead);
    return lead ? ` · from ${lead.name}` : '';
  };
  /** As on the PC: one with something to look at opens what it changed; else its chat. */
  function openTask(t: Task): void {
    if (t.tab !== null && c.tab(t.tab) && t.files === 0 && ['making', 'not_begun', 'working', 'needs_you', 'unknown'].includes(t.stage)) open(t.tab);
    else push({ v: 'task', id: t.id });
  }
  /** `of`: the list is one tab's, and says so above. */
  const taskRow = (t: Task, of: boolean): HTMLElement =>
    h('button.row', { type: 'button', onclick: () => openTask(t) },
      mark(stageMark(t)),
      h('span.t', null,
        h('span.n', null, t.title),
        h('span.d', null, h(`span.c-${stageMark(t)}`, null, stageWords(t)), `${t.agent ? ` · ${PROGRAM[t.agent]}` : ''}${of ? '' : from(t)}`),
        t.same.length > 0 ? h('span.d.also', null, `Same files as ${named(t.same.map((s) => s.title))}`) : null,
      ),
      t.files > 0 ? linesEl(t.added, t.removed) : null,
    );
  const named = (titles: string[]): string => {
    const q = [...new Set(titles)].map((x) => `“${x}”`);
    return q.length < 2 ? (q[0] ?? '') : `${q.slice(0, -1).join(', ')} and ${q[q.length - 1]}`;
  };
  const givers = (): Tab[] => c.tabs().filter((t) => t.gives.length > 0);
  /** A screen above Home or a tab: its header, and a body of its own scroll. */
  function page(title: string, sub: string): HTMLElement {
    let body = view.querySelector<HTMLElement>('.tbody');
    if (!body) view.replaceChildren(h('header.thead', null, h('button.back', { type: 'button', 'aria-label': 'Back', onclick: back }, icon('back')), h('div.title', null, h('h1.n'), h('p.d'))), h('div.off'), (body = h('main.scroll.tbody')), h('div.foot'));
    q('.title .n').textContent = title;
    q('.title .d').textContent = sub;
    q('.title .d').hidden = sub === '';
    fill(q('.off'), c.conn + c.asOf, () => [strip()]);
    body.classList.toggle('old', c.conn !== 'live');
    return body;
  }
  /** What the closed window means here; the phone can't open it. */
  const closedNote = (): HTMLElement | null => (c.live && !c.windowOpen ? h('p.tnote', { role: 'status' }, "Kaava's window is closed on the PC. Agents go on, but counts may be old, and a new task needs the window open.") : null);
  function tasksView(lead: number | null): void {
    const all = inOrder(c.tasks().filter((t) => lead === null || t.lead === lead));
    const l = lead === null ? null : c.tab(lead);
    const body = page('Tasks', l ? `From ${l.name}` : '');
    fill(body, JSON.stringify([all, all.map(from), c.windowOpen, c.live]), () => [
      closedNote(),
      all.length > 0 ? h('div.card', null, ...all.map((t) => taskRow(t, l !== null))) : h('p.empty', null, 'No tasks open.'),
      h('p.tfoot', null, 'Each task is worked on in its own copy of the project. Bringing work into your folder, and removing a copy, is done on the PC.'),
    ]);
    const can = c.live && c.windowOpen && givers().some((t) => lead === null || t.id === lead);
    fill(q('.foot'), `${can}`, () => [h('div.home-actions', null, btn('Give a task', () => show('give', lead === null ? undefined : String(lead)), '.gold', !can))]);
  }
  const KIND: Record<Changed['kind'], string> = { changed: '', new: 'New', deleted: 'Deleted', renamed: 'Renamed' };
  const fileEl = (t: Task, f: Changed): HTMLElement => {
    const cut = f.path.lastIndexOf('/') + 1;
    const also = alsoBy(t, f.path);
    const words = [KIND[f.kind] && (f.was ? `Renamed from ${f.was}` : KIND[f.kind]), f.path.slice(0, cut).replace(/\/$/, '')].filter(Boolean).join(' · ');
    const el = fold(`f${t.id}/${f.path}`, h('details.tfile', null, h('summary', null, h('span.t', null, h('span.n', null, f.path.slice(cut)), words ? h('span.d', null, words) : null, also.length > 0 ? h('span.d.also', null, `Also changed by ${named(also)}`) : null), f.added === null ? null : linesEl(f.added, f.removed ?? 0), icon('fold')))) as HTMLDetailsElement;
    // Its lines are drawn when it is opened: a diff can be long.
    const more = (): void => {
      if (!el.open || el.childElementCount > 1) return;
      el.append(f.diff && f.diff.length > 0 ? diffEl(f.path, f.diff) : h('p.rsrc', null, f.added === null ? 'Not text, so there are no lines to show.' : f.kind === 'renamed' || f.added + (f.removed ?? 0) === 0 ? 'No lines changed.' : 'Its lines are too long to send. They are on the PC.'));
    };
    el.addEventListener('toggle', more);
    more();
    return el;
  };
  function taskView(id: number): void {
    const t = c.tasks().find((x) => x.id === id);
    if (!t) {
      // Removed on the PC. Said once the PC is there to say it.
      const body = page('Task', '');
      fill(body, `gone${c.live}`, () => [h('p.empty', null, c.live ? 'This task is no longer open on the PC.' : 'Nothing to show yet.')]);
      fill(q('.foot'), 'gone', () => []);
      return;
    }
    if (t.stage !== 'making') c.lookAt(t);
    const s = c.looked.get(id);
    const body = page(t.title, `${t.agent ? PROGRAM[t.agent] : 'Task'}${from(t)}`);
    const chat = t.tab !== null && c.tab(t.tab) ? t.tab : null;
    const reading = c.looking === id;
    const also = t.same.length > 0 ? `${named(t.same.map((x) => x.title))} changed some of the same files. Whichever is brought in second may not fit.` : '';
    const more = stageMore(t);
    const at = body.scrollTop;
    const drew = fill(body, JSON.stringify([t, s, c.live, c.windowOpen, chat, reading && !s]), () => {
      const n = s ? s.files.length + s.more : 0;
      return [
        closedNote(),
        h('section.tstate', null, h(`p.c-${stageMark(t)}`, null, mark(stageMark(t)), h('b', null, stageWords(t))), more ? h('p', null, more) : null, also ? h('p', null, also) : null),
        !s
          ? h('p.empty', { role: 'status' }, t.stage === 'making' ? 'What it changes shows up here.' : c.live ? 'Reading what it changed…' : 'What it changed is read once the PC answers.')
          : s.why
            ? h('div.tnone', null, h('p', null, `${s.why}.`), s.gone ? null : h('button.plain', { type: 'button', disabled: !c.live, onclick: () => c.lookAt(t, true) }, 'Try again'))
            : n === 0
              ? h('p.empty', null, t.stage === 'brought_in' ? 'Everything it changed is in your folder.' : 'Nothing changed so far.')
              : h('section', { 'aria-label': 'What it changed' }, h('h2.sec', null, n === 1 ? '1 file changed' : `${n} files changed`), h('div.card', null, ...s.files.map((f) => fileEl(t, f))), s.more > 0 || s.cut ? h('p.tfoot', null, s.more > 0 ? `${s.more} more files are on the PC.` : 'Part of the changes is only on the PC.') : null),
        h('p.tfoot', null, 'To bring this into your folder or remove the copy, use Kaava on the PC.'),
      ];
    });
    if (drew) body.scrollTop = at;
    fill(q('.foot'), `${chat}`, () => (chat === null ? [] : [h('div.home-actions', null, btn('Open its chat', () => open(chat), '.gold'))]));
  }
  /** Over a chat: the tasks given from it, or the task it is. */
  function taskStrip(): HTMLElement | null {
    if (land() || app.classList.contains('kbopen')) return null;
    const all = c.tasks();
    const own = all.find((t) => t.tab === tabId);
    const given = all.filter((t) => t.lead === tabId);
    const line = (m: Task, words: string, to: () => void): HTMLElement => h('button.strip.calm.tstrip', { type: 'button', onclick: to }, mark(stageMark(m)), h('span', null, words), icon('fold'));
    if (own) return line(own, `${stageWords(own)}${own.files > 0 ? ` · ${own.files === 1 ? '1 file' : `${own.files} files`}` : ''}`, () => push({ v: 'task', id: own.id }));
    if (given.length > 0) return line(inOrder(given)[0], `${given.length === 1 ? '1 task' : `${given.length} tasks`} · ${summary(given)}`, () => push({ v: 'tasks', lead: tabId }));
    return null;
  }

  // Giving one. What is written stays until it is given, whatever closes the sheet.
  let gift: { lead: number; agent: Agent; text: string } = { lead: 0, agent: 'codex', text: '' };
  let giftNote = '';
  let giftFill: () => void = () => {};
  function giveSheet(from?: string): [string, HTMLElement[], string?] {
    const only = from === undefined ? null : Number(from);
    if (only !== null) gift.lead = only;
    giftNote = '';
    const box = h('textarea.words', { id: 'gift', rows: 3, maxlength: MAX_TASK, 'aria-label': 'What should it do?', placeholder: 'What should it do?', autocapitalize: 'sentences' }) as HTMLTextAreaElement;
    box.value = gift.text;
    const [who, which, note] = [h('div'), h('div'), h('div', { role: 'status' })];
    const go = btn('Give the task', give, '.gold.full1') as HTMLButtonElement;
    box.addEventListener('input', () => ((gift.text = box.value), (giftNote = ''), giftFill()));
    function give(): void {
      const { lead, agent, text } = gift;
      const open = c.give(lead, agent, text, (why) => {
        if (why === null) {
          if (gift.text === text) gift.text = '';
          shut();
          const t = top();
          say(`${PROGRAM[agent]} has the task.`, t.v === 'tasks' ? undefined : ['See tasks', () => push({ v: 'tasks', lead: null })]);
          return;
        }
        giftNote = why === 'late' ? 'The PC has not answered, so it may have the task. Look at the list of tasks before you give it again.' : why === 'bad' ? "The PC didn't take these words." : refusalWords(why);
        if (sheet?.name === 'give') giftFill();
        else say(giftNote);
      });
      if (open) giftNote = '';
      giftFill();
    }
    giftFill = (): void => {
      const can = givers();
      const lead = can.find((t) => t.id === gift.lead) ?? (only === null ? (can.find((t) => t.id === tabId) ?? can[0]) : undefined);
      if (lead) {
        gift.lead = lead.id;
        if (!lead.gives.includes(gift.agent)) gift.agent = lead.gives[0];
      }
      const has = only === null ? 0 : c.tasks().filter((t) => t.lead === only).length;
      fill(who, JSON.stringify([can.map((t) => [t.id, t.name, t.project]), gift.lead, only]), () =>
        only !== null || can.length < 2 ? [lead ? h('p.gfrom', null, `From ${lead.name}, in its own copy of ${lead.project}.`) : null] : [field('From'), h('div.chips', null, ...can.map((t) => h('button', { type: 'button', 'aria-pressed': String(t.id === gift.lead), onclick: () => ((gift.lead = t.id), giftFill()) }, t.name)))],
      );
      fill(which, JSON.stringify([lead?.gives, gift.agent]), () => (lead ? [opts(lead.gives.map((a): [string, string] => [a, PROGRAM[a]]), gift.agent, (a) => ((gift.agent = a as Agent), giftFill()))] : []));
      const stop = !c.live ? "The PC can't be reached. Your words are kept here." : !c.windowOpen ? "Kaava's window is closed on the PC. Open it there to give a task." : !lead ? (has >= MOST_TASKS ? `This tab has ${MOST_TASKS} tasks open, the most it can. Remove one on the PC first.` : 'No open agent tab can be given a task now.') : notATask(gift.text);
      const words = stop ?? giftNote;
      fill(note, words, () => (words ? [h('p.gnote', null, words)] : []));
      go.disabled = stop !== null || c.giving || !gift.text.trim();
      go.textContent = c.giving ? 'Giving it…' : 'Give the task';
    };
    giftFill();
    return ['Give a task', [box, which, who, note, go], 'gift'];
  }

  // ---- a tab ----
  function open(id: number): void {
    if (!c.tab(id)) return;
    wanted = null;
    if (tabId === id && top().v === 'tab') return;
    enter(id);
    if (top().v === 'tab') draw(true);
    else push({ v: 'tab' });
    autoFit();
  }
  /** Makes `id` the tab shown. */
  function enter(id: number): void {
    const t = c.tab(id)!;
    tabId = id;
    visit += 1;
    starting = null;
    const l = look();
    Object.assign(l, { keysOnly: false, more: false, direct: false, stick: true, armed: Date.now() + 500 });
    if (!l.chosen) l.view = t.kind !== 'shell' || c.shells.get(id) ? 'read' : 'screen';
    fitted = false;
    c.view(id);
    c.sawTab(id);
  }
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
      return tabId === id && !fitted && top().v === 'tab' && look().view === 'screen' && (look().chosen || !c.shells.get(id)) && c.fits(tabId) && !!t?.alive && t.mark !== 'need' && !c.screen?.phone;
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
    const box = h('textarea', { rows: 1, id: 'say' }) as HTMLTextAreaElement;
    const key = (k: Key | string, words: string, label: string, cls = ''): HTMLElement => h(`button${cls}`, { type: 'button', 'aria-label': label, 'data-key': k, onclick: (e: Event) => press(k, e.currentTarget as HTMLElement) }, h('span', null, words));
    dock.append(
      h('div.noteat'),
      h('div.quick', { role: 'group', 'aria-label': 'Quick replies' }, ...QUICK.map(([words, now]) => h('button', { type: 'button', 'data-now': now ? '1' : '', 'aria-label': now ? `Send ${words} now` : `Insert ${words} into draft`, onclick: () => quick(words, now) }, words, now ? icon('up') : null))),
      h('div.keys', { role: 'group', 'aria-label': 'Keys' }, ...KEYS.map(([k, w, l, only]) => key(k, w, l, `${k === 'ctrl_c' ? '.stop' : w.length === 1 ? '.arrow' : ''}${only ? `.for-${only === 'shell' ? 'shell' : 'agent'}` : ''}`))),
      h('div.comp', null, h('button.side', { type: 'button', 'aria-label': 'More keys', onclick: () => ((look().more = !look().more), look().more && box.blur(), tabFill(), sizeUp()) }, icon('keys')), h('div.box', null, box), h('button.send', { type: 'button', onclick: () => (stopping() ? c.key(tabId, 'esc', `Asked ${c.tab(tabId)!.name} to stop`) : send()) }, h('span', null, icon('up')))),
      h('div.more', null, ...MORE.map(([k, w, l]) => key(k, w, l)), h('button.wide', { type: 'button', onclick: () => send(false) }, 'Insert without Enter'), h('button.wide.dir', { type: 'button', onclick: direct }, 'Type directly')),
    );
    const head = h(
      'header.thead',
      null,
      h('button.back', { type: 'button', onclick: back }, icon('back'), h('b')),
      h('button.title', { type: 'button', onclick: () => Date.now() - swiped > 300 && show('tabs') }, h('span.n'), h('span.d')),
      h('button.back.swap', { type: 'button', 'data-seg': 'screen', onclick: () => {
        const v = q('.swap').dataset.seg as Look['view'];
        Object.assign(look(), { view: v, chosen: true, stick: true, keysOnly: v === 'screen' && c.tab(tabId)?.mark === 'need' });
        tabFill(true);
        autoFit();
      } }),
      h('button.back.opt', { type: 'button', 'aria-label': 'Tab options', onclick: () => show('menu') }, icon('dots')),
    );
    view.replaceChildren(head, h('div.off'), h('div.tmid', null, h('div.term', { role: 'group', tabindex: 0, 'aria-label': 'Screen' }, h('div.grid', null, h('div.cur'))), h('div.read', { tabindex: 0 }), h('div.pills')), h('div.askat'), dock);
    rowEls.clear();
    box.value = c.drafts.get(tabId) ?? '';
    box.addEventListener('input', (e) => typed(e as InputEvent));
    box.addEventListener('compositionend', () => look().direct && typed(null));
    box.addEventListener('focus', () => ((look().more = false), tabFill(), kb(true)));
    box.addEventListener('blur', () => kb(false));
    box.addEventListener('keydown', hardware);
    const term = q('.term');
    term.addEventListener('scroll', () => {
      const l = look();
      l.stick = term.scrollTop + term.clientHeight >= term.scrollHeight - 30;
      const s = c.screen;
      // The oldest row kept is in sight: ask for what is above it, once.
      if (s && !l.stick && term.scrollTop < 60 && s.history < HISTORY_MOST && !s.alt && s.version > 0) c.view(s.id, HISTORY_MOST, true);
      pills();
    }, { passive: true });
    q('.read').addEventListener('scroll', () => pills(), { passive: true });
    drag(term);
    // Swipe the title sideways for the next tab; never from the edge, which is the phone's own Back.
    let x0: number | null = null;
    head.addEventListener('pointerdown', (e) => (x0 = e.clientX > 30 && innerWidth - e.clientX > 30 ? e.clientX : null));
    head.addEventListener('pointerup', (e) => {
      const d = x0 === null ? 0 : e.clientX - x0;
      x0 = null;
      const all = c.tabs();
      if (Math.abs(d) <= 60 || all.length < 2) return;
      swiped = Date.now();
      open(all[(all.findIndex((t) => t.id === tabId) + (d < 0 ? 1 : -1) + all.length) % all.length].id);
    });
    asked = false;
    armedMenu = null;
    tabFill(true);
  }
  let swiped = 0;
  /**
   * A full screen program keeps no history here: it scrolls itself. A finger drawn up or down its
   * screen is told to it, line by line, and glides on a little when let go, as a page does.
   */
  function drag(term: HTMLElement): void {
    let [x0, y0, y, at, speed, rest, lines, glide, soon] = [0, 0, 0, 0, 0, 0, 0, 0, 0];
    let own: boolean | null = null;
    const move = (px: number): void => {
      rest += px;
      const lh = GRID[gridStep][1];
      const n = Math.trunc(rest / lh);
      rest -= n * lh;
      lines -= n;
      if (lines !== 0 && !soon)
        soon = window.setTimeout(() => {
          soon = 0;
          c.scroll(tabId, lines);
          lines = 0;
        }, 50);
    };
    term.addEventListener('touchstart', (e) => {
      cancelAnimationFrame(glide);
      [x0, y0, y, at, speed, rest] = [e.touches[0].clientX, e.touches[0].clientY, e.touches[0].clientY, e.timeStamp, 0, 0];
      own = e.touches.length === 1 ? null : false;
    }, { passive: true });
    term.addEventListener('touchmove', (e) => {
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
    }, { passive: false });
    term.addEventListener('touchend', (e) => {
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
    }, { passive: true });
  }

  function tabFill(jump = false): void {
    if (top().v !== 'tab' || !view.querySelector('.term')) return;
    const t = c.tab(tabId);
    const l = look();
    if (!t && !starting) {
      // It is gone (closed here or at the PC).
      if (c.conn === 'live' && tabId !== 0) {
        leave();
        back();
      }
      return;
    }
    const kind = t?.kind ?? starting!.kind;
    const need = t?.mark === 'need';
    if (t && document.visibilityState === 'visible') c.sawTab(tabId);
    const others = c.needs().filter((x) => x.id !== tabId).length;
    fill(q('.back b'), String(others), () => [String(others)]);
    q('.back b').hidden = others === 0;
    q('.back').setAttribute('aria-label', `All tabs${others > 0 ? `. ${others} more need${others > 1 ? '' : 's'} you` : ''}`);
    const name = t?.name ?? PROGRAM[kind];
    const word = t ? stateWord(t) : 'Starting';
    const project = t?.project ?? starting!.project;
    const runs = kind === 'shell' ? '' : `${PROGRAM[kind]} · `;
    fill(q('.title .n'), name, () => [h('span', null, name), icon('fold')]);
    fill(q('.title .d'), runs + word + project + (t?.mark ?? '') + (t?.color ?? ''), () => [t ? tabMark(t) : mark('idle'), h('span', null, `${runs}${word} · ${project}`), spot(t?.color ?? null)]);
    q('.title').setAttribute('aria-label', `Switch tabs, current tab ${name}, ${project}, ${runs}${word}`);
    const [off, task] = [strip(), taskStrip()];
    fill(q('.off'), `${c.conn}${c.asOf}${task?.textContent ?? ''}${task?.firstElementChild?.getAttribute('class') ?? ''}`, () => [off, task]);
    // A conversation just begun in a tab started from here: from now on it is a chat.
    if (kind !== 'shell' && !l.chosen && l.view === 'screen' && chatOf()) l.view = 'read';
    // A shell is its commands, except while one of them has the whole screen.
    if (kind === 'shell' && !l.chosen && shellOf()) l.view = whole() ? 'screen' : 'read';
    // A question shows what came before it as text, over its card.
    const reading = need && !l.keysOnly ? true : l.view === 'read';
    // One button: the other way to see this tab.
    const sw = q('.swap');
    sw.dataset.seg = reading ? 'screen' : 'read';
    sw.setAttribute('aria-label', reading ? 'Show the terminal' : kind === 'shell' ? (shellOf() ? 'Show the commands' : 'Show as text') : 'Show the chat');
    fill(sw, sw.dataset.seg, () => [icon(reading ? 'term' : 'chat')]);
    q('.term').hidden = reading;
    q('.read').hidden = !reading;
    q('.tmid').classList.toggle('stale', c.conn !== 'live');
    if (fitWaits && !c.shellUnsaid(tabId)) autoFit();
    card(t);
    dockFill(t, kind, name);
    if (reading) read(t);
    else grid(jump);
    pills();
  }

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
    const s = c.screen;
    const near = !el.dataset.k || el.scrollTop + el.clientHeight >= el.scrollHeight - 30;
    const answer = c.answers.get(tabId);
    const need = t?.mark === 'need' && !look().keysOnly;
    const chat = need && land() ? null : chatOf();
    el.classList.toggle('over', need && !land() && !chat);
    const shell = t?.kind === 'shell' ? shellOf() : null;
    el.classList.toggle('chatting', !!chat || !!shell);
    if (chat) return ((drawnShell = null), chatFill(el, t!));
    drawnChat = null;
    if (shell) return shellFill(el, shell);
    drawnShell = null;
    const wrapped = (rows: Row[]): HTMLElement => h('div.rtext', null, ...hanging(joinRows(rows, s?.cols).trim()));
    const m = need ? c.menu() : null;
    const byAnswer = !need && t?.kind !== 'shell' && !!answer;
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
    const near = fresh || (parts.size > 0 && !parts.has(newest)) || el.scrollTop + el.clientHeight >= el.scrollHeight - 60;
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
          terminal: () => (Object.assign(look(), { view: 'screen', chosen: true }), tabFill(true)),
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
  /** The tab's chat, once there is something in it. */
  const chatOf = (): Chat | null => {
    const x = tabId > 0 ? c.chats.get(tabId) : null;
    return x && (x.items.length > 0 || c.sent.has(tabId)) ? x : null;
  };
  /** Send is Stop: it works, and nothing is written. */
  const stopping = (): boolean => {
    const t = c.tab(tabId);
    return c.live && t?.mark === 'work' && look().view === 'read' && !look().direct && c.pending === null && !q<HTMLTextAreaElement>('#say').value.trim();
  };
  /** The calls and messages opened by hand. */
  const opened = new Set<string>();
  let drawnChat: { tab: number; conv: string; parts: Array<{ key: string; el: HTMLElement }> } | null = null;
  const fold = (key: string, el: HTMLElement): HTMLElement => {
    const d = el as HTMLDetailsElement;
    d.open = opened.has(key);
    d.addEventListener('toggle', () => (d.open ? opened.add(key) : opened.delete(key)));
    return d;
  };
  const asking = (): boolean => c.tab(tabId)?.mark === 'need';
  const callEl = (x: Call): HTMLElement => {
    const more = callMore(x);
    // Show a single edit path in its diff header. Until the details arrive, keep the original path.
    const isEditPath = more && !more.includes('\n') && /^(Edit|Write|MultiEdit|NotebookEdit|apply_patch)$/.test(x.tool);
    const line = [h('span.cw', null, callWords(x)), x.state === 'failed' ? h('span.cf', null, 'failed') : x.state === 'open' ? h('span.co', null, asking() ? 'waiting for you' : 'running') : null];
    if (!more && !c.canStep) return h('div.call', null, h('div.cl', null, ...line));
    const el = fold(x.id, h('details.call', null, h('summary', null, ...line, icon('fold')), more ? h(isEditPath ? 'pre.edit-path' : 'pre', { tabindex: 0 }, more) : null));
    if (c.canStep) {
      const key = c.stepKey(tabId, x.id, x.state);
      const out = stepEl(c.steps.get(key), x.state === 'open');
      out.dataset.step = key;
      hideRepeatedPath(el, c.steps.get(key));
      out.dataset.open = x.state === 'open' ? '1' : '';
      out.dataset.wait = c.steps.get(key) === undefined ? '1' : '';
      el.append(out);
      const id = tabId;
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
  const bitEl = (b: Bit, key: string): HTMLElement => {
    if (b.kind === 'said') return h('div.bit.said-by', null, answerEl(b.text));
    if (b.kind === 'noted') return h('div.bit.noted', null, ...inlineText(b.text));
    if (b.kind === 'you') {
      const long = b.text.length > 700 || b.text.split('\n').length > 12;
      const el = h(`div.bit.you${long && !opened.has(key) ? '.long' : ''}`, null, h('div.bub', null, h('span.sr', null, 'You: '), ...inlineText(b.text)));
      if (long && !opened.has(key)) el.append(h('button.plain', { type: 'button', onclick: () => (opened.add(key), el.classList.remove('long'), el.lastElementChild!.remove()) }, 'Show all'));
      return el;
    }
    if (b.calls.length === 1) return h('div.bit.did', null, callEl(b.calls[0]));
    const failed = b.calls.filter((x) => x.state === 'failed').length;
    return h('div.bit.did', null, fold(`g${b.calls[0].id}`, h('details.call.many', null, h('summary', null, h('span.cw', null, sumWords(b.calls)), failed > 0 ? h('span.cf', null, `${failed} failed`) : null, icon('fold')), h('div.calls', null, ...b.calls.map(callEl)))));
  };
  /** Only what changed is drawn again: what is open, selected or being read stays. */
  function chatFill(el: HTMLElement, t: Tab): void {
    const chat = c.chats.get(tabId)!;
    const fresh = !drawnChat || drawnChat.tab !== tabId || drawnChat.conv !== chat.conv || !el.querySelector('.chat');
    if (fresh) {
      delete el.dataset.k;
      el.replaceChildren(h('div.in.chat', { role: 'log', 'aria-label': `Conversation with ${PROGRAM[t.kind]}` }));
      drawnChat = { tab: tabId, conv: chat.conv, parts: [] };
    }
    const near = el.scrollTop + el.clientHeight >= el.scrollHeight - 60;
    const list = el.querySelector<HTMLElement>('.chat')!;
    const want: Array<{ key: string; make: () => HTMLElement }> = [];
    if (chat.more) want.push({ key: `more${c.canEarlier(tabId)}`, make: () => (c.canEarlier(tabId) ? h('button.plain.earlier', { type: 'button', onclick: () => c.earlier(tabId) }, 'Show earlier') : h('p.rsrc.earlier', null, 'The rest is on the PC.')) });
    const all = bits(chat.items);
    let before: number | null = null;
    all.forEach((b, i) => {
      if (b.kind !== 'did' && b.at !== null) {
        const at = b.at;
        if (b.kind === 'you' && (before === null || at - before > PAUSE_MS)) want.push({ key: `t${at}`, make: () => h('p.rsrc.time', null, stamp(at)) });
        before = at;
      }
      const key = b.kind === 'did' ? `d${b.calls.map((x) => x.id + x.state).join()}${asking() && b.calls.some((x) => x.state === 'open')}` : `${b.kind}${b.at ?? i}/${b.text.length}/${b.text.slice(0, 40)}`;
      want.push({ key, make: () => bitEl(b, key) });
    });
    // The answer it ended on, to take along.
    const last = all[all.length - 1];
    if (t.mark !== 'work' && last?.kind === 'said' && last.text.length > 60) want.push({ key: `c${last.at}/${last.text.length}`, make: () => copyEl('.plain.cpa', 'Copy answer', () => last.text) });
    // Sent, but not taken up: it is waiting its turn, or was no message (a menu's answer).
    const waiting = (c.sent.get(tabId) ?? []).filter((s) => t.mark === 'work' || Date.now() - s.at < 10_000);
    for (const s of waiting) want.push({ key: `w${s.at}`, make: () => h('div.bit.you.wait-its-turn', null, h('div.bub', null, s.text), h('p.rsrc', null, t.mark === 'work' ? 'Sent. It reads this when it can.' : 'Sent')) });
    if (t.mark === 'work') {
      const end = all[all.length - 1];
      // One call alone already says it is running, in its own line.
      const now = end?.kind === 'did' && end.calls.length > 1 ? end.calls.filter((x) => x.state === 'open').pop() : undefined;
      const words = `Working${t.since > 0 && ago(t.since) !== 'now' ? ` · ${ago(t.since)}` : ''}${now ? ` · ${callWords(now)}` : ''}`;
      want.push({ key: `now${words}`, make: () => h('div.bit.now', null, mark('work'), h('span', null, words)) });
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
      if (t.mark !== 'work' && end && (end === list.lastElementChild || end.nextElementSibling?.classList.contains('cpa')) && end.offsetHeight > el.clientHeight - 40) el.scrollTop = end.offsetTop - el.offsetTop - 12;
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

  function dockFill(t: Tab | null, kind: Kind, name: string): void {
    const l = look();
    const need = t?.mark === 'need';
    const dead = !!t && !t.alive;
    const ok = c.live && !!t && !dead;
    const box = q<HTMLTextAreaElement>('#say');
    q('.dock').hidden = need && !l.keysOnly;
    q('.more').hidden = !l.more;
    q('.side').setAttribute('aria-expanded', String(l.more));
    q('.quick').hidden = !(ok && kind !== 'shell' && l.view === 'read' && !need && !l.more && !l.direct && t!.mark !== 'work' && c.pending === null && !box.value && chatOf() !== null);
    q('.box').className = `box${kind === 'shell' ? ' cmd' : ''}${l.direct ? ' direct' : ''}`;
    q('.dir').textContent = l.direct ? 'Stop typing directly' : 'Type directly';
    q('.dir').setAttribute('aria-pressed', String(l.direct));
    q('.comp').hidden = dead;
    // Reading an agent's answer needs no keys: the text box is enough, and More brings them.
    q('.keys').hidden = dead || (kind !== 'shell' && l.view === 'read' && !l.keysOnly && !l.more);
    q('.for-agent').hidden = kind === 'shell';
    q('.for-shell').hidden = kind !== 'shell';
    for (const b of view.querySelectorAll<HTMLButtonElement>('.keys button, .more button')) b.disabled = !ok;
    // A shell's box is plain: no capitals, no corrections. An agent's is for prose.
    const shell = kind === 'shell';
    for (const [k, v] of Object.entries({ autocapitalize: shell ? 'off' : 'sentences', autocorrect: shell ? 'off' : 'on', autocomplete: 'off', spellcheck: String(!shell) })) if (box.getAttribute(k) !== v) box.setAttribute(k, v);
    const to = l.direct ? `Keys go straight to ${name}` : `To ${name}`;
    box.placeholder = to;
    box.setAttribute('aria-label', to);
    const sendB = q<HTMLButtonElement>('.send');
    const stop = stopping();
    sendB.disabled = !stop && (!ok || need || l.direct || !box.value.trim() || c.pending !== null);
    sendB.setAttribute('aria-label', stop ? `Stop ${PROGRAM[kind]}` : `Send to ${name}`);
    if (sendB.classList.contains('halt') !== stop) {
      sendB.classList.toggle('halt', stop);
      sendB.firstElementChild!.replaceChildren(icon(stop ? 'stop' : 'up'));
    }
    const slow = c.pending?.tab === tabId ? Date.now() - c.pending.at : 0;
    const act = (words: string, f: () => void): HTMLElement => h('button', { type: 'button', onclick: f }, words);
    const [k, note]: [string, () => HTMLElement | null] = dead
      ? ['dead' + c.live, () => h('div.endd', null, h('p', null, `Ended${t.exitCode === null ? '' : ` with code ${t.exitCode}`}. Its text stays until you close the tab.`), h('button.btn', { type: 'button', disabled: !c.live, onclick: () => show('close') }, 'Close tab…'))]
      : c.unsure === tabId
        ? ['unsure', () => h('div.note.warn', { role: 'alert' }, h('p', null, 'The connection dropped while this was being sent. It may have arrived. Check the screen before you send it again.'), act('OK', () => ((c.unsure = null), tabFill())))]
        : c.conn !== 'live' && box.value.trim()
          ? ['kept', () => h('div.note', null, h('p', null, 'Your text is kept here. It is never sent by itself.'))]
          : need
            ? ['need', () => h('div.note.warn', null, h('p', null, 'Enter selects the highlighted answer. Message sending is paused.'), act('Show choices', () => ((l.keysOnly = false), tabFill(true))))]
            : slow > 400
              ? [`slow${Math.floor(slow / 500)}`, () => h('div.note', null, h('p', null, `Sending… ${(slow / 1000).toFixed(1)} s`))]
              : c.screen?.fast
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
    box.style.height = `${Math.min(132, Math.max(44, box.scrollHeight))}px`;
  }

  // ---- the question: the program's own words, read from its screen ----
  /** What is asked about in a box of its own; the last words, the question itself, the strongest. */
  const questionEls = (m: Menu): HTMLElement[] => m.parts.map((p, i) => (p.code ? codeEl(p.text) : wordsEl(p.text, i === m.parts.length - 1 ? '.asks-it' : '')));
  function card(t: Tab | null): void {
    const at = q('.askat');
    const mid = q('.tmid');
    const l = look();
    if (t?.mark !== 'need' || l.keysOnly) {
      at.replaceChildren();
      mid.querySelector('.ask')?.remove();
      mid.classList.remove('asking');
      asked = false;
      armedMenu = null;
      return;
    }
    const m = c.menu();
    const words = m ? m.body + m.choices.map((x) => x.text + x.sub).join('|') : 'none';
    const text = m ? '' : joinRows(c.shown().slice(-18), c.screen?.cols).trim();
    const key = [words, text, c.live, c.picking, ago(t.since), land(), l.armed > Date.now()].join('/');
    const old = view.querySelector<HTMLElement>('.ask');
    if (old?.dataset.k === key) return;
    const moved = armedMenu !== null && m !== null && armedMenu.key !== words;
    // Buttons count only half a second after they appear or change under the finger.
    if (moved || !old) {
      l.armed = Date.now() + 500;
      setTimeout(tabFill, 520);
    }
    armedMenu = m ? { key: words, menu: m } : null;
    const scrolled = old?.querySelector('.ab')?.scrollTop ?? 0;
    const who = `${PROGRAM[t.kind]} is asking`;
    const off = !c.live || c.picking !== null;
    const btn = (k: Key, w: string, label: string, cls = ''): HTMLElement => h(`button.btn${cls}`, { type: 'button', disabled: off, 'aria-label': label, onclick: (e: Event) => press(k, e.currentTarget as HTMLElement) }, w);
    const body = h('div.ab', { tabindex: 0 });
    if (m) {
      if (!land()) body.append(h('div.qt', null, ...questionEls(m)));
      body.append(h('div.cs', null, ...m.choices.map((x, i) => h(`button.ch${c.picking === i ? '.on' : ''}`, { type: 'button', disabled: off, onclick: () => Date.now() >= l.armed && c.pick(t.id, i, m) }, h('i', null, String(i + 1)), h('span', null, c.picking === i ? `Choosing: ${x.text}` : x.text, x.sub ? h('small', null, x.sub) : null)))));
    } else if (!land()) body.append(h('div.qt.raw', null, ...hanging(text)));
    const fold = h('div.morebelow', { hidden: true }, 'More below');
    const next = h(
      'section.ask',
      { 'aria-label': who },
      h('div.ah', null, mark('need'), h('h2', null, who), h('span.w', null, ago(t.since) === 'now' ? 'just now' : ago(t.since))),
      body,
      fold,
      h(
        'div.af',
        null,
        m ? null : h('p', null, "Kaava can't tell these choices apart, so it shows no buttons for them. Move with the arrows, then Enter."),
        m ? null : h('div.duo', null, btn('up', '↑', 'Up'), btn('down', '↓', 'Down'), btn('esc', 'Esc', 'Escape'), btn('enter', 'Enter', 'Enter', '.gold')),
        h('button.plain', { type: 'button', onclick: () => ((l.keysOnly = true), (l.view = 'screen'), tabFill(true)) }, m ? 'Use terminal keys' : 'All the keys'),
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
    if (moved && c.picking === null) say('The question changed. Read it again.');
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
    c.drafts.set(tabId, box.value);
    if (c.unsure === tabId) c.unsure = null;
    tabFill();
  }
  let pasted = false;
  /** A reply in one tap; a command that changes the conversation is only written, for Send. */
  function quick(words: string, now: boolean): void {
    const t = c.tab(tabId);
    const box = q<HTMLTextAreaElement>('#say');
    if (!t || box.value || t.mark === 'work' || t.mark === 'need' || Date.now() < look().armed) return;
    if (now) c.sendText(tabId, words, { enter: true });
    else {
      box.value = words;
      c.drafts.set(tabId, words);
    }
    tabFill();
  }
  function send(enter = true, lines = false): void {
    const box = q<HTMLTextAreaElement>('#say');
    const l = look();
    let text = box.value.replace(/\s+$/, '');
    if (!text || Date.now() < l.armed) return;
    if (enter && c.tab(tabId)?.mark === 'need') return;
    if (!pasted) text = plain(text);
    l.stick = true;
    if (c.sendText(tabId, text, { enter, lines })) {
      box.value = '';
      pasted = false;
      tabFill();
    }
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
    if (id !== tabId || top().v !== 'tab') return;
    const box = view.querySelector<HTMLTextAreaElement>('#say');
    if (box && !look().direct) box.value = c.drafts.get(id) ?? '';
  };
  c.onLines = (id) => id === tabId && show('lines');

  // ---- sheets ----
  function start(project: string, kind: Kind): void {
    const p = c.projects().find((x) => x.id === project);
    if (!p || !c.live) return;
    shut();
    tabId = 0;
    visit += 1;
    c.closeView();
    looks.delete(0);
    c.drafts.delete(0);
    starting = { req: '', kind, project: p.name };
    if (top().v !== 'tab') push({ v: 'tab' });
    else draw(true);
    const [cols, rows] = phoneSize();
    starting.req = c.start(project, kind, cols, rows);
    // Inside the tap: iOS opens the keyboard for nothing else.
    q<HTMLTextAreaElement>('#say').focus({ preventScroll: true });
  }
  c.onStarted = (req, id) => {
    if (starting?.req !== req) return;
    starting = null;
    const box = q<HTMLTextAreaElement>('#say');
    c.drafts.set(id, box.value);
    looks.set(id, { ...look(), view: 'screen', armed: 0 });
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
  const opts = (list: Array<[string, string]>, cur: string, f: (v: string) => void): HTMLElement => h('div.opts', { role: 'group' }, ...list.map(([v, w]) => h('button', { type: 'button', 'aria-pressed': String(v === cur), onclick: () => f(v) }, w)));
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
    if (top().v !== 'tab') return;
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
  const SHEETS: Record<SheetName, (data?: string) => [string, HTMLElement[], string?]> = {
    give: giveSheet,
    tabs: () => ['Tabs', [...[...c.needs(), ...c.tabs().filter((t) => t.mark !== 'need')].map((t) => tabRow(t, t.id === tabId)), h('div.pad1', null, btn('New tab', () => show('new'), '.full1', !c.live))], 'flush'],
    new: (p) => {
      const projects = c.projects().filter((x) => x.id !== '');
      const cur = p ?? projects.find((x) => x.name === c.tab(tabId)?.project)?.id ?? projects[0]?.id;
      if (!cur) return ['New tab', [h('p', null, 'Open Kaava on the PC once, so this phone knows your projects.')]];
      return [
        'New tab',
        [field('Project'), h('div.chips', null, ...projects.map((x) => h('button', { type: 'button', 'aria-pressed': String(x.id === cur), onclick: () => show('new', x.id) }, x.name))), field('Start'), h('div.kind', null, ...([['shell', 'Shell', "In this project's folder"], ['claude', 'Claude', 'Runs claude'], ['codex', 'Codex', 'Runs codex']] as Array<[Kind, string, string]>).map(([k, n, d]) => h('button.btn', { type: 'button', disabled: !c.live, onclick: () => start(cur, k) }, h('span', null, n, h('small', null, d)))), givers().length > 0 ? h('button.btn', { type: 'button', disabled: !c.live, onclick: () => show('give') }, h('span', null, 'A task', h('small', null, 'An agent in its own copy of the project'))) : null)],
      ];
    },
    menu: () => {
      const t = c.tab(tabId);
      const s = c.screen;
      const a = c.answers.get(tabId);
      return [
        t?.name ?? 'Tab',
        [
          field('Terminal width'),
          opts([['pc', 'PC width'], ['phone', 'Fit phone']], s?.phone ? 'phone' : 'pc', (v) => {
            shut();
            if (v === 'phone') {
              Object.assign(look(), { view: 'screen', chosen: true });
              draw();
              fit();
            } else {
              c.unfit(tabId);
              say("Back to the PC's width.");
            }
          }),
          field('Text size'),
          sizes(),
          field('Copy'),
          h('div.duo', null, btn('Last answer', () => a && copy(a.text), '', !a), btn('Screen', () => copy(allRows().map(rowText).join('\n').trim()), '', !s)),
          ...(t && c.canTask && t.kind !== 'shell' && !c.tasks().some((x) => x.tab === t.id) ? [field('Task'), btn('Give a task…', () => show('give', String(t.id)), '.full1', !c.live)] : []),
          field('Tab'),
          btn('Close tab…', () => show('close'), '.bad.full1', !c.live || !t),
        ],
      ];
    },
    close: () => {
      const t = c.tab(tabId);
      const name = t?.name ?? 'this tab';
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
    const el = h(`div.sheet${first && smooth ? '.in' : ''}`, { role: 'dialog', 'aria-modal': 'true', 'aria-label': title, tabindex: -1 }, h('div.sh', null, h('h2', null, title), h('button.ib', { type: 'button', 'aria-label': 'Close this panel', onclick: shut }, icon('x'))), h(`div.sb${cls ? `.${cls}` : ''}`, null, ...body));
    sheets.replaceChildren(h('div.shade', { onclick: shut }), el);
    if (first) el.focus({ preventScroll: true });
  }

  // ---- Settings ----
  let words = '';
  function settings(): void {
    const on = c.push?.on === true;
    const row = (title: string, sub: string, state: boolean, f: () => void, disabled = false): HTMLElement => h('button.li', { type: 'button', role: 'switch', 'aria-checked': String(state), disabled, onclick: f }, h('span.t', null, title, h('small', null, sub)), h('span.sw'));
    const key = JSON.stringify([policy, on, c.live, c.pinSet, words, gridStep, readStep, c.pcName]);
    fill(view, key, () => [
      h('header.thead', null, h('button.back', { type: 'button', 'aria-label': 'Back', onclick: back }, icon('back')), h('div.title', null, h('h1.n', null, 'Settings'))),
      h(
        'main.scroll.set',
        null,
        h('h2.sec', null, 'Terminal width'),
        h(
          'div.in16',
          null,
          opts([['auto', 'Auto'], ['pc', 'PC width'], ['phone', 'Fit phone']], policy, (v) => ((policy = v as Policy), put('size', v), draw())),
          h('p', null, { auto: `Fits a tab to this phone as you open it, when nobody has used the PC for ${AWAY_MS / 60_000} minutes. Otherwise it keeps the PC's width.`, pc: "Keeps the PC's width. You can still fit one tab at a time.", phone: 'Always fits the tab to this phone, even while someone is at the PC. The PC shows it narrow too.' }[policy]),
        ),
        h('h2.sec', null, 'Text size'),
        h('div.in16', null, sizes()),
        alertsPossible(env)
          ? row('Alerts', words || 'When a tab needs you, finishes or fails.', on, () => void toggleAlerts(!on), !c.live || !c.push)
          : h('div.li', null, h('span.t', null, 'Alerts', h('small', null, env.ios ? 'Only from the Home Screen: Share, then Add to Home Screen. Pair there.' : 'This browser has no notifications.'))),
        row('Ask for a PIN', 'After 5 minutes away. Five wrong tries lock this phone out until the PIN is removed on the PC.', c.pinSet, () => (c.pinSet ? c.setPin(null) : push({ v: 'pin', first: false })), !c.live),
        h('div.li', null, h('span.t', null, c.pcName, h('small', null, 'Paired, over your Tailscale network')), btn('Unpair…', unpair)),
      ),
    ]);
  }
  let sure = 0;
  function unpair(): void {
    if (Date.now() - sure < 4000) {
      history.back();
      void link.unpair();
      return;
    }
    sure = Date.now();
    say('Press Unpair again to unpair this phone.');
  }
  async function toggleAlerts(on: boolean): Promise<void> {
    words = '';
    words = (await (on ? alertsOn(c) : alertsOff(c))) ?? '';
    draw();
  }

  // ---- the PIN: asked of a locked phone, or set ----
  let pin = '';
  let firstPin = '';
  function pinPad(title: string, sub: string, done: (p: string) => void, skip?: () => void): void {
    const dots = h('div.dots', { 'aria-hidden': 'true' }, ...Array.from({ length: 6 }, () => h('i')));
    const show6 = (): void => [...dots.children].forEach((d, i) => d.classList.toggle('f', i < pin.length));
    const tap = (d: string): void => {
      pin = d === 'x' ? pin.slice(0, -1) : (pin + d).slice(0, 6);
      show6();
      if (pin.length < 6) return;
      const p = pin;
      pin = '';
      setTimeout(() => (show6(), done(p)), 120);
    };
    fill(view, `pin${title}${sub}`, () => [
      h('main.full.mid', null, h('h1', null, title), h('p', { role: 'status' }, sub), dots, h('div.pad', null, ...'123456789'.split('').map((d) => h('button', { type: 'button', onclick: () => tap(d) }, d)), h('span'), h('button', { type: 'button', onclick: () => tap('0') }, '0'), h('button', { type: 'button', 'aria-label': 'Delete', onclick: () => tap('x') }, '⌫')), h('div.sp'), skip ? btn('Not now', skip) : null),
    ]);
  }
  function setPin(first: boolean): void {
    const done = (): void => (first ? ((stack = [{ v: 'home' }]), draw(true)) : back());
    if (!firstPin) return pinPad('Choose a PIN', 'Six digits. Whoever holds this phone unlocked can run commands on your PC; the PIN is asked after 5 minutes away.', (p) => ((firstPin = p), draw(true)), first ? done : undefined);
    pinPad('The same PIN again', 'So it is the one you meant.', (p) => {
      if (p === firstPin) {
        c.setPin(p);
        say('PIN set.');
        firstPin = '';
        done();
      } else {
        firstPin = '';
        say("They weren't the same. Start again.");
        draw(true);
      }
    });
  }

  // ---- drawing ----
  const pairing = pairViews(view, link, c, env, () => {
    stack = [{ v: 'pin', first: true }];
    draw(true);
  });
  let shown = '';
  function draw(fresh = false): void {
    // Not paired, a phone away behind its PIN, or a PC with nothing to show: before everything else.
    if (pairing.draw(fresh)) {
      shown = 'pair';
      return;
    }
    const v = top();
    const whole = c.conn === 'off' || c.conn === 'old' ? 'word' : c.locked !== null ? 'locked' : v.v;
    const key = whole + (whole === 'tab' ? visit : whole === 'task' ? (v as { id: number }).id : '');
    if (key !== shown || (fresh && whole !== 'home')) {
      if (key !== shown) {
        view.replaceChildren();
        delete view.dataset.k;
        toastAt.replaceChildren();
      }
      const build = key !== shown;
      shown = key;
      if (whole === 'tab' && build) tabView();
    }
    if (whole === 'word') {
      const [t, p] = c.conn === 'off' ? [`Kaava Remote is off on ${c.pcName}`, "Turn it on in Kaava's Settings on the PC, then open this again."] : ['Update Kaava on the PC', "This phone's app is newer than the Kaava running there."];
      fill(view, t, () => [h('main.full.mid', null, h('h1', null, t), h('p', null, p), h('div.sp'), btn('Try again', () => location.reload(), '.gold'))]);
    } else if (whole === 'locked') {
      if (c.locked === 0) fill(view, 'out', () => [h('main.full.mid', null, h('h1', null, 'This phone is locked out'), h('p', null, "Too many wrong PINs. Remove the PIN in Kaava's Settings on the PC, then try again."), h('div.sp'), btn('Try again', () => location.reload(), '.gold'))]);
      else pinPad('Enter your PIN', c.locked === 5 ? `To open ${c.pcName}.` : `Wrong PIN. ${c.locked} ${c.locked === 1 ? 'try' : 'tries'} left.`, (p) => c.unlock(p));
    } else if (v.v === 'home') home();
    else if (v.v === 'tasks') tasksView(v.lead);
    else if (v.v === 'task') taskView(v.id);
    else if (v.v === 'settings') settings();
    else if (v.v === 'pin') setPin(v.first);
    else tabFill(fresh);
    // A tab's own sheets go with it; the list of tabs is Home's too.
    if (sheet && whole !== 'tab' && (['menu', 'close'].includes(sheet.name) || (sheet.name === 'tabs' && whole !== 'home'))) shut();
    if (sheet?.name === 'give') giftFill();
    if (wanted !== null && c.live && c.tab(wanted)) open(wanted);
    sizeUp();
  }

  // ---- the visible viewport: iOS shrinks it for the keyboard, and may shift it ----
  const vv = window.visualViewport;
  let fullH = innerHeight;
  let lastW = innerWidth;
  function sizeUp(): void {
    const height = vv?.height ?? innerHeight;
    app.style.setProperty('--vvh', `${height}px`);
    app.style.setProperty('--vvt', `${vv?.offsetTop ?? 0}px`);
    const turned = Math.abs(innerWidth - lastW) > 40;
    if (height > fullH || turned) fullH = height;
    lastW = innerWidth;
    app.classList.toggle('kbopen', fullH - height > 120);
    app.classList.toggle('short', height < 420);
    const sideways = innerWidth > 560 && fullH < 520;
    if (sideways !== land()) {
      app.classList.toggle('land', sideways);
      if (top().v === 'tab') tabFill(true);
    }
    // Turned while fitted: fitted again once the turn has settled.
    if (turned && c.screen?.phone) setTimeout(() => top().v === 'tab' && c.screen?.phone && fit(true), 500);
    if (top().v === 'tab' && look().stick) requestAnimationFrame(() => {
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
  document.addEventListener('mousedown', (e) => (e.target as HTMLElement).closest('.keys, .more, .comp button') && e.preventDefault());
  app.addEventListener('click', (e) => {
    const a = (e.target as HTMLElement).closest<HTMLElement>('[data-url]');
    if (!a) return;
    e.preventDefault();
    show('link', a.dataset.url);
  });
  addEventListener('keydown', (e) => e.key === 'Escape' && shut());
  document.addEventListener('selectionchange', () => held && getSelection()?.isCollapsed && tabFill());
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible') draw();
  });

  // One drawing a frame, however much comes in.
  // A newer page is on the PC: taken as soon as nothing would be lost by it, and back at the same tab.
  let newer = false;
  function renew(): void {
    // Still to be paired: only while nothing has been typed or scanned.
    const idle = link.state.peek().kind === 'unpaired' && !view.querySelector('video') && !view.querySelector<HTMLInputElement>('#pcode')?.value;
    if (!newer || (shown === 'pair' && !idle) || top().v === 'pin' || sheet || starting || c.pending || c.picking !== null || c.unsure !== null || look().direct || app.classList.contains('kbopen') || [...c.drafts.values()].some((d) => d.trim() !== '')) return;
    newer = false;
    if (top().v === 'tab' && tabId > 0) history.replaceState(history.state, '', `#session=${tabId}`);
    location.reload();
  }
  let due = false;
  c.onChange = () => {
    if (due) return;
    due = true;
    requestAnimationFrame(() => {
      due = false;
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
