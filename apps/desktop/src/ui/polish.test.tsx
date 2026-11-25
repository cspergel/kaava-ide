// @vitest-environment jsdom
// The polish pass (C2, after the owner's review against the prototype): the rail's cards open their
// session as a whole (click and keyboard), with ⋯ next in the tab order; the activity timeline's
// parts; the tabs' agent icons; the status bar's connection in a word; Customize's icons and checks.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '../testing/render';
import { waiting, world, type World } from '../testing/status-world';
import { CustomizeButton, CustomizeMenu } from './Customize';
import { Rail } from './Rail';
import { ConnectionStatus, connectionWord } from './StatusBar';
import { tabParts } from './tabState';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
});

function show(node: preact.ComponentChild): HTMLElement {
  const m = mount(node);
  unmount = m.unmount;
  return m.root;
}

const card = (root: HTMLElement, id: number): HTMLElement => root.querySelector<HTMLElement>(`[data-session-card="${id}"]`)!;

describe("the rail's session cards", () => {
  it('the whole card opens its session: one native button over it (Enter and Space press it), named Open …', () => {
    const w: World = world({ Alpha: [1, 2] });
    const root = show(<Rail store={w.store} actions={w.actions} />);
    const open = card(root, 2).querySelector<HTMLButtonElement>('.card-open')!;
    expect(open.tagName).toBe('BUTTON');
    expect(open.type).toBe('button');
    expect(open.getAttribute('aria-label')).toBe('Open S02 · Claude');
    // It holds the whole card's content: the avatar, the name and the state line.
    expect(open.querySelector('.ava')).not.toBeNull();
    expect(open.querySelector('.title')!.textContent).toBe('S02 · Claude');
    expect(open.querySelector('.row2')!.textContent).toContain('Idle');
    open.click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    // No generic Open button any more: the card's only other control is ⋯.
    expect([...card(root, 2).querySelectorAll('button')].map((b) => b.getAttribute('aria-label'))).toEqual(['Open S02 · Claude', 'S02 · Claude: session actions']);
  });

  it('⋯ is reached by keyboard: a button in the tab order right after the card, and it opens the actions', () => {
    const w = world({ Alpha: [1, 2] });
    const root = show(<Rail store={w.store} actions={w.actions} />);
    const focusable = [...root.querySelectorAll<HTMLElement>('button')].filter((b) => b.tabIndex >= 0);
    const open = card(root, 1).querySelector('.card-open')!;
    const more = card(root, 1).querySelector<HTMLButtonElement>('.more')!;
    expect(focusable.indexOf(more)).toBe(focusable.indexOf(open as HTMLElement) + 1);
    more.focus();
    expect(document.activeElement).toBe(more);
    more.click();
    expect(w.store.overlay.value).toMatchObject({ kind: 'session', session: 1 });
  });

  it("the avatar carries the agent's icon in its terminal's chip colour and the state's glyph; Needs you marks the card", () => {
    const w = world({ Alpha: [1, 2] });
    const root = show(<Rail store={w.store} actions={w.actions} />);
    const ava = card(root, 2).querySelector('.ava')!;
    // The multi-pane layouts: the chip's colour (was the identity colour by session id).
    expect(ava.closest('.term-g')!.classList.contains('c2')).toBe(true);
    expect(ava.querySelector('svg')).not.toBeNull();
    expect(ava.querySelector('.st')!.className).toContain('st-idle');
    w.feed(waiting(2));
    expect(card(root, 2).querySelector('.ava .st')!.className).toContain('st-attention');
    expect(card(root, 2).classList.contains('needs')).toBe(true);
    expect(card(root, 2).querySelector('.row2 .topic')!.textContent).toBe('Fixing the build');
  });

  it('recent activity: each row a time, a glyph, then the words, the state word in a span of its own', () => {
    const w = world({ Alpha: [1, 2] });
    const root = show(<Rail store={w.store} actions={w.actions} />);
    w.feed(waiting(2));
    const li = root.querySelector('.activity li')!;
    expect([...li.children].map((c) => c.tagName.toLowerCase() + (c.classList.length ? `.${[...c.classList].join('.')}` : ''))).toEqual(['time', 'span.st.st-attention', 'span.what']);
    expect(li.querySelector('.what .word')!.textContent).toBe('Needs you');
    expect(li.querySelector('.what .name')!.textContent).toBe('Fixing the build');
  });
});

describe("a tab's agent icon", () => {
  it("Claude Code's spark on a Claude tab, the terminal on a shell's; the state's glyph stays first, the icon beside it", () => {
    const make = (program?: string): HTMLButtonElement => {
      const b = document.createElement('button');
      b.append(Object.assign(document.createElement('span'), { className: 'label', textContent: 'S01' }));
      tabParts(b, program);
      return b;
    };
    const claude = make('claude');
    const shell = make('shell');
    expect(claude.firstElementChild!.className).toContain('st');
    expect(claude.children[1].getAttribute('class')).toContain('tab-ico-claude');
    expect(shell.children[1].getAttribute('class')).toContain('tab-ico-shell');
    expect(claude.children[1].innerHTML).not.toBe(shell.children[1].innerHTML);
    expect(make().children[1].getAttribute('class'), 'unknown: the shell icon').toContain('tab-ico-shell');
  });
});

