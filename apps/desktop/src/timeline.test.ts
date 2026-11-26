// The timeline's messages (FEATURE_TIMELINE) against the supervisor's own fixtures
// (crates/kaava-ipc/fixtures/timeline_msgs.json), both ways, and the strip's model
// (state/timeline.ts): its checks, its order, its cursor, its glyph slots and its one request in
// flight (V7: never one per pixel of a drag).
import { describe, expect, it } from 'vitest';
import fixtures from '../../../crates/kaava-ipc/fixtures/timeline_msgs.json';
import { parseServerMsg } from './protocol';
import { AtQueue, Events, KEPT, fileLine, gitLine, indexAtX, parseAt, parseEvent, slots, stepped, type TEvent } from './state/timeline';
import { timelineMsg } from './timeline';

const server = (name: string): Record<string, unknown> => fixtures.server.find((f) => f.name === name)!.json as Record<string, unknown>;

describe('the timeline messages (fixtures/timeline_msgs.json, the supervisor\'s own)', () => {
  it('builds every client message exactly as the fixture', () => {
    const built: Record<string, unknown> = {
      timeline_open: timelineMsg.open(2),
      timeline_at_both: timelineMsg.at(2, 7, 3),
      timeline_at_frame: timelineMsg.at(2, 1),
      timeline_close: timelineMsg.close(2),
    };
    expect(Object.keys(built).sort()).toEqual(fixtures.client.map((f) => f.name).sort());
    for (const f of fixtures.client) expect(JSON.parse(JSON.stringify(built[f.name])), f.name).toEqual(f.json);
  });

  it('takes every server message, and the chunk understands each whole', () => {
    for (const f of fixtures.server) expect(parseServerMsg(JSON.stringify(f.json)), f.name).toEqual(f.json);
    const events = (server('timeline').events as unknown[]).map(parseEvent);
    expect(events.every((e) => e !== null)).toBe(true);
    expect(events.map((e) => e!.kind)).toEqual(['prompt', 'status', 'frame', 'commit', 'needs_you', 'turn_end', 'exit']);
    const at = parseAt(server('timeline_at'));
    expect(at.frame?.screen.cols).toBe(20);
    expect(at.git?.point.files?.map(fileLine)).toEqual(['src/reader/progress.ts  +88 −20', 'src/a.ts → src/b.ts  +0 −0', 'img/logo.png  binary']);
    expect(gitLine(at.git!.point)).toBe('HEAD a1b2c3d · main · 2 commits since start · 4 files changed');
    expect(gitLine(parseAt(server('timeline_at_counts')).git!.point)).toBe('HEAD 9e6ccc4 · 1 file changed');
    expect(parseAt(server('timeline_at_gone'))).toEqual({ frame: null, git: null });
  });

  it('refuses a bad envelope, skips a kind it does not know, and never half-reads a frame', () => {
    for (const bad of [{ type: 'timeline', events: [] }, { type: 'timeline', session_id: -1, events: [] }, { type: 'timeline', session_id: 2, events: {} }, { type: 'timeline_event', session_id: 2, event: [] }, { type: 'timeline_at', session_id: 2, frame: 'x' }]) {
      expect(parseServerMsg(JSON.stringify(bad)), JSON.stringify(bad)).toBeNull();
    }
    expect(parseEvent({ at: 1, kind: 'tool', ref: 1 }), 'a newer kind').toBeNull();
    expect(parseEvent({ at: -1, kind: 'frame', ref: 1 })).toBeNull();
    expect(parseEvent({ at: 0, kind: 'frame', ref: 0 }), 'the boundary').toEqual({ at: 0, kind: 'frame', ref: 0 });
    const good = server('timeline_at');
    const broken = JSON.parse(JSON.stringify(good));
    broken.frame.screen.lines[0][0][1] = 999; // a run past its row
    expect(parseAt(broken).frame).toBeNull();
    expect(parseAt(broken).git, 'the point stands on its own').not.toBeNull();
    const badKind = JSON.parse(JSON.stringify(good));
    badKind.frame.kind = 'commit'; // a git kind is no frame
    expect(parseAt(badKind).frame).toBeNull();
    const badPoint = JSON.parse(JSON.stringify(good));
    badPoint.git.point.dirty.changed = -1;
    expect(parseAt(badPoint).git).toBeNull();
  });
});

const ev = (at: number, kind: TEvent['kind'], ref: number): TEvent => ({ at, kind, ref });

