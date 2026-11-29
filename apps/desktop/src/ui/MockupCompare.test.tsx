// @vitest-environment jsdom
// The review card's Look row and the compare overlay (docs/plans/2026-11-29-change-requests-and-
// mockups.md, §2.6-§2.8, "Decided 2026-11-29"; tasks CM-B4, CM-B5; CM10), over the contract's
// fixtures: each screen's verdict, notes and the judged scores with the "judged" label and every
// reason; side by side; onion skin; difference only at equal sizes, else said why; an HTML mockup in
// a frame with scripts off and a CSP, its outside files said; no shot said; the fills (a design
// pass, a shot, a capture handed to the lead) only fill the composer; Capture… only this PC's own
// pages, after the in-page OK per origin.
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/cos_change_msgs.json';
import { runsLink } from '../runs';
import type { CosMsg } from '../state/cos';
import type { LookPair } from '../state/cosChangeTypes';
import { cosOf } from '../state/cosView';
import { captures, checkLook, forgetImages, handed, judged } from '../state/mockups';
import { mount } from '../testing/render';
import { world, type World } from '../testing/status-world';
import { FRAME_CSP, framed, Look, MockupCompare, outsideFiles } from './MockupCompare';

let unmounts: (() => void)[] = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  runsLink.send = null;
  forgetImages();
  captures.clear();
  handed.clear();
});

const msg = (name: string) => fixtures.server.find((e) => e.name === name)!.json as unknown as Record<string, unknown>;
const COS = msg('cos_changes') as unknown as CosMsg;
const RAW_GOAL = (COS.cos.goals as Record<string, unknown>[])[0];
const LOOK = checkLook((RAW_GOAL.reviews as { look: unknown }).look)!;
const pair = (screen: string): LookPair => LOOK.find((p) => p.screen === screen)!;
const until = <T,>(get: () => T | null | undefined | false, what: string): Promise<T> =>
  vi.waitFor(() => get() || Promise.reject(new Error(`no ${what} yet`)), { timeout: 5000, interval: 5 }) as Promise<T>;
const button = (root: ParentNode, text: string): HTMLButtonElement | undefined => [...root.querySelectorAll('button')].find((b) => b.textContent === text);
const reply = (m: Record<string, unknown>) => runsLink.mockups!(m);

function setup(): { w: World; send: ReturnType<typeof vi.fn>; compose: ReturnType<typeof vi.fn> } {
  const w = world({ App: [1, 2] });
  const send = vi.fn();
  const compose = vi.fn();
  w.store.cos.connect(send, ['cos']);
  w.store.composer.connect(compose, ['compose']);
  runsLink.send = send;
  unmounts.push(w.store.cos.view(w.key('App'), 'C:\\Work\\App'));
  w.store.cos.take(COS);
  return { w, send, compose };
}
const sent = (send: ReturnType<typeof vi.fn>, type: string) => send.mock.calls.map((c) => c[0] as Record<string, unknown>).filter((m) => m.type === type);

function overlay(s: ReturnType<typeof setup>, p: LookPair, over: Partial<Parameters<typeof MockupCompare>[0]> = {}): HTMLElement {
  const cos = cosOf(s.w.store.cos.byProject.value.get(s.w.key('App')))!;
  const mk = (COS.cos.mockups as Record<string, unknown>[]).find((m) => m.file === p.mockup) as never;
  const shot = (COS.cos.shots as Record<string, unknown>[]).find((m) => m.file === p.shot) as never;
  const onClose = vi.fn();
  const m = mount(<MockupCompare store={s.w.store} cos={cos} folder="docs/cos/settings-page" goal={RAW_GOAL} pair={p} judged={[]} lead={1} onClose={onClose} {...(mk ? { mockup: mk } : {})} {...(shot ? { shot } : {})} {...over} />);
  unmounts.push(m.unmount);
  return m.root.querySelector<HTMLElement>('[role="dialog"]')!;
}

