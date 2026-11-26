// @vitest-environment jsdom
// The quota forecaster's UI (its plan's Task 6): the status-bar segment (fixed width, the attention
// colour, its words labelled), opening it asks for the usage as of now, the rail card's line and
// hit line, the popover from its own chunk (sources, the agents by share, suggestions only while a
// warning is up, Interrupt and Hold only with the radar's feature), Customize → Usage (Copy puts
// exactly the entry), the toast once per window, folded like a Done toast, and no timer otherwise.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../crates/kaava-ipc/fixtures/usage_msgs.json';
import type { StatuslineSnippet, UsageState } from '../usage';
import { mount } from '../testing/render';
import { working, world, type World } from '../testing/status-world';
import { take as takeUsage } from '../state/usage';
import { LOWER_EFFORT, suggestLowerEffort } from '../state/usage-signals';
import { Overlays } from './mount';
import { Rail } from './Rail';
import { StatusBar } from './StatusBar';
import { CustomizeMenu } from './Customize';

let unmounts: Array<() => void> = [];
afterEach(() => {
  for (const u of unmounts) u();
  unmounts = [];
  vi.useRealTimers();
});

function render(node: Parameters<typeof mount>[0]): HTMLElement {
  const m = mount(node);
  unmounts.push(m.unmount);
  return m.root;
}

const state = (name: string): UsageState => JSON.parse(JSON.stringify(fixtures.server.find((f) => f.name === name)!.json.usage)) as UsageState;
const snippet = (name: string): StatuslineSnippet => JSON.parse(JSON.stringify(fixtures.server.find((f) => f.name === name)!.json.snippet)) as StatuslineSnippet;

/** A world with tabs 1 to 3, usage on, and `u` taken. */
function usageWorld(u: UsageState | null, interrupt = false): World {
  const w = world({ Alpha: [1, 2, 3] });
  w.store.usage.on.value = true;
  w.store.usage.interrupt.value = interrupt;
  if (u) takeUsage(w.store.usage, u);
  return w;
}

const seg = (root: HTMLElement): HTMLButtonElement | null => root.querySelector<HTMLButtonElement>('button.sb.usage');

describe('the usage segment', () => {
  it('is absent without the feature or a usage, and fixed in width', () => {
    const w = world({ Alpha: [1] });
    takeUsage(w.store.usage, state('usage_exact_soon'));
    expect(seg(render(<StatusBar store={w.store} actions={w.actions} />)), 'no feature').toBeNull();
    const v = usageWorld(null);
    expect(seg(render(<StatusBar store={v.store} actions={v.actions} />)), 'no usage yet').toBeNull();
    const css = readFileSync(path.join(path.dirname(fileURLToPath(import.meta.url)), 'shell.css'), 'utf8');
    const rule = /\.sb\.usage \{([^}]*)\}/.exec(css)?.[1] ?? '';
    expect(rule).toMatch(/\bwidth: \d+px;/);
    expect(rule).toMatch(/flex: none;/);
    expect(rule).toMatch(/overflow: hidden;/);
    expect(css, 'no motion on the segment').not.toMatch(/\.sb\.usage[^{]*\{[^}]*(animation|transition)/);
  });

  it('shows Claude Code’s level in the attention colour at soon, labelled, and estimates with est.', () => {
    const w = usageWorld(state('usage_exact_soon'));
    const root = render(<StatusBar store={w.store} actions={w.actions} />);
    const b = seg(root)!;
    expect(b.textContent).toMatch(/^5h 62% · resets \d\d:\d\d.* · hit ~\d\d:\d\d.* est\.$/);
    expect(b.getAttribute('aria-label')).toContain('from Claude Code');
    expect(b.classList.contains('attention')).toBe(true);
    const e = state('usage_estimate_no_ceiling');
    takeUsage(w.store.usage, e);
    expect(seg(root)!.textContent).toBe('5h ≈ $18.40 est. · 22 k tok/min');
    expect(seg(root)!.classList.contains('attention'), 'warn none: the plain colour').toBe(false);
    expect(seg(root)!.textContent, 'no percentage of an unknown ceiling').not.toMatch(/%/);
  });

  it('asks for the usage as of now each time it opens, and opens the popover from its chunk', async () => {
    const w = usageWorld(state('usage_exact_soon'));
    const bar = render(<StatusBar store={w.store} actions={w.actions} />);
    const overlays = render(<Overlays store={w.store} actions={w.actions} />);
    seg(bar)!.click();
    expect(w.actions.usageSend.mock.calls).toEqual([[{ type: 'watch_usage' }]]);
    expect(w.store.overlay.value?.kind).toBe('usage');
    await expect.poll(() => overlays.querySelector('[role="dialog"][aria-label="Usage · this PC"]')).not.toBeNull();
    seg(bar)!.click(); // closes
    expect(w.store.overlay.value).toBeNull();
    seg(bar)!.click();
    expect(w.actions.usageSend.mock.calls, 'again on the second opening').toEqual([[{ type: 'watch_usage' }], [{ type: 'watch_usage' }]]);
  });
});

