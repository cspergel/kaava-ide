// @vitest-environment jsdom
// Start from phone on the phone (the phone companion plan, "Decided 2026-11-27: start from phone"):
// the PC's messages held to crates/kaava-ipc/fixtures/phone_start_msgs.json, the two acts exactly as
// the fixture writes them (ids and one switch, nothing else), the buttons only while the PC says it
// is on, two taps each (the sheet says exactly what will run), the answer in words, never retried,
// and Open in Claude only for a link of the strict shape.
import { options, render } from 'preact';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import allow from '../../../crates/kaava-ipc/fixtures/bridge_allow.json';
import bridgeMsgs from '../../../crates/kaava-ipc/fixtures/bridge_msgs.json';
import fixtures from '../../../crates/kaava-ipc/fixtures/phone_start_msgs.json';
import { parseInMsg } from './bridge';
import { FakeTransport, welcomePhone } from './fake';
import { createPhone, type Phone } from './phone';
import { command, parseStartMsg, remoteLinkOk, starts } from './starts';
import { utc } from './testing';
import { App } from './ui/App';

options.debounceRendering = (cb) => cb();
const WAIT = { timeout: 5000, interval: 5 };
type Fixture = { name: string; json: Record<string, unknown> };
const fx = (side: 'server' | 'phone' | 'client', name: string): Record<string, unknown> => (fixtures[side] as Fixture[]).find((f) => f.name === name)!.json;

const A = '7c9e6679-7425-40de-944b-e07fc1f90ae7';
const P = '9b2d6c1e-3f4a-4b5c-8d6e-7f8091a2b3c4';
const CONV = '475f712f-ca6b-429a-b5e9-acf779222fa9';
const APP = 'C:\\work\\App';
const claude = (id: number, alive: boolean) => ({ session_id: id, title: `S0${id} · Claude Code`, program: 'claude', alive, exit_code: alive ? null : 0, cwd: APP });
const ON = fx('server', 'start_options_on');
const OFF = fx('server', 'start_options_off');

describe('the messages', () => {
  it("parses the PC's start messages to exactly themselves", () => {
    for (const f of fixtures.server as Fixture[]) expect([f.name, parseInMsg(JSON.stringify(f.json))]).toEqual([f.name, f.json]);
  });

  it('refuses a near miss of each, never half-understood', () => {
    const binders = (ON.binders as Record<string, unknown>[]);
    for (const bad of [
      { ...ON, on: 'yes' },
      { ...ON, binders: [{ ...binders[0], folder: undefined }] },
      { ...ON, binders: [{ ...binders[0], isolate: 'true' }] },
      { ...ON, profiles: [{ id: P }] },
      { ...ON, resumable: [{ session_id: 4, conversation_id: 'not-a-uuid', folder: APP }] },
      { ...ON, resumable: [{ session_id: -1, conversation_id: CONV, folder: APP }] },
      { type: 'start_refused', reason: 'nope' },
      { type: 'start_refused', reason: 'rate_limited', retry_at: -5 },
      { type: 'remote_link', session_id: 2, url: 'https://claude.ai.example.com/code/s' },
    ]) {
      expect(parseStartMsg(bad as Record<string, unknown>), JSON.stringify(bad)).toBeNull();
    }
  });

  it("holds the Remote Control link to the PC's own cases", () => {
    for (const c of (bridgeMsgs as unknown as { remote_link_cases: Array<{ url: string; ok: boolean }> }).remote_link_cases) expect([c.url, remoteLinkOk(c.url)]).toEqual([c.url, c.ok]);
    for (const bad of ['https://claude.ai/code//x', 'javascript:alert(1)//claude.ai/code/s', `https://claude.ai/code/${'a'.repeat(2048)}`, 'https://claude.ai/code/a/..']) expect([bad, remoteLinkOk(bad)]).toEqual([bad, false]);
  });

  it('sends the two acts exactly as the fixture writes them: ids and one switch, nothing else', () => {
    expect(starts.start('s1', 1, A, null, true)).toEqual(fx('phone', 'act_start'));
    expect(starts.resume('s2', 3, 4)).toEqual(fx('phone', 'act_resume'));
    expect(starts.start('s1', 1, A, P, false).msg).toEqual({ type: 'start_session', binder_id: A, profile_id: P });
    // The read is a read, and the starts go only inside an act (bridge_allow.json).
    const rule = new Map((allow.messages as Array<{ rule: string; json: { type: string } }>).map((m) => [m.json.type, m.rule]));
    expect([rule.get(starts.options().type), rule.get(starts.watchLinks().type)]).toEqual(['read', 'read']);
    expect([rule.get('start_session'), rule.get('resume_session')]).toEqual(['act', 'act']);
  });

  it('says exactly what will run', () => {
    expect(command('start', {})).toBe('claude');
    expect(command('start', { isolated: true })).toBe('claude --worktree kaava-s<NN>');
    expect(command('resume', { conversation: CONV })).toBe(`claude --resume ${CONV}`);
  });
});

