// @vitest-environment jsdom
// Change requests on the Build Map (docs/plans/2026-11-29-change-requests-and-mockups.md, §2.2,
// §2.4; tasks CM-B1 and CM-B3), from a real store with the contract's fixtures (`plan_changes`,
// `cos_changes`, the inbox replies): the change chip; **Change or add…** stages a dropped file (its
// path, Tauri's) and a picked one (its bytes) in Kaava's inbox, names its screen and what it
// replaces, refuses a type the inbox doesn't take, says copied ✓; **Fill the composer** fills the
// change-request prompt for the lead and sends nothing that types (R2, CM1); the look-question card
// (thumbnail, Answer…, Accept the nearest match); the mismatches; the history with the look history
// and the judged scores.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import type { PlanMsg } from '../plan';
import { runsLink } from '../runs';
import type { CosMsg } from '../state/cos';
import { forgetImages, inbox } from '../state/mockups';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { Overlays } from './mount';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  runsLink.send = null;
  forgetImages();
  inbox.clear();
  vi.useRealTimers();
});

const msg = (name: string) => fixtures.server.find((e) => e.name === name)!.json as unknown as Record<string, unknown>;
const PLAN = msg('plan_changes') as unknown as PlanMsg;
const COS = msg('cos_changes') as unknown as CosMsg;
const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
/**
 * Waits for what a lazy chunk draws on its condition, not a clock: until every dynamic import has
 * settled (the Build Map's, then the change sheet's `CosChange`, each loaded on the last one's draw)
 * and the drawing they started has run. Under load a chunk can take longer than any fixed wait
 * (this test's 5 s timed out in full runs); each round here waits for it however long it takes.
 */
async function loaded<T>(get: () => T | null | undefined | false, what: string): Promise<T> {
  for (let round = 0; round < 20; round++) {
    const v = get();
    if (v) return v;
    await vi.dynamicImportSettled();
    await new Promise((r) => setTimeout(r, 0)); // the effects and redraws the loaded chunk set off
  }
  throw new Error(`no ${what}: every lazy chunk loaded, and it still isn't drawn`);
}
const button = (root: ParentNode, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll('button')].find((b) => b.textContent === text);

interface Setup {
  w: World;
  root: HTMLElement;
  send: ReturnType<typeof vi.fn>;
  compose: ReturnType<typeof vi.fn>;
}

async function open(features = ['plan', 'cos', 'compose', 'cos_changes', 'mockups']): Promise<Setup> {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(COS.cos.at as number);
  const w = world({ App: [1, 2] });
  const send = vi.fn();
  const compose = vi.fn();
  w.store.plans.connect(send, features);
  w.store.cos.connect(send, features);
  w.store.composer.connect(compose, features);
  w.store.plans.sync(w.store.projects.value);
  runsLink.send = send;
  const m = mount(<Overlays store={w.store} actions={w.actions} />);
  unmounts.push(m.unmount);
  w.store.plans.take({ ...PLAN, path: 'C:\\Work\\App' });
  w.store.plans.openMap(w.key('App'));
  await loaded(() => m.root.querySelector('[data-graph]'), 'graph');
  w.store.cos.take(COS);
  return { w, root: m.root, send, compose };
}
const sent = (s: Setup, type?: string) => s.send.mock.calls.map((c) => c[0] as Record<string, unknown>).filter((m) => !type || m.type === type);
const reply = (m: Record<string, unknown>) => runsLink.mockups!(m);

