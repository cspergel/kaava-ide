// An in-memory channel for tests and the dev page: what the phone sends is kept (parsed), and the
// "bridge" delivers messages by hand. No socket, no timer, no network.
import type { Transport } from './bridge';

export class FakeTransport implements Transport {
  /** Every message the phone sent, parsed. */
  sent: Array<Record<string, unknown>> = [];
  closed = false;
  private message: ((text: string) => void) | null = null;
  private close_: (() => void) | null = null;

  send(text: string): void {
    if (this.closed) throw new Error('sent on a closed channel');
    this.sent.push(JSON.parse(text) as Record<string, unknown>);
  }
  onMessage(fn: (text: string) => void): void {
    this.message = fn;
  }
  onClose(fn: () => void): void {
    this.close_ = fn;
  }
  close(): void {
    this.closed = true;
  }
  /** The bridge sends `m`. */
  deliver(m: object): void {
    if (!this.closed) this.message?.(JSON.stringify(m));
  }
  /** The bridge sends raw text (a malformed message). */
  deliverText(text: string): void {
    if (!this.closed) this.message?.(text);
  }
  /** The channel drops (the PC slept, the network went). */
  drop(): void {
    if (this.closed) return;
    this.closed = true;
    this.close_?.();
  }
  /** The types sent since `from` (`type id` for those with a session). */
  since(from = 0): string[] {
    return this.sent.slice(from).map((m) => (m.session_id === undefined ? String(m.type) : `${m.type} ${m.session_id}`));
  }
}

/** The bridge's greeting, with every watch the views use. */
export const welcomePhone = (features: string[] = ['signals', 'review', 'collisions', 'usage', 'peek'], v = 1): object => ({
  type: 'welcome_phone', v, pc_name: 'Desk', features, transport: 'tailscale', pc: 'awake',
});