let root: HTMLElement;
beforeEach(() => {
  root = document.createElement('div');
  document.body.append(root);
});
afterEach(() => {
  render(null, root);
  root.remove();
});
const $ = (sel: string): HTMLElement | null => root.querySelector<HTMLElement>(sel);
const $$ = (sel: string): HTMLElement[] => [...root.querySelectorAll<HTMLElement>(sel)];
const buttons = (text: string): HTMLButtonElement[] => $$('button').filter((b) => b.textContent === text) as HTMLButtonElement[];
const button = (text: string): HTMLButtonElement => {
  const b = buttons(text)[0];
  if (!b) throw new Error(`no button "${text}" in: ${$$('button').map((x) => x.textContent).join(' | ')}`);
  return b;
};
const sheet = (): Promise<HTMLElement> => vi.waitFor(() => $('.sheet') ?? Promise.reject(new Error('no sheet')), WAIT);
const row = (start: string): HTMLButtonElement => {
  const r = $$('button.row').find((b) => b.getAttribute('aria-label')!.startsWith(start));
  if (!r) throw new Error(`no row ${start} in: ${$$('button.row').map((b) => b.getAttribute('aria-label')).join(' | ')}`);
  return r as HTMLButtonElement;
};
const acts = (t: FakeTransport): Array<Record<string, unknown>> => t.sent.filter((m) => m.type === 'act');

/** A live phone on a PC that lists start from phone, with App's S02 running and S04 ended. */
function live(features = ['signals', 'remote_link', 'phone_start']): { phone: Phone; t: FakeTransport } {
  const phone = createPhone({ clock: utc, now: () => Date.UTC(2026, 10, 27, 14, 0) });
  const t = new FakeTransport();
  phone.attach(t);
  t.deliver(welcomePhone(features));
  t.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
  t.deliver({ type: 'sessions', sessions: [claude(2, true), claude(4, false)] });
  t.deliver({ type: 'rev', session_id: 4, rev: 3 });
  render(<App phone={phone} />, root);
  return { phone, t };
}

describe('the phone asks', () => {
  it('for the options and the links only when the PC lists them, after the list', () => {
    const { t } = live();
    expect(t.since(1)).toEqual(['load_state', 'list', 'watch_signals', 'watch_links', 'start_options']);
    const other = live(['signals']).t;
    expect(other.since(1)).toEqual(['load_state', 'list', 'watch_signals']);
  });
});

