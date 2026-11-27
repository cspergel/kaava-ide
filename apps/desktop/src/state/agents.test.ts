// P7 (the adapters plan, Task A5): the desktop's phase rule and the supervisor's read one shared
// fixture per adapter (crates/kaava-supervisor/tests/fixtures/agent-phases/<id>.json; the Rust side
// is tests/agent_phases.rs), so the two can't drift unseen. Its `known_drift` cases are where they
// differ today: each side is held to its own answer there.
import { readFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';
import { describe, expect, it } from 'vitest';
import { AGENTS, CLAUDE, CODEX, capsOf, kindOf, launchers, offered, programLabel, type SessionSignals } from './agents';

interface Case { name?: string; title: string | null; cursor_hidden: boolean | null; phase?: string; ts?: string }
interface Fixture { agent: string; cases: Case[]; known_drift?: Array<{ name: string; cases: Case[] }> }

const dir = fileURLToPath(new URL('../../../../crates/kaava-supervisor/tests/fixtures/agent-phases/', import.meta.url));
const fixture = (id: string): Fixture => JSON.parse(readFileSync(`${dir}${id}.json`, 'utf8'));
const signals = (c: Case): SessionSignals => ({ title: c.title ?? undefined, cursorHidden: c.cursor_hidden ?? undefined });

describe('the shared phase fixture (P7)', () => {
  for (const a of AGENTS) {
    it(`${a.id}: classify gives every case its phase`, () => {
      const f = fixture(a.id);
      expect(f.agent).toBe(a.id);
      expect(f.cases.length).toBeGreaterThanOrEqual(10);
      for (const c of f.cases) expect([c.name, a.classify(signals(c))]).toEqual([c.name, c.phase]);
      for (const d of f.known_drift ?? []) for (const c of d.cases) expect([d.name, a.classify(signals(c))]).toEqual([d.name, c.ts]);
    });
  }
});

describe('caps', () => {
  it('a Claude tab has every cap built for Claude, and a shell none', () => {
    expect(capsOf('claude')).toBe(CLAUDE.caps);
    expect(CLAUDE.caps).toEqual({ link: true, transcript: true, children: true, composer: true, isolate: true });
    expect(capsOf('shell')).toBeUndefined();
  });
});

// Codex CLI (the adapters plan, Task C6): its tab is `shell` on the wire with `agent: "codex"`.
describe('codex', () => {
  it('a Codex tab is known by its agent, never by its program', () => {
    expect(kindOf({ program: 'shell', agent: 'codex' })).toBe('codex');
    expect(kindOf({ program: 'shell' })).toBe('shell');
    expect(kindOf({ program: 'claude' })).toBe('claude');
    expect(capsOf('codex')).toBe(CODEX.caps);
    expect(CODEX.caps).toEqual({ link: true, transcript: false, children: false, composer: false, isolate: false });
    expect(programLabel('codex')).toBe('Codex CLI');
    expect(programLabel('shell')).toBe('Shell');
    // Codex's spinner on a shell tab says nothing: no adapter detects a shell.
    expect(AGENTS.find((a) => a.detect({ program: 'shell', title: '⠋ shop' }))).toBeUndefined();
  });

  it('the new-session menu offers Codex only when the supervisor says it is installed', () => {
    const words = (others: readonly string[]) => launchers(AGENTS, others).map((l) => l.program);
    expect(words([])).toEqual(['claude', 'shell']);
    expect(words(['codex'])).toEqual(['claude', 'codex', 'shell']);
    expect(words(['gemini']), 'an agent with no adapter here').toEqual(['claude', 'shell']);
    offered.value = ['codex'];
    expect(launchers().map((l) => l.label)).toEqual(['New Claude session', 'New Codex session', 'New shell']);
    offered.value = [];
  });
});
