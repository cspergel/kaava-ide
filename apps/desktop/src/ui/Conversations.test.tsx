// @vitest-environment jsdom
// Kaava's conversation picker (the resume-ux lane): a folder's conversations as the supervisor
// listed them (newest first), each its first prompt, when it was last active, its branch and its
// size; a search box; the arrow keys and Enter, or a click; and nothing resumed but on the pick,
// through `resumeConversation` (the ended tab's own Resume, or a new tab in the folder).
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';
import type { Conversation } from '../protocol';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { ago, Conversations, search, size } from './Conversations';

const NOW = Date.UTC(2026, 10, 27, 12, 0, 0);
const id = (n: number): string => `00000000-0000-4000-8000-${String(n).padStart(12, '0')}`;
const LIST: Conversation[] = [
  { id: id(1), prompt: 'Plan the release notes for the phone companion', last_at: NOW - 5 * 60_000, branch: 'release', bytes: 18_234 },
  { id: id(2), prompt: 'Fix the lint errors', last_at: NOW - 3 * 3_600_000, bytes: 912 },
  { id: id(3), prompt: 'Refactor the tab model', last_at: NOW - 30 * 3_600_000, branch: 'main', bytes: 2_300_000 },
];
const FOLDER = 'C:\\Work\\Shop';

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
});

function open(from?: number) {
  const w = world({ Shop: [2] });
  const closed: string[] = [];
  const m = mount(<Conversations store={w.store} actions={w.actions} anchor={null} folder={FOLDER} from={from} onClose={(r) => closed.push(r)} />);
  cleanup.push(m.unmount);
  const input = (): HTMLInputElement => document.querySelector<HTMLInputElement>('input[type="search"]')!;
  const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('[role="option"]')];
  const key = (k: string): void => void input().dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
  const type = (q: string): void => {
    input().value = q;
    input().dispatchEvent(new Event('input', { bubbles: true }));
  };
  return { w, closed, input, rows, key, type };
}

describe('the picker', () => {
  it('asks for the folder’s conversations as it opens, and says it is reading until they come', () => {
    const { w } = open(4);
    expect(w.actions.listConversations.mock.calls).toEqual([[FOLDER]]);
    expect(document.querySelector('.menu-note')?.textContent).toBe('Reading this folder’s conversations…');
    // Another folder's reply is not this one's.
    w.store.conversations.value = { cwd: 'D:\\Other', list: LIST };
    expect(document.querySelectorAll('[role="option"]').length).toBe(0);
  });

  it('lists them newest first, each its prompt on one line (whole in its title), time, branch and size', () => {
    const { w, rows, input } = open(4);
    w.store.conversations.value = { cwd: FOLDER, list: LIST };
    expect(rows().map((r) => r.querySelector('.cv-prompt')!.textContent)).toEqual(LIST.map((c) => c.prompt));
    expect(rows().map((r) => r.title)).toEqual(LIST.map((c) => c.prompt));
    const meta = rows().map((r) => r.querySelector('.cv-meta')!.textContent!);
    expect(meta[0]).toMatch(/ · release · 18 KB$/);
    expect(meta[1], 'no branch recorded: none said').toMatch(/^[^·]+ · 912 B$/);
    expect(meta[2]).toMatch(/ · main · 2\.3 MB$/);
    expect(document.activeElement, 'the search box has the keyboard').toBe(input());
    expect(rows()[0].getAttribute('aria-selected')).toBe('true');
  });

  it('the arrow keys move through them (wrapping), Enter picks: the ended tab’s Resume, closing the picker', () => {
    const { w, rows, key, closed } = open(4);
    w.store.conversations.value = { cwd: FOLDER, list: LIST };
    key('ArrowDown');
    key('ArrowDown');
    expect(rows().map((r) => r.getAttribute('aria-selected'))).toEqual(['false', 'false', 'true']);
    key('ArrowDown');
    expect(rows()[0].getAttribute('aria-selected'), 'wraps to the first').toBe('true');
    key('ArrowUp');
    expect(rows()[2].getAttribute('aria-selected'), 'and back to the last').toBe('true');
    expect(w.actions.resumeConversation).not.toHaveBeenCalled();
    key('Enter');
    expect(w.actions.resumeConversation.mock.calls).toEqual([[FOLDER, id(3), 4]]);
    expect(closed).toEqual(['done']);
  });

  it('search keeps those with every word (prompt, branch), case aside; a click picks; no tab: a new one in the folder', () => {
    const { w, rows, type, key } = open();
    w.store.conversations.value = { cwd: FOLDER, list: LIST };
    type('LINT  fix');
    expect(rows().map((r) => r.title)).toEqual(['Fix the lint errors']);
    type('main');
    expect(rows().map((r) => r.title), 'by its branch').toEqual(['Refactor the tab model']);
    type('nothing like it');
    expect(rows()).toEqual([]);
    expect(document.querySelector('.menu-note')?.textContent).toBe('No conversation matches.');
    key('Enter');
    expect(w.actions.resumeConversation, 'Enter with nothing shown picks nothing').not.toHaveBeenCalled();
    type('');
    rows()[1].click();
    expect(w.actions.resumeConversation.mock.calls).toEqual([[FOLDER, id(2), undefined]]);
  });

  it('a folder with none says so', () => {
    const { w } = open(4);
    w.store.conversations.value = { cwd: FOLDER, list: [] };
    expect(document.querySelector('.menu-note')?.textContent).toBe('No conversation in this folder yet.');
  });
});

describe('its words', () => {
  it('say when, at each boundary', () => {
    expect(ago(NOW - 59_999, NOW)).toBe('just now');
    expect(ago(NOW - 60_000, NOW)).toBe('1 min ago');
    expect(ago(NOW - 59 * 60_000, NOW)).toBe('59 min ago');
    expect(ago(NOW - 60 * 60_000, NOW)).toBe('1 h ago');
    expect(ago(NOW - 24 * 3_600_000 + 1, NOW)).toBe('23 h ago');
    expect(ago(NOW - 24 * 3_600_000, NOW)).toBe('yesterday');
    expect(ago(NOW - 48 * 3_600_000, NOW)).not.toBe('yesterday');
  });

  it('say how big, at each boundary', () => {
    expect([size(999), size(1000), size(999_499), size(1_000_000), size(2_345_678)]).toEqual(['999 B', '1 KB', '999 KB', '1.0 MB', '2.3 MB']);
  });

  it('search with no words keeps all', () => {
    expect(search(LIST, '   ')).toEqual(LIST);
  });

  it('comes in its own chunk with its own CSS (adopt-css), which keeps each row to one line', () => {
    const src = readFileSync(path.join((import.meta as unknown as { dirname: string }).dirname, 'Conversations.tsx'), 'utf8');
    expect(src).toContain("import css from './conversations.css?inline';");
    const css = readFileSync(path.join((import.meta as unknown as { dirname: string }).dirname, 'conversations.css'), 'utf8');
    const prompt = /\.convs \.cv-prompt \{([^}]*)\}/.exec(css)![1];
    expect(prompt).toContain('white-space: nowrap;');
    expect(prompt).toContain('text-overflow: ellipsis;');
  });
});
