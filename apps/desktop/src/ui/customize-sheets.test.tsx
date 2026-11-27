// @vitest-environment jsdom
// Customize's sheets (Usage…, Profiles…, Phone and push…, Phone…) open under the Customize button,
// not under the row clicked. Those rows sit low in the menu, so a sheet opened under its row had
// almost no room left above the window's bottom, and it ran off screen (hands-on, 2026-11-27).
// Each sheet's own CSS also keeps the shared cap on its height (shell.css's `.pop`: the room down
// to 8 px above the window's bottom); a bare `80vh` replaced that cap.
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { afterEach, describe, expect, it } from 'vitest';
import { mount } from '../testing/render';
import { world } from '../testing/status-world';
import { pushLink } from '../push';
import { profilesLink } from '../profiles';
import { phoneStartLink } from '../phoneStart';
import { CustomizeMenu } from './Customize';

afterEach(() => {
  pushLink.on = false;
  profilesLink.on = false;
  phoneStartLink.on = false;
});

describe('Customize sheets', () => {
  it('each opens under the Customize button, whatever row was clicked', () => {
    const w = world({ App: [1] });
    w.store.restoreMode.value = 'tabs';
    w.store.usage.on.value = true;
    pushLink.on = true;
    profilesLink.on = true;
    phoneStartLink.on = true;
    const button = { left: 900, top: 8, right: 1010, bottom: 40 };
    const m = mount(<CustomizeMenu store={w.store} actions={w.actions} anchor={button} onClose={() => {}} />);
    const opened: string[] = [];
    for (const which of ['usage-sheet', 'profiles', 'push', 'phone']) {
      const row = m.root.querySelector<HTMLButtonElement>(`[data-opens="${which}"]`);
      expect(row, which).not.toBeNull();
      w.store.overlay.value = null;
      row!.click();
      const o = w.store.overlay.value as { kind: string; anchor: unknown } | null;
      expect(o, which).not.toBeNull();
      expect(o!.anchor, which).toEqual(button);
      opened.push(o!.kind);
    }
    expect(opened).toEqual(['usageSheet', 'profiles', 'push', 'phone']);
    m.unmount();
  });

  it("no popover's own CSS replaces the shared height cap with a bare viewport height", () => {
    const ui = path.dirname(fileURLToPath(import.meta.url));
    const tsx = ['Push.tsx', 'Profiles.tsx', 'Usage.tsx', 'Phone.tsx', 'Customize.tsx'];
    const classes = new Set<string>();
    for (const f of tsx) {
      let code = '';
      try { code = readFileSync(path.join(ui, f), 'utf8'); } catch { continue; }
      for (const m of code.matchAll(/<Popover[^>]*\bclass="([^"]+)"/g)) for (const c of m[1].split(/\s+/)) if (c && c !== 'menu') classes.add(c);
    }
    expect(classes.has('push')).toBe(true);
    expect(classes.has('profiles')).toBe(true);
    const bad: string[] = [];
    for (const f of ['push.css', 'profiles.css', 'usage.css', 'phone.css', 'shell.css']) {
      let css = '';
      try { css = readFileSync(path.join(ui, f), 'utf8').replace(/\/\*[\s\S]*?\*\//g, ''); } catch { continue; }
      for (const r of css.matchAll(/([^{}]+)\{([^}]*)\}/g)) {
        const sel = r[1].trim();
        if (![...classes].some((c) => new RegExp(`\.${c}(?![\w-])`).test(sel))) continue;
        const mh = /max-height:\s*([^;]+)/.exec(r[2]);
        if (mh && /vh/.test(mh[1]) && !/--pop-y/.test(mh[1])) bad.push(`${f}: ${sel} { max-height: ${mh[1]} }`);
      }
    }
    expect(bad).toEqual([]);
  });
});