describe('the rail card', () => {
  it('gains the usage line and, after a hit, the hit line', () => {
    const w = usageWorld(state('usage_estimate_no_ceiling'));
    const root = render(<Rail store={w.store} actions={w.actions} />);
    const line = (id: number): string | null => root.querySelector(`[data-session-card="${id}"] [data-usage]`)?.textContent ?? null;
    expect(line(1)).toBe('≈ 310 k tok this window · 12 k/min est.');
    expect(line(2), 'no usage: no line').toBeNull();
    const u = state('usage_estimate_no_ceiling');
    u.sessions[0] = { ...u.sessions[0], limit_hit_at: u.at, context_pct: 78 };
    u.five_hour.hit = { at: u.at, window: 'five_hour', resets_at: 1795712040000 };
    takeUsage(w.store.usage, u);
    expect(root.querySelector('[data-session-card="1"] [data-usage-hit]')?.textContent).toMatch(/^Limit reached · resets \d\d:\d\d/);
    expect(line(1)).toBe('≈ 310 k tok this window · 12 k/min est. · context 78% from Claude Code');
  });
});

describe('the usage popover', () => {
  async function open(w: World): Promise<HTMLElement> {
    const overlays = render(<Overlays store={w.store} actions={w.actions} />);
    w.store.overlay.value = { kind: 'usage', anchor: null };
    await expect.poll(() => overlays.querySelector('.usage-pop')).not.toBeNull();
    return overlays.querySelector<HTMLElement>('.usage-pop')!;
  }

  it('labels every number, lists agents by share and the rest of this PC, and the shared-limit footnote', async () => {
    const w = usageWorld(state('usage_estimate_no_ceiling'));
    const pop = await open(w);
    const text = pop.textContent ?? '';
    expect(text).toContain('est.');
    expect(text).toContain("Can't forecast without your limit");
    expect(text).toContain('Other Claude Code activity on this PC');
    expect(text).toContain('claude.ai and other devices share your limit');
    expect(text, 'no percentage of a level without a ceiling').not.toMatch(/\d% used|of your limit/);
    const rows = [...pop.querySelectorAll('[data-usage-agent]')].map((r) => r.getAttribute('data-usage-agent'));
    expect(rows).toEqual(['1', '3']);
    for (const r of pop.querySelectorAll('.u-agent')) expect(r.querySelector('.u-share')!.textContent).toMatch(/^\d+% est\.$/);
    expect(pop.querySelector('[data-usage-act]:not([data-usage-act="sheet"])'), 'no warning: no suggestion').toBeNull();
  });

  it('offers Lower effort… while a warning is up, and Interrupt and Hold only with the radar’s feature', async () => {
    const u = state('usage_exact_soon');
    u.sessions = [{ ...u.sessions[0], session_id: 2 }];
    const w = usageWorld(u);
    w.feed(working(2));
    const pop = await open(w);
    expect(pop.querySelector('[data-usage-act="interrupt"]'), 'no FEATURE_INTERRUPT').toBeNull();
    expect(pop.querySelector('[data-usage-act="hold"]')).toBeNull();
    pop.querySelector<HTMLButtonElement>('[data-usage-act="effort"]')!.click();
    expect(w.actions.lowerEffort).toHaveBeenCalledWith(2);
    w.store.usage.interrupt.value = true;
    pop.querySelector<HTMLButtonElement>('[data-usage-act="interrupt"]')!.click();
    expect(w.actions.usageSend, 'confirmed first').not.toHaveBeenCalled();
    pop.querySelector<HTMLButtonElement>('[data-usage-act="interrupt-yes"]')!.click();
    expect(w.actions.usageSend).toHaveBeenLastCalledWith({ type: 'interrupt', session_id: 2 });
    pop.querySelector<HTMLButtonElement>('[data-usage-act="hold"]')!.click();
    expect(w.actions.usageSend).toHaveBeenLastCalledWith({ type: 'set_hold', session_id: 2, on: true });
  });

  it('opens Customize → Usage from Turn on…, which asks for the snippet', async () => {
    const w = usageWorld(state('usage_estimate_no_ceiling'));
    const pop = await open(w);
    pop.querySelector<HTMLButtonElement>('[data-usage-act="sheet"]')!.click();
    expect(w.store.overlay.value?.kind).toBe('usageSheet');
    expect(w.actions.usageSend.mock.calls).toEqual([[{ type: 'statusline_snippet' }]]);
  });
});