describe('the status bar: the connection in a word', () => {
  it('connectionWord: Connected, Connecting, Reconnecting, Disconnected, Error; never the version', () => {
    expect(connectionWord('Connected · supervisor 0.0.1')).toEqual({ kind: 'ok', word: 'Connected' });
    expect(connectionWord('Reconnected · supervisor 0.0.1')).toEqual({ kind: 'ok', word: 'Connected' });
    expect(connectionWord('Starting…')).toEqual({ kind: 'busy', word: 'Connecting…' });
    expect(connectionWord('Disconnected from the supervisor; reconnecting… Typing is not sent until it is back.')).toEqual({ kind: 'busy', word: 'Reconnecting…' });
    expect(connectionWord('Could not connect to the supervisor; restart Kaava to retry.')).toEqual({ kind: 'down', word: 'Disconnected' });
    expect(connectionWord('Error: no session 4')).toEqual({ kind: 'down', word: 'Error' });
  });

  it('shows a dot and the word, with the full words on hover', () => {
    const w = world({ Alpha: [1] });
    w.store.connection.value = 'Connected · supervisor 0.0.1';
    const root = show(<ConnectionStatus store={w.store} actions={w.actions} />);
    const el = root.querySelector<HTMLElement>('.conn')!;
    expect(el.textContent).toBe('Connected');
    expect(el.querySelector('.dot')).not.toBeNull();
    expect(el.title).toBe('Connected · supervisor 0.0.1');
    expect(el.classList.contains('conn-ok')).toBe(true);
  });
});

describe('the header in a small window (polish 2: Customize ran under the rail at 640 px)', () => {
  const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'shell.css'), 'utf8').replace(/\/\*[\s\S]*?\*\//g, '');
  /** The body of the `@container (max-width: Npx)` block. */
  const at = (px: number): string => css.match(new RegExp(`@container \\(max-width: ${px}px\\) \\{([^}]*\\})+? \\}`))?.[0] ?? '';

  it('the header is a size container, and its right-hand controls are never squeezed (they give up words instead)', () => {
    expect(css).toMatch(/\.header \{[^}]*container-type: inline-size/);
    expect(css).toMatch(/\.header-right \{[^}]*flex: none/);
  });

  it('narrowing: the session crumb goes at 760, Customize keeps only its icon at 640, the pill its first two counts at 540', () => {
    expect(at(760)).toMatch(/\.crumbs \.path \{ display: none; \}/);
    expect(at(640)).toMatch(/\.header \.customize \{[^}]*width: 36px[^}]*font-size: 0/);
    expect(at(540)).toMatch(/\.pill \.grp:nth-child\(n\+3\) \{ display: none; \}/);
  });

  it('an icon-only Customize keeps its word in the DOM: its accessible name stays "Customize"', () => {
    const w = world({ Alpha: [1] });
    const root = show(<CustomizeButton store={w.store} actions={w.actions} />);
    const b = root.querySelector<HTMLButtonElement>('.customize')!;
    expect(b.textContent).toBe('Customize');
    expect(b.querySelector('svg.i')).not.toBeNull();
  });
});

describe('Customize: an icon per row, and one mark for the chosen rows', () => {
  it('every choice row has an icon; the checked ones, and only they, have the check', () => {
    const w = world({ Alpha: [1] });
    w.store.theme.value = 'light';
    w.store.layout.value = 'focus';
    w.store.ambient.value = false;
    w.store.terminalColors.value = 'dark';
    const root = show(<CustomizeMenu store={w.store} actions={w.actions} anchor={{ top: 0, bottom: 0, left: 0, right: 0 }} onClose={() => {}} />);
    const rows = [...document.querySelectorAll<HTMLElement>('[role="menuitemradio"], [role="menuitemcheckbox"]')];
    void root;
    expect(rows, 'theme 3, ambient, terminal colours 3, layout 2').toHaveLength(9);
    for (const r of rows) expect(r.querySelector('svg.i'), r.textContent ?? '').not.toBeNull();
    const marked = rows.filter((r) => r.querySelector('.mark svg') !== null).map((r) => r.querySelector('.lbl')!.textContent);
    expect(marked).toEqual(['Light', 'Always dark', 'Focus']);
    expect(rows.filter((r) => r.getAttribute('aria-checked') === 'true').map((r) => r.querySelector('.lbl')!.textContent)).toEqual(['Light', 'Always dark', 'Focus']);
  });
});
