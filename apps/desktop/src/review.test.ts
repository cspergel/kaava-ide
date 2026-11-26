// The review on the wire and in words (the review cards plan, Task 7): the envelopes the main
// bundle checks (review.ts) against the supervisor's own fixtures, both ways; the review the card's
// chunk checks and turns into its view (state/review.ts), honest only; and the store glue
// (`takeReview`): an unchanged mark keeps its object, `reviewed` collapses the card and acknowledges
// its Done alert, a review for a card that is not open is dropped.
import { describe, expect, it, vi } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/review_msgs.json';
import { parseServerMsg } from './protocol';
import { isReviewed, reviewMsg, takeReview, type ReviewServerMsg } from './review';
import { parseReview, reviewView, shortName, sizeWords, type Review, type ReviewContext } from './state/review';
import { StatusModel } from './state/status';
import { createStore } from './state/store';

const fixture = (name: string): Record<string, unknown> => fixtures.server.find((f) => f.name === name)!.json as Record<string, unknown>;
const reviewOf = (name: string): Review => parseReview(fixture(name).review)!;
const ctx: ReviewContext = { name: 'S02', chipOf: (id) => (id === 3 ? 3 : undefined), clock: (at) => `@${at}` };

describe('the review messages (fixtures/review_msgs.json, the supervisor\'s own)', () => {
  it('builds each client message exactly as the fixture says', () => {
    const built: Record<string, unknown> = { review_approve: reviewMsg.approve(2), watch_reviews: reviewMsg.watch(), review_open: reviewMsg.open(2), review_close: reviewMsg.close(2) };
    for (const f of fixtures.client) expect(built[f.name], f.name).toEqual(f.json);
  });

  it('parses each server message as it came, and its review as the card checks it', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
    expect(parseReview(fixture('review_shared').review)).not.toBeNull();
    expect(parseReview(fixture('review_unknown').review)).not.toBeNull();
  });

  it('refuses envelopes it does not understand, at their boundaries', () => {
    const bad = [
      { type: 'review_mark', session_id: -1 },
      { type: 'review_mark', session_id: 2, reviewed_at: -1 },
      { type: 'review_mark', session_id: 2, unreviewed_since: '1' },
      { type: 'reviewed', session_id: 2 },
      { type: 'reviewed', session_id: 2 ** 32, at: 1 },
      { type: 'review', session_id: 2, review: [] },
      { type: 'review', session_id: 2 },
    ];
    for (const m of bad) expect(parseServerMsg(JSON.stringify(m)), JSON.stringify(m)).toBeNull();
    expect(parseServerMsg(JSON.stringify({ type: 'reviewed', session_id: 2 ** 32 - 1, at: 0 }))).not.toBeNull();
  });

  it('refuses a review with a value it does not know, never half-understood', () => {
    const good = fixture('review_shared').review as Record<string, unknown>;
    const edit = (f: (r: any) => void): unknown => {
      const r = structuredClone(good);
      f(r);
      return r;
    };
    expect(parseReview(edit((r) => (r.state = 'merged')))).toBeNull();
    expect(parseReview(edit((r) => (r.changes.place = 'remote')))).toBeNull();
    expect(parseReview(edit((r) => (r.risks[0].kind = 'vibes')))).toBeNull();
    expect(parseReview(edit((r) => delete r.risks[0].evidence))).toBeNull();
    expect(parseReview(edit((r) => (r.checks[0].state = 'green')))).toBeNull();
    expect(parseReview(edit((r) => (r.changes.edited[0].added = -1)))).toBeNull();
    expect(parseReview(edit((r) => (r.changes.edited[0].added = 2 ** 32)))).toBeNull();
    expect(parseReview(edit((r) => (r.changes.edited[0].added = 2 ** 32 - 1)))).not.toBeNull();
    expect(parseReview(edit((r) => (r.window.base_kind = 'guess')))).toBeNull();
    expect(parseReview(edit((r) => (r.asked.missing = 'lost')))).toBeNull();
  });
});