describe('Customize → Usage', () => {
  async function sheet(w: World): Promise<HTMLElement> {
    const overlays = render(<Overlays store={w.store} actions={w.actions} />);
    w.store.overlay.value = { kind: 'usageSheet', anchor: null };
    await expect.poll(() => overlays.querySelector('.usage-sheet')).not.toBeNull();
    return overlays.querySelector<HTMLElement>('.usage-sheet')!;
  }

  it('is a Customize row only with the feature', () => {
    const anchor = { top: 0, bottom: 0, left: 0, right: 0 };
    const w = usageWorld(state('usage_exact_soon'));
    const m = render(<CustomizeMenu store={w.store} actions={w.actions} anchor={anchor} onClose={() => {}} />);
    m.querySelector<HTMLButtonElement>('[data-opens="usage-sheet"]')!.click();
    expect(w.store.overlay.value?.kind).toBe('usageSheet');
    w.store.usage.on.value = false;
    expect(m.querySelector('[data-opens="usage-sheet"]')).toBeNull();
  });

  it('shows the entry with Copy, which copies exactly it, and says Kaava never writes the settings', async () => {
    const w = usageWorld(state('usage_exact_soon'));
    w.store.usage.snippet.value = snippet('statusline_snippet');
    const s = await sheet(w);
    expect(s.querySelector('[data-usage-entry]')!.textContent).toBe(snippet('statusline_snippet').entry);
    s.querySelector<HTMLButtonElement>('[data-usage-copy]')!.click();
    expect(w.actions.copyText).toHaveBeenCalledWith(snippet('statusline_snippet').entry);
    expect(s.textContent).toContain('Kaava never writes Claude’s settings');
    expect(s.textContent).toContain('~/.claude/line.sh');
    expect(s.textContent).toContain('not measured yet');
    const input = s.querySelector<HTMLInputElement>('[data-usage-setting="ceiling_5h_tokens"]')!;
    expect(input.value).toBe('4000000');
    input.value = ' 5000000 ';
    input.dispatchEvent(new Event('change'));
    expect(w.actions.usageSend).toHaveBeenLastCalledWith({ type: 'set_usage_setting', key: 'ceiling_5h_tokens', value: '5000000' });
  });

  it('offers no Copy when the line cannot be chained, and says why', async () => {
    const w = usageWorld(state('usage_exact_soon'));
    w.store.usage.snippet.value = snippet('statusline_snippet_refused');
    const s = await sheet(w);
    expect(s.querySelector('[data-usage-copy]')).toBeNull();
    expect(s.textContent).toContain("can't chain");
  });
});

