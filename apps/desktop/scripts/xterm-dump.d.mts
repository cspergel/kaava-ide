// Types for xterm-dump.mjs (imported by the fidelity tests under src/).
import type { Terminal } from '@xterm/headless';

/** A terminal as Kaava's: scrollback 10 000, unicode11, no windowsPty / windowsMode / reflowCursorLine. */
export function makeTerminal(cols: number, rows: number): Terminal;
/** Writes `data` and resolves once it is parsed. */
export function write(t: Terminal, data: string | Uint8Array): Promise<void>;
/** Writes a stream in 4 KiB chunks. */
export function feed(t: Terminal, bytes: Uint8Array): Promise<void>;
/** The canonical text of the terminal's state (the format `kaava-engine-dump` prints). */
export function canonical(t: Terminal): string;
