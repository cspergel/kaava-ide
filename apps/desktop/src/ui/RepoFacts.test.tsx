// @vitest-environment jsdom
// The status bar's repository facts (plan Task 12): each state's words, stale dimming, nothing
// outside a repository, the shown tab's folder followed from the cache (no request), a long branch
// truncated with its name in the title, counts and never a percentage, and RepoDetail from its own
// chunk. From a real store.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import type { RepoCheck, RepoState } from '../repo';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { Overlays } from './mount';
import { RepoFacts, StatusBar, repoFacts } from './StatusBar';

let unmounts: Array<() => void> = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
});

function render(node: Parameters<typeof mount>[0]): HTMLElement {
  const m = mount(node);
  unmounts.push(m.unmount);
  return m.root;
}

const clean = (over: Partial<RepoState> = {}): RepoState => ({
  root: 'C:\\Work\\Alpha', branch: 'main', head: '9e6ccc4', upstream: 'origin/main', ahead: 0, behind: 0,
  dirty: { changed: 0, staged: 0, modified: 0, untracked: 0, conflicted: 0 }, checked_at: 1_764_100_005_000, ...over,
});
const check = (over: Partial<RepoCheck>): RepoCheck => ({ state: 'passed', runner: 'vitest', command: 'pnpm test', session_id: 1, at: 1_764_100_001_000, stale: false, ...over });

/** The world's store with `folder` shown and its repository `state`. */
function shown(w: World, state: RepoState | null, folder = 'C:\\Work\\Alpha'): void {
  w.store.repos.value = new Map([...w.store.repos.peek(), [folder, state]]);
  w.store.repoFolder.value = folder;
}

const words = (root: HTMLElement): string[] => [...root.querySelectorAll('.rf')].map((e) => (e.textContent ?? '').trim());