describe("the card's view of a review (state/review.ts)", () => {
  it('in a shared copy: "Edited by S02" apart from "Also changed in this folder", never claimed (RV3)', () => {
    const v = reviewView(reviewOf('review_shared'), ctx);
    expect(v.changes.place).toBe('in the shared copy');
    expect(v.changes.groups.map((g) => [g.label, g.note, g.rows.map((r) => r.path)])).toEqual([
      ['Edited by S02', undefined, ['src/reader/progress.ts', 'src/reader/index.ts', 'src/reader/sub.ts', 'src/reader/new.ts']],
      ['Also changed in this folder', "not by S02's edit tools", ['package-lock.json', 'docs/a.md', 'img/logo.png', 'src/a.ts → src/b.ts']],
    ]);
    const also = v.changes.groups[1].rows;
    expect(also.every((r) => r.title.endsWith('no edit call of S02 named it'))).toBe(true);
    expect(v.changes.groups[0].rows[2].title).toContain('subagent "Lint the reader"');
    // 8 listed, 2 untracked, 3 more held back: 13; the counts are the listed files' (binary and new have none).
    expect(v.changes.summary).toBe('13 files · +123 −31');
    expect(v.changes.untracked).toEqual({ text: "2 untracked files · 4.3 KB, not named by S02", title: 'notes.txt\ndir/' });
    expect(v.changes.commits).toBe('1 commit since the base');
    expect(v.changes.more).toBe('3 more files not listed');
  });

  it("gives each file its counts and chips: binary, new, line endings only, another session's chip", () => {
    const [edited, also] = reviewView(reviewOf('review_shared'), ctx).changes.groups;
    expect(edited.rows.map((r) => r.counts)).toEqual(['+88 −20', '+4 −1', '+9 −0', '']);
    expect(edited.rows[1].chips).toEqual([expect.objectContaining({ kind: 'also', chips: [3] })]);
    expect(edited.rows[3].chips.map((c) => c.kind)).toEqual(['new']);
    expect(also.rows.map((r) => r.counts)).toEqual(['+19 −7', '+3 −3', '', '+0 −0']);
    expect(also.rows[1].chips.map((c) => c.text)).toEqual(['line endings only']);
    expect(also.rows[2].chips.map((c) => c.text)).toEqual(['binary']);
  });

  it('in its own copy: every change is the agent\'s, labelled with its copy', () => {
    const r = reviewOf('review_shared');
    const own = reviewView({ ...r, changes: { ...r.changes, place: 'own_copy', branch: 'worktree-kaava-s02', also: [] } }, ctx);
    expect(own.changes.place).toBe('in its own copy · worktree-kaava-s02');
    expect(own.changes.groups.map((g) => g.label)).toEqual(['In its own copy']);
    expect(own.changes.untracked?.text).toBe('2 untracked files · 4.3 KB');
  });

  it('says what it does not know: the transcript gone, no base', () => {
    const v = reviewView(reviewOf('review_unknown'), ctx);
    expect(v.asked).toEqual({ missing: 'Not available (transcript removed)' });
    expect(v.changes.summary).toBeNull();
    expect(v.changes.unknown).toMatch(/^Not known: no commit to count from/);
    expect(v.changes.groups).toEqual([]);
    expect(v.window).toBe('Since the conversation began');
    expect(v.base).toBe('No commit to count changes from');
  });

  // H5: no run seen is "No tests seen", never "passed" (V10).
  it('has no checks when none ran, and says "passed" only of a run that passed', () => {
    const r = reviewOf('review_shared');
    const none = reviewView({ ...r, checks: undefined }, ctx);
    expect(none.checks).toBeNull();
    expect(JSON.stringify({ ...none, risksChecked: '' })).not.toMatch(/passed/i);
    const ran = reviewView(r, ctx).checks!;
    expect(ran).toEqual([{ state: 'failed', text: 'vitest: Failed · 875 passed 2 failed of 877', sub: 'pnpm test · @1764166500000', stale: 'stale: 1 edit after the run' }]);
    // The boundary: a run that ended with no result printed is not a pass.
    const finished = reviewView({ ...r, checks: [{ ...r.checks![0], state: 'finished', passed: undefined, failed: undefined, total: undefined, edits_after: 0 }] }, ctx).checks!;
    expect(finished).toEqual([{ state: 'finished', text: 'vitest: Finished, no result seen', sub: 'pnpm test · @1764166500000' }]);
  });

  it('keeps every risk with its evidence and a glyph from the status vocabulary', () => {
    const v = reviewView(reviewOf('review_shared'), ctx);
    expect(v.risks).toEqual([
      { glyph: 'needsYou', text: 'src/reader/index.ts also edited by another session in this folder', evidence: "seen in both sessions' edit calls; Kaava can't tell whether the edits conflict" },
      { glyph: 'idle', text: 'No tests seen after the last edit (1 edit after the run)', evidence: 'edit calls later than the last test run' },
    ]);
  });

  it('names the window: since the last Approve, else the conversation', () => {
    const r = reviewOf('review_shared');
    expect(reviewView(r, ctx).window).toBe('Since your Approve at @1764166200000');
    expect(reviewView({ ...r, window: { ...r.window, base_kind: 'spawn' } }, ctx).window).toBe('Since the conversation began at @1764166200000');
    expect(reviewView(r, ctx).base).toBe('Changes counted from 9e6ccc4, your last Approve');
  });

  it('asks: the first and last prompts and how many more; a single prompt once', () => {
    const r = reviewOf('review_shared');
    expect(reviewView(r, ctx).asked).toEqual({ first: 'Fix the lint errors in src/reader', last: 'and keep behaviour', more: '2 more prompts' });
    expect(reviewView({ ...r, asked: { first: 'one', last: 'one' } }, ctx).asked).toEqual({ first: 'one' });
    expect(reviewView({ ...r, asked: { first: 'a', last: 'b', more: 1 } }, ctx).asked).toEqual({ first: 'a', last: 'b', more: '1 more prompt' });
  });

  it('has no percentage anywhere', () => {
    expect(JSON.stringify(reviewView(reviewOf('review_shared'), ctx))).not.toMatch(/%/);
  });

  it('says sizes in words and names a session short', () => {
    expect([sizeWords(999), sizeWords(1000), sizeWords(4300), sizeWords(1_300_000)]).toEqual(['999 B', '1.0 KB', '4.3 KB', '1.3 MB']);
    expect(shortName('S02 · Claude')).toBe('S02');
  });
});

