// Agent text as text (AX9, gate AA10; ACP's Security page, "Rendering Agent content"). Everything
// an agent writes (messages, titles, commands, paths, diffs, option names, stderr) is untrusted:
// - it becomes text nodes only: never markup, never an element the agent names;
// - nothing it names is fetched: no image, no link followed by itself; a link is shown with its full
//   target, and only an http(s) one opens, on a click;
// - hidden characters (controls, ANSI's ESC, bidi overrides and isolates, zero-width, tags) are
//   shown as visible marks, `\u{202e}`, so a command reads as what it runs.
// The Markdown is Kaava's own and small: paragraphs, headings as bold lines, emphasis, inline and
// fenced code, lists, links. No new package.
import type { ComponentChildren, JSX } from 'preact';

/**
 * The characters shown as marks: C0 and C1 controls (but tab and newline), DEL, the soft hyphen,
 * the Arabic letter mark, Hangul fillers, Mongolian vowel separator, zero-width and bidi marks
 * (U+200B-U+200F), bidi embeddings and overrides (U+202A-U+202E), word joiner and invisible
 * operators (U+2060-U+2064), bidi isolates and deprecated format controls (U+2066-U+206F), the BOM,
 * interlinear annotation controls, and the tag characters (U+E0000-U+E007F).
 */
export const HIDDEN = /[\u0000-\u0008\u000b-\u001f\u007f-\u009f­؜ᅟᅠ឴឵᠎​-‏‪-‮⁠-⁤⁦-⁯ㅤ﻿ﾠ￹-￻]|\udb40[\udc00-\udc7f]/g;

/** A hidden character's mark: `\u{202e}`. */
export const mark = (ch: string): string => `\\u{${ch.codePointAt(0)!.toString(16)}}`;

/** `s` with every hidden character as its mark: for attributes, labels and plain text. */
export const reveal = (s: string): string => s.replace(HIDDEN, mark);

/** `s` as text nodes, each hidden character a marked span (`.acp-hid`). */
export function Txt({ s }: { s: string }): JSX.Element {
  const out: ComponentChildren[] = [];
  let at = 0;
  for (const m of s.matchAll(HIDDEN)) {
    if (m.index! > at) out.push(s.slice(at, m.index));
    out.push(
      <span class="acp-hid" title="A hidden character">
        {mark(m[0])}
      </span>,
    );
    at = m.index! + m[0].length;
  }
  if (at < s.length) out.push(s.slice(at));
  return <>{out}</>;
}

/** A link's target that may open (on a click): http or https, as a URL parses it. */
export function openable(target: string): string | null {
  if (new RegExp(HIDDEN.source).test(target)) return null;
  try {
    const u = new URL(target);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href : null;
  } catch {
    return null;
  }
}

/** A link: its words, then its full target; a button opens an http(s) one on a click, nothing else does. */
function Link({ text, target, open, image }: { text: string; target: string; open?: (url: string) => void; image?: boolean }): JSX.Element {
  const url = openable(target);
  return (
    <span class="acp-link">
      {image ? 'Image (not loaded): ' : ''}
      <Txt s={text} />{' '}
      {url && open ? (
        <button type="button" class="acp-target" title={`Open ${reveal(target)} in the browser`} onClick={() => open(url)}>
          ({reveal(target)})
        </button>
      ) : (
        <span class="acp-target" title={url ? undefined : 'Not a web link: Kaava does not open it'}>
          (<Txt s={target} />)
        </span>
      )}
    </span>
  );
}

/** Inline Markdown: `code`, **strong**, *em* / _em_, [text](target), ![alt](target). */
const INLINE = /`([^`\n]+)`|\*\*([^*\n]+)\*\*|(?<![\w*])\*([^*\n]+)\*(?!\w)|(?<![\w_])_([^_\n]+)_(?!\w)|(!?)\[([^\]\n]*)\]\(([^)\s]*)\)/g;

export function Inline({ s, open }: { s: string; open?: (url: string) => void }): JSX.Element {
  const out: ComponentChildren[] = [];
  let at = 0;
  for (const m of s.matchAll(INLINE)) {
    if (m.index! > at) out.push(<Txt s={s.slice(at, m.index)} />);
    if (m[1] !== undefined)
      out.push(
        <code>
          <Txt s={m[1]} />
        </code>,
      );
    else if (m[2] !== undefined)
      out.push(
        <strong>
          <Txt s={m[2]} />
        </strong>,
      );
    else if (m[3] !== undefined || m[4] !== undefined)
      out.push(
        <em>
          <Txt s={m[3] ?? m[4]} />
        </em>,
      );
    else out.push(<Link text={m[6]} target={m[7]} open={open} image={m[5] === '!'} />);
    at = m.index! + m[0].length;
  }
  if (at < s.length) out.push(<Txt s={s.slice(at)} />);
  return <>{out}</>;
}

type Block = { k: 'p' | 'h' | 'code'; text: string } | { k: 'list'; ordered: boolean; items: string[] };

/** The blocks of a message: fenced code, headings, lists and paragraphs. */
export function blocks(src: string): Block[] {
  const out: Block[] = [];
  const lines = src.replace(/\r\n?/g, '\n').split('\n');
  let para: string[] = [];
  const flush = (): void => {
    if (para.length) out.push({ k: 'p', text: para.join('\n') });
    para = [];
  };
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i];
    if (/^\s*```/.test(line)) {
      flush();
      const code: string[] = [];
      for (i++; i < lines.length && !/^\s*```/.test(lines[i]); i++) code.push(lines[i]);
      out.push({ k: 'code', text: code.join('\n') });
      continue;
    }
    const list = /^\s*(?:([-*+])|(\d+)[.)])\s+(.*)$/.exec(line);
    if (list) {
      flush();
      const ordered = !list[1];
      const last = out[out.length - 1];
      if (last?.k === 'list' && last.ordered === ordered) last.items.push(list[3]);
      else out.push({ k: 'list', ordered, items: [list[3]] });
      continue;
    }
    const head = /^\s*#{1,6}\s+(.*)$/.exec(line);
    if (head) {
      flush();
      out.push({ k: 'h', text: head[1] });
      continue;
    }
    if (!line.trim()) flush();
    else para.push(line);
  }
  flush();
  return out;
}

/** A message's Markdown, as text. */
export function Markdown({ s, open }: { s: string; open?: (url: string) => void }): JSX.Element {
  return (
    <>
      {blocks(s).map((b) => {
        if (b.k === 'code')
          return (
            <pre class="acp-code">
              <code>
                <Txt s={b.text} />
              </code>
            </pre>
          );
        if (b.k === 'list') {
          const items = b.items.map((t) => (
            <li>
              <Inline s={t} open={open} />
            </li>
          ));
          return b.ordered ? <ol>{items}</ol> : <ul>{items}</ul>;
        }
        return (
          <p class={b.k === 'h' ? 'acp-h' : undefined}>
            <Inline s={b.text} open={open} />
          </p>
        );
      })}
    </>
  );
}