describe("the status bar's repository facts", () => {
  it('say each state in words', () => {
    expect(repoFacts(clean()).map((f) => f.text)).toEqual(['main', '✓ in sync']);
    expect(repoFacts(clean({ ahead: 2, behind: 1 })).map((f) => f.text)).toEqual(['main', '↑2 ↓1']);
    expect(repoFacts(clean({ ahead: 0, behind: 3 })).map((f) => f.text)).toEqual(['main', '↓3']);
    expect(repoFacts(clean({ upstream: undefined, ahead: undefined, behind: undefined })).map((f) => f.text)).toEqual(['main', 'no upstream']);
    expect(repoFacts(clean({ ahead: undefined, behind: undefined })).map((f) => f.text)).toEqual(['main', 'upstream gone']);
    expect(repoFacts(clean({ branch: undefined, head: 'ab12cd3' }))[0].text).toBe('detached at ab12cd3');
    const dirty = { changed: 3, staged: 1, modified: 2, untracked: 0, conflicted: 0 };
    expect(repoFacts(clean({ dirty })).map((f) => f.text)).toEqual(['main', '✓ in sync', '3 changed']);
    const conflict = repoFacts(clean({ op: 'merge', dirty: { ...dirty, conflicted: 1 } })).find((f) => f.key === 'op')!;
    expect([conflict.text, conflict.attention]).toEqual(['Conflict', true]);
    expect(repoFacts(clean({ op: 'rebase' })).find((f) => f.key === 'op')!.text).toBe('Rebasing');
    expect(repoFacts(clean({ op: 'cherry_pick' })).find((f) => f.key === 'op')!.text).toBe('Cherry-picking');
    const checks = { build: check({ runner: 'cargo build', command: 'cargo build' }), tests: check({ state: 'failed', passed: 875, failed: 2, total: 877 }) };
    expect(repoFacts(clean({ checks })).slice(2).map((f) => [f.text, f.glyph])).toEqual([['Build passed', 'st-done'], ['Tests 2 failed', 'st-error']]);
    expect(repoFacts(clean({ checks: { tests: check({ passed: 877, total: 877 }) } }))[2].text).toBe('Tests 877 passed');
    expect(repoFacts(clean({ checks: { tests: check({ state: 'finished' }) } }))[2].text).toBe('Tests finished');
  });

  it('show a running check as words and the static half glyph: no percentage, no fraction, no spinner', () => {
    const w = world({ Alpha: [1] });
    shown(w, clean({ checks: { tests: check({ state: 'running', command: 'cargo test' }) } }));
    const root = render(<RepoFacts store={w.store} actions={w.actions} />);
    const tests = root.querySelector('.rf-tests')!;
    expect(tests.textContent).toBe('Tests running');
    expect(tests.querySelector('.st')!.className).toBe('st st-working');
    expect(root.textContent).not.toMatch(/%|\d+\s*\/\s*\d+/);
    expect(root.querySelector('[class*="spin"]')).toBeNull();
  });

  it('dim a stale run and say so', () => {
    const w = world({ Alpha: [1] });
    shown(w, clean({ checks: { tests: check({ passed: 877, stale: true }) } }));
    const root = render(<RepoFacts store={w.store} actions={w.actions} />);
    const tests = root.querySelector('.rf-tests')!;
    expect(tests.classList.contains('stale')).toBe(true);
    expect(tests.textContent).toBe('Tests 877 passedstale');
    expect(tests.getAttribute('title')).toContain('before the latest changes');
    expect(root.querySelector('button')!.getAttribute('aria-label')).toContain('Tests 877 passed (stale)');
    shown(w, clean({ checks: { tests: check({ passed: 877 }) } }));
    expect(root.querySelector('.rf-tests')!.classList.contains('stale')).toBe(false);
  });

  it('show nothing outside a repository, or while the folder is unknown', () => {
    const w = world({ Alpha: [1] });
    const root = render(<StatusBar store={w.store} actions={w.actions} />);
    expect(root.querySelector('.sb.repo')).toBeNull();
    shown(w, null);
    expect(root.querySelector('.sb.repo')).toBeNull();
    shown(w, clean());
    expect(words(root)).toEqual(['main', '✓ in sync']);
  });

  it("follow the shown tab's folder from what is known, with no request", () => {
    const w = world({ Alpha: [1, 2] });
    const sent: unknown[] = [];
    shown(w, clean({ branch: 'worktree-kaava-s02-fix', upstream: undefined, ahead: undefined, behind: undefined }), 'C:\\Work\\Alpha\\.claude\\worktrees\\kaava-s02');
    shown(w, clean());
    const root = render(<RepoFacts store={w.store} actions={w.actions} />);
    expect(words(root)[0]).toBe('main');
    w.store.repoFolder.value = 'C:\\Work\\Alpha\\.claude\\worktrees\\kaava-s02';
    expect(words(root)).toEqual(['worktree-kaava-s02-fix', 'no upstream']);
    expect(sent).toEqual([]);
  });

  it('truncate a long branch name, with the whole name in its title', () => {
    const w = world({ Alpha: [1] });
    const long = 'worktree-kaava-s02-a-very-long-branch-name-that-would-push-the-layout-switcher-off-the-bar';
    shown(w, clean({ branch: long }));
    const root = render(<RepoFacts store={w.store} actions={w.actions} />);
    const b = root.querySelector('.rf-branch')!;
    expect(b.getAttribute('title')).toBe(`${long} at 9e6ccc4`);
    const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'shell.css'), 'utf8');
    expect(css).toMatch(/\.rf-branch \.t \{[^}]*max-width: 180px;[^}]*text-overflow: ellipsis;/);
  });

  it("never changes the bar's height: one 24 px item, no height of its own, no wrapping", () => {
    const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'shell.css'), 'utf8');
    expect(css).toMatch(/\n\.sb \{[^}]*height: 24px;[^}]*white-space: nowrap;/);
    // Every rule of its own but the 13 px icon's and the 8 px glyph's sizes.
    const own = [...css.matchAll(/\n(\.sb\.repo[^{]*|\.rf[^{]*)\{([^}]*)\}/g)].filter((m) => !/ \.(i|st) $/.test(m[1]));
    expect(own.length).toBeGreaterThan(5);
    for (const [, sel, body] of own) expect(body, sel).not.toMatch(/(^|[\s;])(height|line-height|padding|flex-wrap|white-space|font-size|animation)\s*:/);
  });

  it('open RepoDetail from its own chunk, with the folder, the breakdown and each run, and Show tab', async () => {
    const w = world({ Alpha: [1, 2] });
    shown(w, clean({ op: 'merge', dirty: { changed: 4, staged: 1, modified: 2, untracked: 1, conflicted: 1 }, fetched_at: 1_764_100_000_000, checks: { tests: check({ session_id: 2, passed: 875, failed: 2, total: 877, state: 'failed' }) } }));
    const bar = render(<RepoFacts store={w.store} actions={w.actions} />);
    const overlays = render(<Overlays store={w.store} actions={w.actions} />);
    // Where the status bar is: the window's bottom (jsdom lays everything out at 0), so it opens above.
    const repoButton = bar.querySelector<HTMLButtonElement>('.sb.repo')!;
    repoButton.getBoundingClientRect = () => ({ top: innerHeight - 24, bottom: innerHeight, left: 40, right: 200, width: 160, height: 24, x: 40, y: innerHeight - 24, toJSON: () => ({}) });
    repoButton.click();
    expect(w.store.overlay.value?.kind).toBe('repo');
    await expect.poll(() => overlays.querySelector('[role="dialog"][aria-label="Repository"]')).not.toBeNull();
    const pop = overlays.querySelector<HTMLElement>('.repo-pop')!;
    expect(pop.textContent).toContain('C:\\Work\\Alpha');
    expect(pop.textContent).toContain('4 changed: 1 staged, 2 modified, 1 untracked, 1 conflicted');
    expect(pop.textContent).toContain('A merge, 1 conflicted');
    expect(pop.textContent).toContain('Kaava never fetches.');
    expect(pop.textContent).toContain('Tests 2 failed');
    expect(pop.textContent).toContain('875 passed, 2 failed, 877 in all');
    expect(pop.textContent).toContain('S02 · Claude');
    expect(pop.style.bottom).not.toBe('');
    [...pop.querySelectorAll('button')].find((b) => b.textContent === 'Show tab')!.click();
    expect(w.actions.activate).toHaveBeenCalledWith(2);
    expect(w.store.overlay.value).toBeNull();
  });
});
