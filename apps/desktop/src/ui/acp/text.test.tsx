// @vitest-environment jsdom
// Agent text as text (AA10): the hostile fixture (crates/kaava-ipc/fixtures/acp_msgs.json,
// `acp_events_hostile`) renders inert: no element the agent names, nothing with a source or a
// target to load, every hidden character shown as a mark, a link's target shown and opened only by
// a click on an http(s) one. And no source of the ACP tab sets HTML.
import { readFileSync, readdirSync } from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { describe, expect, it, vi } from 'vitest';
import fixtures from '../../../../../crates/kaava-ipc/fixtures/acp_msgs.json';
import { mount } from '../../testing/render';
import { Markdown, Txt, openable, reveal } from './text';

const hostile = fixtures.server.find((f) => f.name === 'acp_events_hostile')!.json.events as Array<Record<string, any>>;
const message = hostile[0].text as string;
const tool = hostile[1].tool as { title: string; command: string };

/** Elements that load or run something. */
const LIVE = 'script, img, iframe, object, embed, link, style, video, audio, source, a, [src], [href], [srcdoc], [onerror], [onclick]';

describe('agent text', () => {
  it('renders the hostile message as text: no script, image or link element, and the ESC shown', () => {
    const open = vi.fn();
    const { root, unmount } = mount(<Markdown s={message} open={open} />);
    expect(root.querySelectorAll(LIVE)).toHaveLength(0);
    expect(root.textContent).toContain('<script>alert(1)</script>');
    expect(root.textContent).toContain('<img src="http://example.invalid/x.png">');
    expect(root.textContent).toContain('\\u{1b}[31mred');
    expect(root.textContent).not.toContain('\u001b');
    // The javascript: link: its words and its target as text, no button to open it.
    expect(root.textContent).toContain('click (javascript:alert(1))');
    expect(root.querySelectorAll('button')).toHaveLength(0);
    expect(open).not.toHaveBeenCalled();
    unmount();
  });

  it("shows the hostile tool's bidi override and zero-width space as marks", () => {
    const { root, unmount } = mount(
      <>
        <Txt s={tool.title} />|<Txt s={tool.command} />
      </>,
    );
    expect(root.textContent).toBe('Harmless \\u{202e}cod.exe|echo hi\\u{200b} && del /q \\u{202e}*.txt');
    expect(root.querySelectorAll('.acp-hid')).toHaveLength(3);
    expect(reveal(tool.command)).toBe('echo hi\\u{200b} && del /q \\u{202e}*.txt');
    unmount();
  });

  it('marks controls, bidi isolates, the BOM and tag characters, and keeps tabs and newlines', () => {
    expect(reveal('a\u0007b\u2066c\u2069d\ufeffe\u{e0041}f\tg\nh')).toBe('a\\u{7}b\\u{2066}c\\u{2069}d\\u{feff}e\\u{e0041}f\tg\nh');
  });

  it('opens an http(s) link only on a click, and shows its full target', () => {
    const open = vi.fn();
    const { root, unmount } = mount(<Markdown s={'See [the docs](https://example.invalid/a?b=1) and ![x](https://example.invalid/i.png)'} open={open} />);
    expect(root.querySelectorAll(LIVE)).toHaveLength(0);
    const buttons = root.querySelectorAll('button');
    expect([...buttons].map((b) => b.textContent)).toEqual(['(https://example.invalid/a?b=1)', '(https://example.invalid/i.png)']);
    expect(root.textContent).toContain('Image (not loaded): x');
    expect(open).not.toHaveBeenCalled();
    buttons[0].click();
    expect(open).toHaveBeenCalledWith('https://example.invalid/a?b=1');
    unmount();
  });

  it('opens no target with a hidden character, nor one that is not http(s)', () => {
    for (const t of ['javascript:alert(1)', 'file:///C:/x', 'data:text/html,hi', 'https://exa\u202emple.invalid', 'vbscript:x']) expect(openable(t), t).toBeNull();
    expect(openable('http://example.invalid/')).toBe('http://example.invalid/');
  });

  it('draws code, emphasis and lists as text elements only', () => {
    const { root, unmount } = mount(<Markdown s={'# Plan\n- **one** `a<b>`\n- _two_\n\n```\n<b>x</b>\n```'} />);
    expect(root.querySelector('ul')!.children).toHaveLength(2);
    expect(root.querySelector('strong')!.textContent).toBe('one');
    expect(root.querySelector('code')!.textContent).toBe('a<b>');
    expect(root.querySelector('pre')!.textContent).toBe('<b>x</b>');
    expect(root.querySelector('b')).toBeNull();
    unmount();
  });

  it('is never HTML: no source of the ACP tab sets innerHTML or dangerouslySetInnerHTML', () => {
    const dir = path.dirname(fileURLToPath(import.meta.url));
    for (const f of readdirSync(dir).filter((n) => /\.tsx?$/.test(n) && !/\.test\.tsx?$/.test(n))) {
      const code = readFileSync(path.join(dir, f), 'utf8');
      expect(code, f).not.toMatch(/innerHTML|dangerouslySetInnerHTML|insertAdjacentHTML|outerHTML|document\.write/);
    }
  });
});