describe('the strip\'s model', () => {
  it('keeps one event per track and ref, in time order, frames before points at the same time', () => {
    const e = new Events();
    expect(e.add(ev(30, 'turn_end', 2))).toBe(true);
    expect(e.add(ev(10, 'prompt', 1))).toBe(true);
    expect(e.add(ev(30, 'status', 2))).toBe(true);
    expect(e.add(ev(30, 'turn_end', 2)), 'listed and live: one').toBe(false);
    expect(e.add(ev(20, 'status', 1))).toBe(true);
    expect(e.list.map((x) => `${x.kind}${x.ref}`)).toEqual(['prompt1', 'status1', 'turn_end2', 'status2']);
    expect(e.before(3, true)?.ref, 'the frame at or before the cursor').toBe(2);
    expect(e.before(1, true)?.kind).toBe('prompt');
    expect(e.before(0, false), 'no point before the first').toBeUndefined();
    expect(e.before(99, false)?.ref).toBe(2);
  });

  it('steps one event at a time, to the ends, and nowhere past them', () => {
    expect(stepped('ArrowRight', 0, 3)).toBe(1);
    expect(stepped('ArrowRight', 2, 3), 'the last').toBe(2);
    expect(stepped('ArrowLeft', 0, 3), 'the first').toBe(0);
    expect(stepped('ArrowLeft', null, 3), 'from nothing: the newest').toBe(2);
    expect(stepped('Home', 2, 3)).toBe(0);
    expect(stepped('End', 0, 3)).toBe(2);
    expect(stepped('ArrowUp', 1, 3)).toBeNull();
    expect(stepped('End', null, 0), 'an empty strip').toBeNull();
  });

  it('draws at most its slots, each its most telling event, whatever the session\'s length', () => {
    const e = new Events();
    for (let i = 0; i < 600; i++) e.add(ev(i * 1000, 'frame', i + 1));
    e.add(ev(300_500, 'needs_you', 9999));
    const s = slots(e.list, 40);
    expect(s.length).toBe(40);
    expect(s.filter((x) => x.kind === 'needs_you').length, 'a Needs you hidden under working frames').toBe(1);
    expect(s.reduce((n, x) => n + x.n, 0)).toBe(601);
    expect(slots([ev(5, 'turn_end', 1)], 40)).toEqual([{ x: 0, kind: 'turn_end', n: 1 }]);
    expect(slots([], 40)).toEqual([]);
    // The pointer picks the nearest event in time.
    expect(indexAtX(e, 0)).toBe(0);
    expect(e.list[indexAtX(e, 1)].ref).toBe(600);
    expect(e.list[indexAtX(e, 2)].ref, 'past the end: the last').toBe(600);
  });

  it('asks for one place at a time: a drag across the strip is one request, then the latest place', () => {
    const sent: Array<[number | undefined, number | undefined]> = [];
    const q = new AtQueue((f, g) => sent.push([f, g]));
    expect(q.want(1, 1)).toBe(false);
    for (let f = 2; f <= 100; f++) q.want(f, 1);
    expect(sent, 'a request per move while one was in flight').toEqual([[1, 1]]);
    const frame = (ref: number) => ({ ref, at: ref, kind: 'frame' as const, screen: { cols: 1, rows: 1, styles: [], lines: [[]] } });
    q.answered({ frame: frame(1), git: { ref: 1, at: 1, point: {} } });
    expect(sent, 'the latest place, and only what is not kept').toEqual([[1, 1], [100, undefined]]);
    q.answered({ frame: null, git: null });
    expect(q.frames.get(100), 'gone: kept as gone').toBeNull();
    expect(q.want(1, 1), 'kept: nothing asked').toBe(true);
    expect(q.want(100, 1)).toBe(true);
    expect(q.sent).toBe(2);
    // An answer for another ref than asked is not taken as the one asked.
    q.want(5, undefined);
    q.answered({ frame: frame(6), git: null });
    expect(q.frames.get(5)).toBeNull();
    // At most KEPT answers per track.
    for (let f = 200; f < 200 + KEPT + 5; f++) {
      q.want(f, undefined);
      q.answered({ frame: frame(f), git: null });
    }
    expect(q.frames.size).toBe(KEPT);
    expect(q.answered({ frame: null, git: null }), 'an answer with none in flight is dropped').toBeUndefined();
  });
});