describe('a new session from the phone', () => {
  it('shows no button until the PC says on, and none once it says off', () => {
    const { t } = live();
    expect(buttons('New session')).toEqual([]);
    t.deliver(OFF);
    expect(buttons('New session')).toEqual([]);
    t.deliver(ON);
    // App's row (its folder is the binder's) and Notes (no tab here).
    expect(buttons('New session').map((b) => b.getAttribute('aria-label'))).toEqual(['New session in App', 'New session in Notes']);
    t.deliver(OFF);
    expect(buttons('New session')).toEqual([]);
  });

  it('takes two taps, says exactly what will run, sends one act of ids alone, and says the answer', async () => {
    const { phone, t } = live();
    t.deliver(ON);
    const before = t.sent.length;
    button('New session').click();
    const s = await sheet();
    expect(t.sent.length, 'the first tap sends nothing').toBe(before);
    expect(s.querySelector('[data-run]')!.textContent).toBe('claude');
    expect(s.textContent).toContain(`in ${APP}`);
    // The choices: isolated (the binder offers it) and a profile from the PC's list.
    const box = s.querySelector<HTMLInputElement>('input[type="checkbox"]')!;
    box.checked = true;
    box.dispatchEvent(new Event('change'));
    expect($('[data-run]')!.textContent).toBe('claude --worktree kaava-s<NN>');
    const select = $('select') as HTMLSelectElement;
    expect([...select.options].map((o) => o.textContent)).toEqual(['The project’s default', 'Your environment', 'DeepSeek']);
    select.value = P;
    select.dispatchEvent(new Event('change'));
    expect($('[data-run]')!.textContent, 'a profile never changes the command').toBe('claude --worktree kaava-s<NN>');
    button('Start on the PC').click();
    expect(acts(t)).toEqual([{ type: 'act', id: 'ps1', based_on: { kind: 'options', rev: 1 }, msg: { type: 'start_session', binder_id: A, profile_id: P, isolated: true } }]);
    expect(Object.keys((acts(t)[0].msg as Record<string, unknown>)).sort()).toEqual(['binder_id', 'isolated', 'profile_id', 'type']);
    expect(buttons('Start on the PC')).toEqual([]);
    phone.confirm(); // a second confirm: nothing
    expect(acts(t)).toHaveLength(1);
    expect($('.sheet-state')!.textContent).toBe('Sent to the PC…');
    // The answer: the tab, in the workspace, with its mark.
    t.deliver(fx('server', 'phone_started'));
    // (App's chips: S02 is S01, the ended S04 is S02, the new one S03.)
    expect($('.sheet-state')!.textContent).toContain('Started on the PC: S03.');
    button('Close').click();
    expect($('.sheet')).toBeNull();
    expect($$('button.row').some((b) => b.getAttribute('aria-label')!.startsWith('App · S03'))).toBe(true);
    expect(phone.view.value.sessions.get(7)?.fromPhone).toBe('Test phone');
  });

  it('Cancel sends nothing; without a live channel, nothing is sent', async () => {
    const { phone, t } = live();
    t.deliver(ON);
    button('New session').click();
    await sheet();
    button('Cancel').click();
    expect(acts(t)).toEqual([]);
    button('New session').click();
    await sheet();
    t.drop();
    expect(button('Start on the PC').disabled).toBe(true);
    phone.confirm();
    expect(acts(t)).toEqual([]);
  });

  it("says each refusal in words: the PC's, and a stale sheet's", async () => {
    const { t } = live();
    t.deliver(ON);
    button('New session').click();
    await sheet();
    button('Start on the PC').click();
    t.deliver(fx('server', 'start_refused_rate_limited'));
    expect($('.sheet-state')!.textContent).toBe(`Three starts in 10 minutes from this phone: the next one at ${utc(1_795_700_600_000)}.`);
    button('Close').click();
    button('New session').click();
    await sheet();
    button('Start on the PC').click();
    t.deliver({ type: 'act_refused', id: 'ps2', reason: 'stale' });
    expect($('.sheet-state')!.textContent).toContain('list changed');
    // Another act's refusal is not this sheet's.
    button('Close').click();
    button('New session').click();
    await sheet();
    button('Start on the PC').click();
    t.deliver({ type: 'act_refused', id: 'ps1', reason: 'not_allowed' });
    expect($('.sheet-state')!.textContent).toBe('Sent to the PC…');
  });

  it('a drop with the act in flight: said, and never sent again', async () => {
    const { phone, t } = live();
    t.deliver(ON);
    button('New session').click();
    await sheet();
    button('Start on the PC').click();
    t.drop();
    expect($('.sheet-state')!.textContent).toBe('No answer from the PC: check its tabs before trying again.');
    const again = new FakeTransport();
    phone.attach(again);
    again.deliver(welcomePhone(['signals', 'phone_start']));
    again.deliver({ type: 'state', restore_mode: 'tabs', retention_days: 7, tabs: [], settings: {} });
    expect(again.sent.filter((m) => m.type === 'act')).toEqual([]);
  });

  it('turned off on the PC while the sheet waits for its second tap: the sheet goes', async () => {
    const { t } = live();
    t.deliver(ON);
    button('New session').click();
    await sheet();
    t.deliver(OFF);
    expect($('.sheet')).toBeNull();
    expect(acts(t)).toEqual([]);
  });
});

describe('a Resume from the phone', () => {
  it('only on an ended session the PC names, two taps, exactly claude --resume <id>, on its state', async () => {
    const { t } = live();
    t.deliver(ON);
    row('App · S01').click(); // session 2, live
    expect(buttons('Resume…'), 'a live session has none').toEqual([]);
    button('‹ Workspace').click();
    row('App · S02').click(); // session 4, ended
    button('Resume…').click();
    const s = await sheet();
    expect(s.querySelector('[data-run]')!.textContent).toBe(`claude --resume ${CONV}`);
    expect(s.textContent).toContain(`in ${APP}`);
    expect(acts(t)).toEqual([]);
    button('Resume on the PC').click();
    expect(acts(t)).toEqual([{ type: 'act', id: 'ps1', based_on: { kind: 'state', rev: 3 }, msg: { type: 'resume_session', session_id: 4 } }]);
    t.deliver(fx('server', 'phone_started_resume'));
    expect($('.sheet-state')!.textContent).toContain('Resumed on the PC');
  });

  it('none while the PC is off', () => {
    const { t } = live();
    t.deliver(OFF);
    row('App · S02').click();
    expect(buttons('Resume…')).toEqual([]);
  });
});

describe('Open in Claude', () => {
  it("is the session's own link, of the strict shape, and nothing else", () => {
    const { t } = live();
    t.deliver({ type: 'remote_link', session_id: 2, url: 'https://claude.ai/code/session_01AbC' });
    t.deliver({ type: 'remote_link', session_id: 4, url: 'https://claude.ai.example.com/code/s' });
    row('App · S01').click();
    const a = root.querySelector<HTMLAnchorElement>('a.open')!;
    expect([a.textContent, a.getAttribute('href'), a.getAttribute('rel')]).toEqual(['Open in Claude', 'https://claude.ai/code/session_01AbC', 'noopener noreferrer']);
    button('‹ Workspace').click();
    row('App · S02').click();
    expect(root.querySelector('a.open')).toBeNull();
  });
});