describe('takeReview: the messages into the store', () => {
  const msg = (m: object): ReviewServerMsg => parseServerMsg(JSON.stringify(m)) as ReviewServerMsg;

  it('keeps an unchanged mark\'s object, and changes only the one that changed', () => {
    const store = createStore();
    const feed = vi.fn();
    takeReview(store, msg({ type: 'review_mark', session_id: 2, reviewed_at: 10 }), feed);
    takeReview(store, msg({ type: 'review_mark', session_id: 3, unreviewed_since: 5 }), feed);
    const before = store.review.marks.value;
    const two = before.get(2);
    takeReview(store, msg({ type: 'review_mark', session_id: 2, reviewed_at: 10 }), feed);
    expect(store.review.marks.value).toBe(before);
    takeReview(store, msg({ type: 'review_mark', session_id: 3, reviewed_at: 6 }), feed);
    expect(store.review.marks.value.get(2)).toBe(two);
    expect(isReviewed(store.review.marks.value.get(3))).toBe(true);
    takeReview(store, msg({ type: 'review_mark', session_id: 3, reviewed_at: 6, unreviewed_since: 7 }), feed);
    expect(isReviewed(store.review.marks.value.get(3))).toBe(false);
    expect(feed).not.toHaveBeenCalled();
  });

  it('keeps a review only for the card open', () => {
    const store = createStore();
    store.review.open.value = 2;
    takeReview(store, msg({ type: 'review', session_id: 3, review: { a: 1 } }), vi.fn());
    expect(store.review.current.value).toBeNull();
    takeReview(store, msg({ type: 'review', session_id: 2, review: { a: 1 } }), vi.fn());
    expect(store.review.current.value).toEqual({ session: 2, review: { a: 1 } });
  });

  it('on `reviewed`: the card collapses, the Approve is done, the mark is reviewed, and the Done alert is seen', () => {
    const store = createStore();
    store.review.open.value = 2;
    store.review.approving.value = 2;
    store.review.current.value = { session: 2, review: {} };
    const feed = vi.fn();
    takeReview(store, msg({ type: 'reviewed', session_id: 2, at: 99 }), feed);
    expect([store.review.open.value, store.review.current.value, store.review.approving.value]).toEqual([null, null, null]);
    expect(store.review.marks.value.get(2)).toEqual({ reviewed_at: 99 });
    expect(feed).toHaveBeenCalledWith({ type: 'reviewed', at: 99, session: 2 });
    // Another card's `reviewed` leaves the open one open.
    store.review.open.value = 3;
    takeReview(store, msg({ type: 'reviewed', session_id: 2, at: 100 }), vi.fn());
    expect(store.review.open.value).toBe(3);
  });
});

describe("the status model's `reviewed` (RV6: Approve acknowledges the Done alert)", () => {
  it("sees its Done alert and toast, as a show would, and no other session's", () => {
    const m = new StatusModel();
    const at = 1000;
    m.apply({ type: 'visited', project: 'P', at });
    m.apply({ type: 'spawned', session: 1, project: 'P', program: 'claude', at });
    m.apply({ type: 'spawned', session: 2, project: 'Q', program: 'claude', at }); // not where you are: its Done is unseen
    m.apply({ type: 'shown', session: 1, at });
    m.apply({ type: 'exited', session: 2, code: 0, at: at + 1 });
    let v = m.publish((k) => k);
    expect(v.queue.finished.map((q) => q.session)).toEqual([2]);
    expect(v.toast?.item.session).toBe(2);
    m.apply({ type: 'reviewed', session: 1, at: at + 2 }); // another session's: nothing of 2's goes
    expect(m.publish((k) => k).queue.finished.map((q) => q.session)).toEqual([2]);
    m.apply({ type: 'reviewed', session: 2, at: at + 3 });
    v = m.publish((k) => k);
    expect(v.queue.finished).toEqual([]);
    expect(v.toast).toBeNull();
    expect(v.sessions.get(2)?.state).toBe('done');
  });
});