describe('the Look row', () => {
  it('shows each screen, its verdict and notes, and the judged scores with the label and every reason', async () => {
    const s = setup();
    const cos = cosOf(s.w.store.cos.byProject.value.get(s.w.key('App')))!;
    const facts = s.w.store.sessions.value[0];
    const m = mount(<Look store={s.w.store} facts={facts} cos={cos} slug="settings-page" folder="docs/cos/settings-page" />);
    unmounts.push(m.unmount);
    const row = m.root.querySelector<HTMLElement>('[data-look]')!;
    expect(row.querySelector('h5')!.textContent).toBe('Look (from the Spec review)');
    expect(row.querySelector('.rv-line')!.textContent).toBe('3 screens · 1 matches · 1 close · 0 differs · 1 no shot');
    const themes = row.querySelector<HTMLElement>('[data-screen="themes"]')!;
    expect(themes.querySelector('.rv-what')!.textContent).toBe('themes · close · 2 notes: header; swatches');
    expect(row.querySelector('[data-screen="account-narrow"] .rv-what')!.textContent).toBe('account-narrow · no shot · no shot for "account-narrow"');
    // "Look 4.2 · Usability 3.8 · Feasibility 4.5 (judged)", each criterion's reason beside it.
    const j = themes.querySelector<HTMLDetailsElement>('[data-judged]')!;
    expect(j.querySelector('summary')!.textContent).toBe('Look 4.0 · Usability 3.7 · Feasibility 3.8 (judged)');
    const reasons = [...j.querySelectorAll('li')].map((l) => l.textContent);
    expect(reasons).toHaveLength(16);
    expect(reasons).toContain('look · type 3: Segoe UI instead of the mockup\'s serif (Q4).');
    expect(reasons).toContain('usability · states 2: No empty or error state.');
    expect(reasons).toContain('feasibility · states 2: No empty, loading or error state, no narrow width.');
    expect(row.querySelector('[data-screen="settings"] [data-judged]')).toBeNull(); // no criterion: no score made up
    // The thumbnails are read once, when the row shows.
    expect(sent(s.send, 'image_read').map((x) => x.path)).toEqual(['docs/cos/mockups/2026-11-29-themes.png', 'docs/cos/shots/themes.T05.20261129-1402.png', 'docs/cos/mockups/2026-11-28-settings.png', 'docs/cos/shots/settings.na.20261128-1600.png', 'docs/cos/mockups/2026-11-28-account-narrow.html']);
    button(themes, 'Compare')!.click();
    await until(() => m.root.querySelector('[aria-label="Compare themes"]'), 'overlay');
  });

  it('never shows a score without its reasons or its "judged" label', () => {
    const scores = [{ axis: 'look' as const, screen: 's', criteria: [{ name: 'layout', score: 4, reason: 'Same regions.' }, { name: 'type', score: 3 }] }];
    expect(judged('s', scores, [])).toEqual([{ axis: 'look', score: '3.5', criteria: scores[0].criteria }]);
    expect(judged('s', [{ axis: 'look', screen: 's', criteria: [] }], [])).toEqual([]);
  });
});

