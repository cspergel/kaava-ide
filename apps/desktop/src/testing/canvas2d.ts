// A 2D canvas context for tests (jsdom has none): it draws nothing and logs every call, with the
// state it was made in (fill, font, alpha, compositing, transform), so a test can read what a
// frame drew. `fakeCanvas()` puts it behind HTMLCanvasElement's getContext('2d'), one per canvas;
// `vi.restoreAllMocks()` takes it away.
import { vi } from 'vitest';

export interface Call {
  op: string;
  args: unknown[];
  fill: string;
  font: string;
  alpha: number;
  composite: string;
  /** The x and y scale of the transform at the call. */
  scale: number;
}

interface State {
  fillStyle: string;
  font: string;
  globalAlpha: number;
  globalCompositeOperation: string;
  scale: number;
}

export class FakeContext2D {
  calls: Call[] = [];
  fillStyle = '#000000';
  font = '10px sans-serif';
  globalAlpha = 1;
  globalCompositeOperation = 'source-over';
  private scale = 1;
  private stack: State[] = [];

  constructor(readonly canvas: HTMLCanvasElement) {}

  private log(op: string, args: unknown[]): void {
    this.calls.push({ op, args, fill: this.fillStyle, font: this.font, alpha: this.globalAlpha, composite: this.globalCompositeOperation, scale: this.scale });
  }

  /** The calls since the last `take` (and forgets them). */
  take(): Call[] {
    const out = this.calls;
    this.calls = [];
    return out;
  }

  save(): void {
    this.stack.push({ fillStyle: this.fillStyle, font: this.font, globalAlpha: this.globalAlpha, globalCompositeOperation: this.globalCompositeOperation, scale: this.scale });
    this.log('save', []);
  }
  restore(): void {
    const s = this.stack.pop();
    if (s) {
      ({ fillStyle: this.fillStyle, font: this.font, globalAlpha: this.globalAlpha, globalCompositeOperation: this.globalCompositeOperation, scale: this.scale } = s);
    }
    this.log('restore', []);
  }
  setTransform(a: number, _b: number, _c: number, d: number): void {
    this.scale = a === d ? a : NaN;
    this.log('setTransform', [a, d]);
  }
  /** Monospace: 7 px for "0" at any font; an ascent of 9 and a descent of 3. */
  measureText(text: string): TextMetrics {
    this.log('measureText', [text]);
    return { width: 7 * text.length, fontBoundingBoxAscent: 9, fontBoundingBoxDescent: 3 } as TextMetrics;
  }
  beginPath(): void {
    this.log('beginPath', []);
  }
  rect(...a: number[]): void {
    this.log('rect', a);
  }
  clip(): void {
    this.log('clip', []);
  }
  clearRect(...a: number[]): void {
    this.log('clearRect', a);
  }
  fillRect(...a: number[]): void {
    this.log('fillRect', a);
  }
  fillText(text: string, x: number, y: number): void {
    this.log('fillText', [text, x, y]);
  }
  drawImage(...a: unknown[]): void {
    this.log('drawImage', a);
  }
}

/** Gives every canvas a FakeContext2D (the same one each time); returns the context of a canvas. */
export function fakeCanvas(): (canvas: HTMLCanvasElement) => FakeContext2D {
  const ctxs = new WeakMap<HTMLCanvasElement, FakeContext2D>();
  const of = (c: HTMLCanvasElement): FakeContext2D => {
    let ctx = ctxs.get(c);
    if (!ctx) ctxs.set(c, (ctx = new FakeContext2D(c)));
    return ctx;
  };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(function (this: HTMLCanvasElement, id: string) {
    return (id === '2d' ? of(this) : null) as never;
  });
  return of;
}

/** Spies on every layout or style read a frame could make (each a forced style and layout in a browser). */
export function layoutReads(): () => number {
  const spies = [
    vi.spyOn(window, 'getComputedStyle'),
    vi.spyOn(Element.prototype, 'getBoundingClientRect'),
    vi.spyOn(Element.prototype, 'getClientRects'),
    ...(['offsetWidth', 'offsetHeight', 'offsetTop', 'offsetLeft'] as const).map((p) => vi.spyOn(HTMLElement.prototype, p, 'get')),
    ...(['clientWidth', 'clientHeight', 'scrollWidth', 'scrollHeight', 'scrollTop'] as const).map((p) => vi.spyOn(Element.prototype, p, 'get')),
  ];
  return () => spies.reduce((n, s) => n + s.mock.calls.length, 0);
}