describe('the Build Map with change requests', { timeout: 15_000 }, () => {
  it('shows the change chip, and nothing of it without the feature', async () => {
    const s = await open();
    const chip = await loaded(() => s.root.querySelector('[data-change]'), 'chip');
    expect(chip.textContent).toBe('C2 · re-planning');
    expect(button(s.root, 'Change or add…')).toBeDefined();
    unmounts.pop()!();
    const t = await open(['plan', 'cos', 'compose']);
    await loaded(() => t.root.querySelector('[data-leeway]'), 'leeway chip');
    // Every chunk loaded and drawn: without the feature, none of it.
    await vi.dynamicImportSettled();
    expect(t.root.querySelector('[data-change]')).toBeNull();
    expect(button(t.root, 'Change or add…')).toBeUndefined();
  });

  it('stages a dropped and a picked file in the inbox, refuses a PDF, and fills the change-request prompt only', async () => {
    const s = await open();
    (await until(() => button(s.root, 'Change or add…'), 'button')).click();
    const sheet = await until(() => s.root.querySelector<HTMLElement>('[aria-label="Change or add…"]'), 'sheet');
    expect(sheet.querySelector('h2')!.textContent).toBe('Change or add… · settings-page · spec rev 2 · Plan, then go');
    const fill = button(sheet, 'Fill the composer')!;
    expect(fill.disabled).toBe(true); // no text yet
    const { zoneDrop } = await import('./CosChange');
    zoneDrop.current!(['C:\\Work\\Drop\\themes-v2.png', 'C:\\Work\\Drop\\brief.pdf']);
    await until(() => sent(s, 'inbox_stage').length === 1, 'the dropped file staged');
    expect(sent(s, 'inbox_stage')).toEqual([{ type: 'inbox_stage', project: 'C:\\Work\\App', from: { path: 'C:\\Work\\Drop\\themes-v2.png' }, name: 'themes-v2.png' }]);
    await until(() => sheet.textContent?.includes('brief.pdf: only images and HTML'), 'the refusal');
    // A picked file goes as its bytes.
    const input = sheet.querySelector<HTMLInputElement>('input[type="file"]')!;
    const file = new File([new Uint8Array([137, 80, 78, 71])], 'Account Narrow.html', { type: 'text/html' });
    Object.defineProperty(file, 'arrayBuffer', { value: async () => new Uint8Array([137, 80, 78, 71]).buffer }); // WebView2 has it; jsdom not
    Object.defineProperty(input, 'files', { value: [file], configurable: true });
    input.dispatchEvent(new Event('change', { bubbles: true }));
    await until(() => sent(s, 'inbox_stage').length === 2, 'the picked file staged');
    expect(sent(s, 'inbox_stage')[1]).toEqual({ type: 'inbox_stage', project: 'C:\\Work\\App', from: { bytes: 'iVBORw==' }, name: 'Account Narrow.html' });
    const rows = await until(() => (sheet.querySelectorAll('[data-staged]').length === 2 ? [...sheet.querySelectorAll<HTMLElement>('[data-staged]')] : null), 'rows');
    expect(rows[0].textContent).toContain('staging…');
    expect(sheet.querySelector<HTMLInputElement>('[aria-label="Screen of Account Narrow.html"]')!.value).toBe('account-narrow');
    reply({ ...msg('inbox_staged') });
    reply({ ...msg('inbox_staged_html'), name: 'Account Narrow.html' });
    await until(() => rows[0].textContent?.includes('1536×1024 · 1.3 MB'), 'the staged row');
    expect(rows[1].textContent).toContain('HTML · 39 KB');
    // Its screen, and what it replaces: the index's current screens.
    const replaces = sheet.querySelector<HTMLSelectElement>('[aria-label="What themes-v2.png replaces"]')!;
    expect([...replaces.options].map((o) => o.textContent)).toEqual(['a new screen', 'replaces themes', 'replaces settings', 'replaces account-narrow', 'replaces login']);
    replaces.value = 'themes';
    replaces.dispatchEvent(new Event('change', { bubbles: true }));
    const what = sheet.querySelector<HTMLTextAreaElement>('[aria-label="What"]')!;
    what.value = 'themes follow the new mockup; drop the font picker';
    what.dispatchEvent(new Event('input', { bubbles: true }));
    const t06 = [...sheet.querySelectorAll('label')].find((l) => l.textContent?.includes('T06 Theme preview'))!.querySelector('input')!;
    t06.click();
    expect(sheet.textContent).toContain('C3 goes to kaava-lead. Kaava writes nothing; the lead re-plans. At Plan, then go, its plan waits for your Acknowledge only if it cancels a ticket or reopens a merged one.');
    await until(() => !button(sheet, 'Fill the composer')!.disabled, 'Fill enabled');
    button(sheet, 'Fill the composer')!.click();
    const text = s.w.store.composer.text.value;
    expect(text.slice(0, 400)).toBe(('Change C3 (new feature) to the goal in docs/cos/settings-page, from me: "themes follow the new mockup; drop the font picker". I think these tickets are touched: T06. Attachments in C:\\Kaava\\data\\inbox\\p-3f2a\\: 20261129-140200-a1b2c3d4.png (themes-v2, replaces themes, sha256 a1b2c3d4e5f6…); 20261129-140210-0f1e2d3c.html (account-narrow, replaces account-narrow, sha256 0f1e2d3c4b5a…). Look nothing up outside this project, except the attached files.').slice(0, 400));
    expect(text).toContain('"ack": true and wait for "ack C3" or "no C3: …" only if it cancels a ticket or reopens a merged one');
    // R2, CM1: filled, never sent; only the staging went to the supervisor.
    expect(s.compose).not.toHaveBeenCalled();
    expect(sent(s, 'inbox_stage')).toHaveLength(2);
    expect(sent(s).some((m) => /^(input|compose|send_input|send_held)$/.test(String(m.type)))).toBe(false);
  });

  it('says copied ✓ once the lead copied a file, and Remove asks the supervisor to delete the staged copy', async () => {
    const s = await open();
    (await until(() => button(s.root, 'Change or add…'), 'button')).click();
    const sheet = await until(() => s.root.querySelector<HTMLElement>('[aria-label="Change or add…"]'), 'sheet');
    const { zoneDrop } = await import('./CosChange');
    zoneDrop.current!(['C:\\Work\\Drop\\themes-v2.png']);
    await until(() => sent(s, 'inbox_stage').length === 1, 'staged');
    reply(msg('inbox_staged'));
    reply(msg('inbox_state'));
    const row = await until(() => sheet.querySelector<HTMLElement>('[data-staged="ib-20261129-140200-a1b2c3d4"]'), 'row');
    await until(() => row.textContent?.includes('copied ✓ · docs/cos/mockups/2026-11-29-themes.png'), 'copied');
    button(row, 'Remove')!.click();
    expect(sent(s, 'inbox_remove')).toEqual([{ type: 'inbox_remove', id: 'ib-20261129-140200-a1b2c3d4' }]);
  });

  it("shows the look question's card with its mockup, Answer… and Accept the nearest match as composer fills", async () => {
    const s = await open();
    const card = await until(() => s.root.querySelector<HTMLElement>('[data-look="Q4"]'), 'look card');
    expect(card.textContent).toContain("kaava-ui-lead can't match the mockup · Q4 (T05)");
    // The thumbnail is read on the card's show only: one image_read, its reply drawn.
    expect(sent(s, 'image_read')).toEqual([{ type: 'image_read', project: 'C:\\Work\\App', path: 'docs/cos/mockups/2026-11-29-themes.png' }]);
    reply(msg('image'));
    const img = await until(() => card.querySelector('img'), 'thumbnail');
    expect(img.getAttribute('src')!.startsWith('data:image/png;base64,')).toBe(true);
    // Offers' own cards leave it to this one (no "Acknowledge" card for Q4).
    expect([...s.root.querySelectorAll('.cos-card[data-ack]')].filter((c) => c.textContent?.includes('Q4'))).toHaveLength(1);
    button(card, 'Answer…')!.click();
    expect(s.w.store.composer.text.value).toBe('Q4: ');
    s.w.store.plans.openMap(s.w.key('App'));
    await until(() => s.root.querySelector('[data-graph]'), 'graph');
    s.w.store.cos.take(COS);
    button(await until(() => s.root.querySelector<HTMLElement>('[data-look="Q4"]'), 'card again'), 'Accept the nearest match')!.click();
    expect(s.w.store.composer.text.value).toBe('ack Q4');
    expect(s.compose).not.toHaveBeenCalled();
  });

  it('shows the mismatches, never fixed, and the history with each screen\'s look history and judged scores', async () => {
    const s = await open();
    const flags = await until(() => s.root.querySelector<HTMLElement>('[aria-label="Change mismatches"]'), 'mismatches');
    expect([...flags.querySelectorAll('li')].map((l) => l.textContent)).toEqual(['C1 says 2 added; the plan has 1 (T09)', 'mockups/2026-11-27-login.png is in mockups/index.md but not in the folder']);
    // Two files still staged, and C1 applied 59 minutes ago by the event clock (computed now, no timer).
    reply(msg('inbox_state'));
    await until(() => flags.textContent?.includes('2 staged files not copied 10 minutes after the change was applied'), 'not copied');
    button(s.root, 'Changes')!.click();
    const h = await until(() => s.root.querySelector<HTMLElement>('[aria-label="Changes"]'), 'history');
    expect([...h.querySelectorAll<HTMLElement>('[data-change-row]')].map((r) => r.dataset.changeRow)).toEqual(['C2', 'C1']);
    expect(h.querySelector('[data-change-row="C1"]')!.textContent).toContain('C1 · 2026-11-29 · feature · spec rev 1 → 2 · 2 reopened · 1 added · 1 cancelled · 1 re-split · applied');
    expect(h.querySelector('[data-look-history="themes"]')!.textContent).toBe('themes: differs (5) → close (2) · 2 reviews · Look 4.0 (judged)  · Usability 3.7 (judged) ');
    expect(h.querySelector('[data-look-history="settings"]')!.textContent).toBe('settings: matches · 1 review');
    expect(h.textContent).not.toMatch(/%/);
  });
});

