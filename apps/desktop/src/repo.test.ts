import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/repo_msgs.json';
import { parseServerMsg } from './protocol';
import { MAX_WATCHED, RepoWatch, repoMsg, type RepoClientMsg, type RepoMsg } from './repo';
import { createStore } from './state/store';

// The fixture is shared with crates/kaava-ipc/tests/repo_contract.rs, which checks that the Rust
// side parses and produces exactly the same JSON.

const built: Record<string, RepoClientMsg> = {
  watch_repo: repoMsg.watch('C:\\work\\App'),
  unwatch_repo: repoMsg.unwatch('C:\\work\\App\\.claude\\worktrees\\kaava-s02'),
  repo_view: repoMsg.view('C:\\work\\App', false),
  repo_view_minimized: repoMsg.view('C:\\work\\App', true),
  repo_view_none: repoMsg.view(null, false),
};

describe('repo messages', () => {
  it('build exactly the client fixture shared with the Rust supervisor', () => {
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('parse every server fixture, as is', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
  });

  it('refuse a state that is not exactly one', () => {
    const good = fixtures.server.find((f) => f.name === 'repo_checks')!.json as unknown as RepoMsg;
    const bad = (edit: (m: any) => void): string => {
      const m = JSON.parse(JSON.stringify(good));
      edit(m);
      return JSON.stringify(m);
    };
    expect(parseServerMsg(JSON.stringify(good))).not.toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo.dirty.changed = -1)))).toBeNull();
    expect(parseServerMsg(bad((m) => delete m.repo.dirty.staged))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo.op = 'bisect')))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo.checks.tests.state = 'green')))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo.checks.tests.passed = 1.5)))).toBeNull();
    expect(parseServerMsg(bad((m) => delete m.repo.checks.build.stale))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo.ahead = '2')))).toBeNull();
    expect(parseServerMsg(bad((m) => delete m.repo.checked_at))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.path = 5)))).toBeNull();
    expect(parseServerMsg(bad((m) => delete m.repo))).toBeNull();
    expect(parseServerMsg(bad((m) => (m.repo = null)))).not.toBeNull();
  });
});

function watch(enabled = true) {
  const store = createStore();
  const sent: RepoClientMsg[] = [];
  const w = new RepoWatch((m) => sent.push(m), store);
  w.reset(enabled);
  return { store, sent, w };
}

const repo = (path: string, changed = 0): RepoMsg => ({
  type: 'repo', path, repo: { root: path, branch: 'main', dirty: { changed, staged: 0, modified: changed, untracked: 0, conflicted: 0 }, checked_at: 1 },
});

describe('the repo watch', () => {
  it("watches each tab's folder once, the shown one first, and says which is shown", () => {
    const { store, sent, w } = watch();
    w.sync([{ id: 1, cwd: 'C:\\A' }, { id: 2, cwd: 'C:\\A' }, { id: 3, cwd: 'C:\\B' }], 3, false);
    expect(sent).toEqual([repoMsg.watch('C:\\B'), repoMsg.watch('C:\\A'), repoMsg.view('C:\\B', false)]);
    expect(store.repoFolder.value).toBe('C:\\B');
    sent.length = 0;
    // Nothing changed: nothing sent.
    w.sync([{ id: 1, cwd: 'C:\\A' }, { id: 2, cwd: 'C:\\A' }, { id: 3, cwd: 'C:\\B' }], 3, false);
    expect(sent).toEqual([]);
    // Another tab shown: only the view.
    w.sync([{ id: 1, cwd: 'C:\\A' }, { id: 2, cwd: 'C:\\A' }, { id: 3, cwd: 'C:\\B' }], 1, false);
    expect(sent).toEqual([repoMsg.view('C:\\A', false)]);
    sent.length = 0;
    // B's last tab closed: unwatched, and its state dropped.
    w.onRepo(repo('C:\\B'));
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(sent).toEqual([repoMsg.unwatch('C:\\B')]);
    expect(store.repos.value.has('C:\\B')).toBe(false);
  });

  it('says when the window is minimized, and nothing else changes', () => {
    const { sent, w } = watch();
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    sent.length = 0;
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, true);
    expect(sent).toEqual([repoMsg.view('C:\\A', true)]);
  });

  it("follows a Claude tab's linked folder (D7), else its start folder", () => {
    const { store, sent, w } = watch();
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(w.noteLink(1, 'C:\\A\\.claude\\worktrees\\kaava-s01')).toBe(true);
    expect(w.noteLink(1, 'C:\\A\\.claude\\worktrees\\kaava-s01')).toBe(false);
    expect(w.noteLink(1, undefined)).toBe(false);
    sent.length = 0;
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(store.repoFolder.value).toBe('C:\\A\\.claude\\worktrees\\kaava-s01');
    expect(sent).toEqual([repoMsg.unwatch('C:\\A'), repoMsg.watch('C:\\A\\.claude\\worktrees\\kaava-s01'), repoMsg.view('C:\\A\\.claude\\worktrees\\kaava-s01', false)]);
  });

  it('watches 64 folders at most, the shown one always among them', () => {
    const { sent, w } = watch();
    const tabs = Array.from({ length: 80 }, (_, i) => ({ id: i + 1, cwd: `C:\\F${i + 1}` }));
    w.sync(tabs, 80, false);
    const watched = sent.filter((m) => m.type === 'watch_repo');
    expect(watched).toHaveLength(MAX_WATCHED);
    expect(watched[0]).toEqual(repoMsg.watch('C:\\F80'));
  });

  it("keeps only watched folders' messages, and a repeat changes nothing", () => {
    const { store, w } = watch();
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    w.onRepo(repo('C:\\Elsewhere'));
    expect(store.repos.value.size).toBe(0);
    w.onRepo(repo('C:\\A', 2));
    const first = store.repos.value;
    expect(store.repoOf('C:\\A')?.dirty.changed).toBe(2);
    w.onRepo(repo('C:\\A', 2));
    expect(store.repos.value).toBe(first);
    w.onRepo({ type: 'repo', path: 'C:\\A', repo: null });
    expect(store.repoOf('C:\\A')).toBeNull();
    expect(store.repoOf('C:\\B')).toBeUndefined();
  });

  it('sends nothing to a supervisor without the feature, and starts over on a new connection', () => {
    const { store, sent, w } = watch(false);
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(sent).toEqual([]);
    expect(store.repoFolder.value).toBe('C:\\A');
    w.reset(true);
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(sent).toEqual([repoMsg.watch('C:\\A'), repoMsg.view('C:\\A', false)]);
    w.onRepo(repo('C:\\A'));
    w.reset(true);
    expect(store.repos.value.size).toBe(0);
    w.sync([{ id: 1, cwd: 'C:\\A' }], 1, false);
    expect(sent.filter((m) => m.type === 'watch_repo')).toHaveLength(2);
  });
});
