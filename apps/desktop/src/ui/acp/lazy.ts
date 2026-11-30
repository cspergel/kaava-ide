// ACP tabs' handles in the main bundle (docs/plans/2026-11-29-acp-adapter.md, Task X6): the
// feature's name, the link main.ts fills, and the parts of the `AcpUi` chunk. Nothing else of ACP
// is in the main bundle. The chunk loads when the supervisor first tells of an ACP session (a live
// one, or one ended and kept), or when the user opens New ACP session…; a Claude-only user's app
// never loads it (AA1). The chunk imports neither the signals nor protocol.ts: it is handed this
// link, and bumps `tick` at each change so its parts draw again.
import { h, type JSX } from 'preact';
import { signal } from '@preact/signals';

/** In `welcome.features`: the supervisor speaks every `acp_*` message. */
export const FEATURE_ACP = 'acp';

/** An ACP agent's row of `agents` (`kind: "acp"`). */
export interface AcpAgentRow {
  id: string;
  label?: string;
  installed: boolean;
  found?: string;
}

type Chunk = typeof import('./AcpUi');

export const acpLink = {
  /** The supervisor lists FEATURE_ACP (set at each welcome). */
  on: false,
  /** Sends a message to the supervisor (set by main.ts). */
  send: null as ((m: object) => void) | null,
  /** The ACP agents of the last `agents`. */
  agents: signal<readonly AcpAgentRow[]>([]),
  /** The ACP session shown over the terminal, or null (a terminal tab coming on screen clears it). */
  shown: signal<number | null>(null),
  /** Bumped by the chunk at each change. */
  tick: signal(0),
  /** The chunk, once loaded. */
  chunk: signal<Chunk | null>(null),
  /** What came before the chunk did, in order. */
  queue: [] as Array<Record<string, unknown>>,
};
export type AcpLink = typeof acpLink;

export const loadAcp = (): Promise<Chunk> =>
  import('./AcpUi').then((c) => {
    if (!acpLink.chunk.peek()) {
      c.attach(acpLink);
      acpLink.chunk.value = c;
    }
    return c;
  });

/** At each welcome: on with the feature; the chunk told (it watches again from its sequence numbers). */
export function acpWelcome(features: readonly string[]): void {
  acpLink.on = features.includes(FEATURE_ACP);
  acpLink.agents.value = [];
  acpLink.chunk.peek()?.reset(acpLink.on);
  if (acpLink.on) acpLink.send?.({ type: 'acp_sessions' });
}

/** An `acp_*` message main's own parse doesn't know: the chunk's (loaded for it, unless it tells of nothing). */
export function takeAcp(raw: string): boolean {
  let m: Record<string, unknown>;
  try {
    m = JSON.parse(raw) as Record<string, unknown>;
  } catch {
    return false;
  }
  if (typeof m?.type !== 'string' || !m.type.startsWith('acp_')) return false;
  const c = acpLink.chunk.peek();
  if (c) c.take(m);
  else if (!(m.type === 'acp_sessions' && !(m.list as unknown[])?.length && !(m.ended as unknown[])?.length)) {
    acpLink.queue.push(m);
    void loadAcp();
  }
  return true;
}

/** The chunk's part `n`, given `props`: nothing until it is loaded (`load`: asked for then). */
export function AcpPart(props: { n: 'Tabs' | 'View' | 'Rail' | 'Count' | 'Start'; load?: boolean } & Record<string, unknown>): JSX.Element | null {
  const tick = acpLink.tick.value;
  const C = acpLink.chunk.value?.[props.n] as ((p: object) => JSX.Element | null) | undefined;
  if (!C && props.load) void loadAcp();
  return C ? h(C, { ...props, tick }) : null;
}