describe("the Chief of Staff sheet's Mockups row (§2.1)", { timeout: 15_000 }, () => {
  it('stages a dropped mockup, and the interview prompt carries it with the Mockups rule; nothing typed', async () => {
    const { interviewPrompt } = await import('../state/cosPrompts');
    const w = world({ App: [1, 2] });
    const send = vi.fn();
    const compose = vi.fn();
    w.store.plans.connect(send, ['plan', 'cos', 'mockups']);
    w.store.composer.connect(compose, ['compose']);
    runsLink.send = send;
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount, () => void (runsLink.cos.value = null));
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const s = await until(() => m.root.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]'), 'sheet');
    const row = await until(() => s.querySelector<HTMLElement>('[aria-label="Mockups"]'), 'mockups row');
    const { zoneDrop } = await import('./CosChange');
    zoneDrop.current!(['C:\\Work\\Drop\\Settings.png']);
    await until(() => send.mock.calls.some((c) => c[0].type === 'inbox_stage'), 'staged');
    expect(send.mock.calls.map((c) => c[0]).find((x) => x.type === 'inbox_stage')).toEqual({ type: 'inbox_stage', project: 'C:\\Work\\App', from: { path: 'C:\\Work\\Drop\\Settings.png' }, name: 'Settings.png' });
    reply({ ...msg('inbox_staged'), name: 'Settings.png' });
    await until(() => row.textContent?.includes('1536×1024'), 'the staged row');
    const goal = s.querySelector<HTMLInputElement>('input[aria-label="Goal"]')!;
    goal.value = 'add a settings page';
    goal.dispatchEvent(new Event('input', { bubbles: true }));
    button(s, 'Fill the composer')!.click();
    const att = [{ path: 'C:\\Kaava\\data\\inbox\\p-3f2a\\20261129-140200-a1b2c3d4.png', screen: 'settings', sha256: 'a1b2c3d4e5f60718293a4b5c6d7e8f90a1b2c3d4e5f60718293a4b5c6d7e8f90' }];
    expect(w.store.composer.text.value).toBe(interviewPrompt('add a settings page', [], 'docs/cos', att));
    expect(w.store.composer.text.value).toContain('Mockups. The mockups are the source of truth for the look');
    expect(compose).not.toHaveBeenCalled();
  });

  it('shows no Mockups row without the feature', async () => {
    const w = world({ App: [1] });
    w.store.plans.connect(vi.fn(), ['plan', 'cos']);
    const m = mount(<Overlays store={w.store} actions={w.actions} />);
    unmounts.push(m.unmount, () => void (runsLink.cos.value = null));
    runsLink.cos.value = { project: w.key('App'), folder: 'C:\\Work\\App' };
    const s = await until(() => m.root.querySelector<HTMLElement>('section[aria-label^="Chief of Staff"]'), 'sheet');
    await new Promise((r) => setTimeout(r, 20));
    expect(s.querySelector('[aria-label="Mockups"]')).toBeNull();
  });
});
