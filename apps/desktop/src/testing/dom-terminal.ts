// A real xterm.js browser Terminal for tests that run in jsdom (`// @vitest-environment jsdom`).
// jsdom lacks matchMedia and canvas contexts; xterm.js only needs them to exist (it falls back to
// its DOM renderer and measures nothing). Everything else (the parser, its query replies, the
// textarea's input / composition handling) is xterm.js's own code.
import { Terminal, type ITerminalInitOnlyOptions, type ITerminalOptions } from '@xterm/xterm';

export function stubBrowser(): void {
  const w = window as unknown as Record<string, unknown>;
  if (typeof w.matchMedia !== 'function') {
    w.matchMedia = () => ({ matches: false, addEventListener() {}, removeEventListener() {}, addListener() {}, removeListener() {} });
  }
  (HTMLCanvasElement.prototype as unknown as { getContext: () => null }).getContext = () => null;
}

export interface DomTerminal {
  term: Terminal;
  /** xterm.js's hidden textarea, where keyboard, IME and `insertText` input arrive. */
  textarea: HTMLTextAreaElement;
  dispose(): void;
}

export function openTerminal(options: ITerminalOptions & ITerminalInitOnlyOptions = {}): DomTerminal {
  stubBrowser();
  const el = document.createElement('div');
  document.body.appendChild(el);
  const term = new Terminal({ allowProposedApi: true, ...options });
  term.open(el);
  const textarea = el.querySelector('textarea');
  if (!textarea) throw new Error('xterm.js did not create its textarea');
  return {
    term,
    textarea,
    dispose() {
      term.dispose();
      el.remove();
    },
  };
}

/** Resolves once xterm.js has parsed everything written so far. */
export const parsed = (term: Terminal): Promise<void> => new Promise((done) => term.write('', done));

/** What the Win+. emoji panel, voice typing and the touch keyboard send: an `insertText` input event. */
export function insertText(textarea: HTMLTextAreaElement, text: string): void {
  textarea.dispatchEvent(new InputEvent('input', { data: text, inputType: 'insertText', composed: true }));
}

/** An IME (or a dead key) composing `text`: compositionstart, then compositionend with the result. */
export function compose(textarea: HTMLTextAreaElement, text: string): void {
  textarea.dispatchEvent(new CompositionEvent('compositionstart'));
  textarea.value = text;
  textarea.dispatchEvent(new CompositionEvent('compositionend', { data: text }));
}