describe('the compare overlay', () => {
  it('shows side by side; no difference view at unequal sizes, and says why; onion skin once the shot is read', async () => {
    const s = setup();
    const o = overlay(s, pair('themes'));
    expect(o.querySelector('h2')!.textContent).toBe('themes · mockup (2026-11-29) ↔ shot T05');
    expect(button(o, 'Difference')!.disabled).toBe(true);
    reply(msg('image'));
    reply({ ...msg('image'), path: 'docs/cos/shots/themes.T05.20261129-1402.png', w: 1440, h: 900 });
    await until(() => o.querySelectorAll('img').length === 2, 'both images');
    expect(o.querySelector('[data-nodiff]')!.textContent).toBe('the images differ in size (1536×1024, 1440×900): no difference view');
    expect(button(o, 'Difference')!.disabled).toBe(true);
    button(o, 'Onion skin')!.click();
    const stack = await until(() => o.querySelector<HTMLElement>('[data-view="onion"]'), 'onion');
    expect(stack.querySelector('input[type="range"]')).not.toBeNull();
    expect(o.textContent).toContain("The Spec review's notes (2):");
    expect(o.textContent).toContain('medium · header: 24 px gap in the mockup, 12 px built. (T05)');
  });

  it('offers the difference view at equal sizes only', async () => {
    const s = setup();
    const o = overlay(s, pair('themes'), { shot: { file: 'shots/themes.T05.20261129-1402.png', screen: 'themes', w: 1536, h: 1024 } });
    reply(msg('image'));
    reply({ ...msg('image'), path: 'docs/cos/shots/themes.T05.20261129-1402.png' });
    await until(() => !button(o, 'Difference')!.disabled, 'difference enabled');
    button(o, 'Difference')!.click();
    expect(o.querySelector('[data-view="difference"]')).not.toBeNull();
    expect(o.querySelector('[data-nodiff]')).toBeNull();
  });

  it('shows an HTML mockup in a frame with scripts off and nothing loaded, and says how many outside files it lacks', async () => {
    const s = setup();
    const o = overlay(s, pair('account-narrow'));
    reply(msg('image_html'));
    const f = await until(() => o.querySelector('iframe'), 'frame');
    expect(f.getAttribute('sandbox')).toBe('');
    expect(f.getAttribute('srcdoc')!.startsWith(`<meta http-equiv="Content-Security-Policy" content="${FRAME_CSP}">`)).toBe(true);
    expect(FRAME_CSP).toBe("default-src 'none'; img-src data:; style-src 'unsafe-inline'");
    expect(o.querySelector('[data-outside]')!.textContent).toBe('this mockup loads 1 outside file; Kaava shows it without them. Ask for a PNG, or render it in the project.');
    expect(button(o, 'Onion skin')!.disabled).toBe(true);
    expect(outsideFiles('<img src="//cdn.x/a.png"><style>@import "https://f.x/b.css"; a{background:url(https://x/y.png)}</style><a href="#local">')).toBe(3);
    expect(framed('<p>x</p>')).toBe(`<meta http-equiv="Content-Security-Policy" content="${FRAME_CSP}"><p>x</p>`);
    // No shot yet: said, with Ask for a shot (a composer fill).
    expect(o.querySelector('[data-noshot]')!.textContent).toBe('no shot of account-narrow yet');
    button(o, 'Ask for a shot')!.click();
    expect(s.w.store.composer.text.value).toBe("Save a shot of account-narrow into docs/cos/shots/ as account-narrow.<ticket>.<YYYYMMDD-HHMM>.png, with the project's own tools (ask me before installing anything), and tell the Spec reviewer.");
    expect(s.compose).not.toHaveBeenCalled();
  });

  it('Ask for a design pass fills a look-only change request with the notes, and sends nothing', () => {
    const s = setup();
    const o = overlay(s, pair('themes'));
    button(o, 'Ask for a design pass')!.click();
    const t = s.w.store.composer.text.value;
    expect(t.startsWith('Change C3 (design change) to the goal in docs/cos/settings-page, from me: "make themes match mockups/2026-11-29-themes.png; the Spec review\'s notes: header: 24 px gap in the mockup, 12 px built. swatches: Square in the mockup, rounded built.". I think these tickets are touched: T05.')).toBe(true);
    expect(t).toContain('(5) look only: add one ticket of kind design_pass, mockups [themes]');
    expect(s.compose).not.toHaveBeenCalled();
  });

  it("Capture… takes only this PC's own pages, asks in the page per origin, and Hand to the lead fills the composer", async () => {
    const s = setup();
    const o = overlay(s, pair('settings'));
    button(o, 'Capture…')!.click();
    const field = o.querySelector<HTMLInputElement>('[aria-label="Page to capture"]')!;
    const type = (v: string) => ((field.value = v), field.dispatchEvent(new Event('input', { bubbles: true })));
    type('https://example.com/settings');
    await until(() => o.textContent?.includes('Kaava captures only this PC’s own pages'), 'refusal');
    expect(button(o, 'Capture')!.disabled).toBe(true);
    type('http://localhost:5173/settings');
    await until(() => !button(o, 'Capture')!.disabled, 'enabled');
    button(o, 'Capture')!.click();
    const ask = await until(() => o.querySelector<HTMLElement>('[data-origin]'), 'the OK question');
    expect(ask.textContent).toContain('Let Kaava open http://localhost:5173 in a hidden Edge to capture it?');
    expect(sent(s.send, 'capture')).toEqual([]); // nothing before the OK
    button(ask, 'Allow for this project')!.click();
    expect(sent(s.send, 'capture_allow')).toEqual([{ type: 'capture_allow', project: 'C:\\Work\\App', origin: 'http://localhost:5173' }]);
    expect(sent(s.send, 'capture')).toEqual([{ type: 'capture', project: 'C:\\Work\\App', target: { url: 'http://localhost:5173/settings' }, w: 1440, h: 900, screen: 'settings' }]);
    reply(msg('captured'));
    await until(() => sent(s.send, 'image_read').some((m) => m.path === 'capture:cap-20261129-151000'), 'the capture read');
    (await until(() => button(o, 'Hand to the lead'), 'hand')).click();
    expect(sent(s.send, 'capture_hand')).toEqual([{ type: 'capture_hand', id: 'cap-20261129-151000' }]);
    reply({ ...msg('inbox_staged'), name: 'capture.png' });
    await until(() => s.w.store.composer.text.value.startsWith('Here is a capture of http://localhost:5173/settings (screen settings), at C:\\Kaava\\data\\inbox\\p-3f2a\\20261129-140200-a1b2c3d4.png, sha256 a1b2c3d4'), 'the fill');
    expect(s.compose).not.toHaveBeenCalled();
    expect(document.querySelector('dialog[open]')).toBeNull();
  });

  it('a file path is a target; a refused capture is said', async () => {
    const s = setup();
    const o = overlay(s, pair('settings'));
    button(o, 'Capture…')!.click();
    const field = o.querySelector<HTMLInputElement>('[aria-label="Page to capture"]')!;
    field.value = 'C:\\Work\\App\\docs\\cos\\mockups\\2026-11-28-account-narrow.html';
    field.dispatchEvent(new Event('input', { bubbles: true }));
    await until(() => !button(o, 'Capture')!.disabled, 'enabled');
    button(o, 'Capture')!.click();
    expect(sent(s.send, 'capture')[0]).toMatchObject({ target: { file: 'C:\\Work\\App\\docs\\cos\\mockups\\2026-11-28-account-narrow.html' } });
    reply({ ...msg('captured_refused'), refused: 'no_edge' });
    await until(() => o.textContent?.includes('Capture needs Microsoft Edge; save a screenshot into shots/ instead.'), 'refusal');
  });
});
