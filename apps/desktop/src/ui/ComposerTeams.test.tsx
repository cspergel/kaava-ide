// @vitest-environment jsdom
// The composer's M3 parts (the controller plan, M3.1 and M3.4), from a real store:
// - **Teammates via the lead (MC6):** with an agent team led by S01 (the shared fixture's), the
//   picker lists each teammate "via S01"; a pick puts S01 alone in To and "Message @name: " before
//   the words, and sends nothing. The teams are watched only while the picker is open, and not at all
//   without the feature.
// - **Relay:** a Mode whose template names a session Kaava didn't start; Send is refused until its
//   name is typed, and with more than one tab; the one tab gets exactly the field.
import { afterEach, describe, expect, it } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/agent_teams_msgs.json';
import { connectTeams, teamsLink } from '../agentTeams';
import type { ComposeClientMsg } from '../compose';
import '../state/agentTeams';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Composer } from './Composer';

let cleanup: Array<() => void> = [];
afterEach(() => {
  for (const c of cleanup) c();
  cleanup = [];
  connectTeams(null, []);
});

const text = (el: Element | null): string => (el?.textContent ?? '').replace(/\s+/g, ' ').trim();
const teamsMsg = JSON.stringify(fixtures.server.find((e) => e.name === 'agent_teams')!.json);

function setup(features: string[] = ['agent_teams']) {
  const w = world({ Alpha: [1, 2, 3] });
  // The fixture's team is led by session 3: make S01 (session 1) its lead here.
  const msg = teamsMsg.replace('"session_id":3', '"session_id":1');
  const sent: ComposeClientMsg[] = [];
  const raw: { type: string }[] = [];
  w.store.composer.connect((m) => sent.push(m), ['compose']);
  connectTeams((m) => {
    raw.push(m);
    if (m.type === 'watch_agent_teams') teamsLink.take!(msg);
  }, features);
  const m = mount(<Composer store={w.store} actions={w.actions} />);
  cleanup.push(m.unmount);
  const field = (): HTMLTextAreaElement => m.root.querySelector('textarea')!;
  const type = (value: string): void => {
    field().value = value;
    field().dispatchEvent(new Event('input', { bubbles: true }));
  };
  const key = (k: string): void => void field().dispatchEvent(new KeyboardEvent('keydown', { key: k, bubbles: true, cancelable: true }));
  const rows = (): string[] => [...document.querySelectorAll('[role="menu"] .menu-row')].map(text);
  const plus = (): void => byRole(m.root, 'button', 'Add a recipient')[0].click();
  const mode = (v: string): void => {
    const s = document.querySelector<HTMLSelectElement>('#cmp-mode')!;
    s.value = v;
    s.dispatchEvent(new Event('change', { bubbles: true }));
  };
  return { w, root: m.root, sent, raw, field, type, key, rows, plus, mode };
}

describe('teammates via the lead (M3.1)', () => {
  it('lists each teammate via its lead, and a pick fills To and the prefix, sending nothing', () => {
    const { w, sent, raw, field, type, rows, plus } = setup();
    w.store.composer.summon([2]);
    type('use the new cache');
    expect(raw, 'nothing watched before the picker opens').toEqual([]);
    plus();
    expect(raw).toEqual([{ type: 'watch_agent_teams' }]);
    expect(rows()).toEqual(['1S01 · ClaudeIdle', '2S02 · ClaudeIdle', '3S03 · ClaudeIdle', '@researchervia S01 · Claude', '@api-workervia S01 · Claude', 'All Claude tabs (3)', 'All idle (3)', 'All working (0)']);
    document.querySelector<HTMLButtonElement>('[data-teammate="api-worker"]')!.click();
    expect(w.store.composer.to.value, 'the lead alone: a teammate is never a recipient').toEqual([1]);
    expect(field().value).toBe('Message @api-worker: use the new cache');
    expect(raw.at(-1), 'the picker closed: no longer watched').toEqual({ type: 'unwatch_agent_teams' });
    // Another teammate replaces the prefix, and keeps the words.
    plus();
    document.querySelector<HTMLButtonElement>('[data-teammate="researcher"]')!.click();
    expect(field().value).toBe('Message @researcher: use the new cache');
    expect(sent, 'nothing typed by a pick').toEqual([]);
  });

  it("lists no teammate of a team led outside the project's tabs, and watches nothing without the feature", () => {
    const off = setup([]);
    off.w.store.composer.summon();
    off.plus();
    expect(off.raw).toEqual([]);
    expect(off.rows().some((r) => r.startsWith('@'))).toBe(false);
  });
});

describe('Relay (M3.4)', () => {
  it("puts the template around the words, refuses Send until the session's name is typed and with two tabs, then sends exactly the field to one", () => {
    const { w, root, sent, field, type, key, mode } = setup([]);
    w.store.composer.summon([1]);
    type('the schema changed');
    mode('relay');
    expect(field().value).toBe('Use cross-session messaging to tell @‹session name›: the schema changed');
    expect(text(root.querySelector('[data-relay]'))).toContain("For a session Kaava didn't start");
    expect(w.store.composer.blocked.value).toBe('Replace ‹session name› with your words first');
    key('Enter');
    expect(sent).toEqual([]);
    type('Use cross-session messaging to tell @api-worker: the schema changed');
    w.store.composer.add(2);
    expect(w.store.composer.blocked.value).toBe('A relay goes through one tab');
    w.store.composer.remove(2);
    key('Enter');
    expect(sent).toEqual([{ type: 'compose', id: w.store.composer.sent.value!.id, to: [1], text: 'Use cross-session messaging to tell @api-worker: the schema changed', hold: true }]);
  });

  it('selects the session name as Relay is picked, and gives the words back on Ask', () => {
    const { w, field, type, mode } = setup([]);
    w.store.composer.summon([1]);
    type('ping');
    mode('relay');
    const at = field().value.indexOf('‹session name›');
    expect([field().selectionStart, field().selectionEnd]).toEqual([at, at + '‹session name›'.length]);
    mode('ask');
    expect(field().value).toBe('ping');
  });
});