describe('Lower effort…', () => {
  it('opens the composer to one tab with /effort low in the field, and sends nothing', () => {
    const w = usageWorld(null);
    const sent = vi.fn();
    w.store.composer.connect(sent, ['compose']);
    w.store.composer.text.value = 'something else';
    suggestLowerEffort(w.store.composer, 2);
    expect(w.store.composer.open.value).toBe(true);
    expect(w.store.composer.to.value).toEqual([2]);
    expect(w.store.composer.text.value).toBe(LOWER_EFFORT);
    expect(LOWER_EFFORT).toBe('/effort low');
    expect(sent, 'the user sends it').not.toHaveBeenCalled();
  });
});

describe('the usage toast and the clock', () => {
  it('rises once per window at imminent, folds away like a Done toast, and arms no timer otherwise', async () => {
    // The chunk loaded first, with real timers (an import is not a timer).
    const w0 = usageWorld(state('usage_exact_soon'));
    const o0 = render(<Overlays store={w0.store} actions={w0.actions} />);
    w0.store.overlay.value = { kind: 'usage', anchor: null };
    await expect.poll(() => o0.querySelector('.usage-pop')).not.toBeNull();
    w0.store.overlay.value = null;
    vi.useFakeTimers();
    const u = state('usage_exact_soon');
    const w = usageWorld(null);
    vi.runAllTimers(); // the status model's publish (state/store.ts), not the meter's
    expect(vi.getTimerCount()).toBe(0);
    takeUsage(w.store.usage, u);
    const overlays = render(<Overlays store={w.store} actions={w.actions} />);
    const bar = render(<StatusBar store={w.store} actions={w.actions} />);
    const rail = render(<Rail store={w.store} actions={w.actions} />);
    let shownText = '';
    const popText = (): string => shownText;
    vi.advanceTimersByTime(100);
    expect(overlays.querySelector('[data-usage-toast]'), 'soon: no toast').toBeNull();
    expect(vi.getTimerCount(), 'idle, usage shown: no timer').toBe(0);
    w.store.overlay.value = { kind: 'usage', anchor: null };
    expect(overlays.querySelector('.usage-pop'), 'its chunk loaded above').not.toBeNull();
    shownText = overlays.querySelector('.usage-pop')!.textContent ?? '';
    // Preact runs a render's effects after paint (its own 35 ms timer): flushed, nothing is left.
    vi.advanceTimersByTime(100);
    expect(vi.getTimerCount(), 'the popover open: no timer').toBe(0);
    vi.advanceTimersByTime(60 * 60_000);
    expect(overlays.querySelector('.usage-pop')!.textContent, 'an hour later: the words as they were, nothing ticked').toBe(popText());
    w.store.overlay.value = null;
    const imminent = { ...u, five_hour: { ...u.five_hour, warn: 'imminent' as const } };
    takeUsage(w.store.usage, imminent);
    expect(overlays.querySelector('[data-usage-toast]')!.textContent).toContain("At this pace you'll hit your 5-hour limit");
    expect(vi.getTimerCount(), 'the fold timer, only while it is up').toBe(1);
    vi.advanceTimersByTime(8000);
    expect(overlays.querySelector('[data-usage-toast]')).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
    takeUsage(w.store.usage, { ...imminent, at: imminent.at + 1000 });
    expect(overlays.querySelector('[data-usage-toast]'), 'the same window: once').toBeNull();
    expect(seg(bar)!.textContent, 'no countdown on the bar').not.toMatch(/\bin \d|left|\d+:\d\d:\d\d/);
    expect(rail.textContent).not.toMatch(/\bin \d+ ?min|left/);
  });
});
