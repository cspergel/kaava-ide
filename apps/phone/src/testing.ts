// What the views' tests share: a phone on the in-memory channel, the pretend bridge answering each
// ask at once, a fake page visibility, a memory storage, and the clock in UTC ("14:02").
import { answer } from './devBridge';
import { FakeTransport } from './fake';
import { createPhone, type PageVisibility, type Phone } from './phone';
import type { KeyValue } from './summary';

export const utc = (at: number): string => new Date(at).toISOString().slice(11, 16);
export const T0 = Date.UTC(2026, 10, 27, 14, 0);

export class FakeVisibility implements PageVisibility {
  isHidden = false;
  private fns: Array<() => void> = [];
  hidden(): boolean {
    return this.isHidden;
  }
  onChange(fn: () => void): () => void {
    this.fns.push(fn);
    return () => {
      this.fns = this.fns.filter((f) => f !== fn);
    };
  }
  set(hidden: boolean): void {
    this.isHidden = hidden;
    for (const f of this.fns) f();
  }
}

export class MemoryStorage implements KeyValue {
  map = new Map<string, string>();
  getItem(key: string): string | null {
    return this.map.get(key) ?? null;
  }
  setItem(key: string, value: string): void {
    this.map.set(key, value);
  }
}

/** The pretend bridge answers whatever the phone sent since it last looked, until it sends nothing new. */
export function pump(t: FakeTransport, seen: { n: number }): void {
  while (seen.n < t.sent.length) {
    const from = seen.n;
    seen.n = t.sent.length;
    answer(t, from);
  }
}

export interface Rig {
  phone: Phone;
  t: FakeTransport;
  seen: { n: number };
  vis: FakeVisibility;
  storage: MemoryStorage;
  clock: { now: number };
  pump(): void;
}

export function rig(storage = new MemoryStorage()): Rig {
  const vis = new FakeVisibility();
  const clock = { now: T0 };
  const phone = createPhone({ now: () => clock.now, clock: utc, storage, visibility: vis });
  const t = new FakeTransport();
  const seen = { n: 0 };
  phone.attach(t);
  const r: Rig = { phone, t, seen, vis, storage, clock, pump: () => pump(t, seen) };
  r.pump();
  return r;
}
