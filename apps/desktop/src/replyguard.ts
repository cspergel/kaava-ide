// Keeps xterm.js from answering terminal queries in replayed output.
//
// A replay is old output: the app that asked "what are your device attributes?" or "where is the
// cursor?" asked long ago and was answered by the terminal that showed it first. Answering again
// would type the reply into the live session (`[?1;2c` or `R` at Claude's prompt). So while a
// replay is being parsed, a parser handler registered here takes each query first and swallows it
// (returns true, so xterm.js's own handler never runs). Everything else in the replay is applied
// as usual, and every `onData` is passed through: user input is never filtered.
//
// The queries are every one xterm.js 6.0.0 answers, from its sources (node_modules/@xterm/xterm/
// src): each `triggerDataEvent` call that is not user input (the ones without `wasUserInput`).
// - common/InputHandler.ts: DA1 `CSI c` (sendDeviceAttributesPrimary), DA2 `CSI > c`
//   (sendDeviceAttributesSecondary), DSR `CSI n` 5/6 and DECXCPR `CSI ? n` (deviceStatus,
//   deviceStatusPrivate), DECRQM `CSI Ps $ p` / `CSI ? Ps $ p` (requestMode), `CSI 18 t`
//   (windowOptions), DECRQSS `DCS $ q … ST` (requestStatusString).
// - browser/CoreBrowserTerminal.ts: `CSI 14 t` / `CSI 16 t` (_reportWindowsOptions), and the
//   OSC 4 / 10 / 11 / 12 colour reports for a `?` spec (onRequestColors). Focus reports
//   (`CSI I` / `CSI O`) answer the user focusing the window, not a query: they pass.
// xterm.js 6 does not answer DA3 `CSI = c` or XTVERSION `CSI > q`; they are swallowed too, so an
// upgrade that starts answering them changes nothing here. Kitty's `CSI ? u` is answered by Kaava
// itself (session.ts, `onKittyQuery`); main.ts registers that handler before these, and xterm.js
// tries the handlers registered last first, so a replayed one is swallowed here the same way.
import type { IDisposable, IParser } from '@xterm/xterm';

type Params = (number | number[])[];

/** `CSI Ps t` window operations that report something (xterm's ctlseqs: 11, 13-21). */
const WINDOW_REPORTS = new Set([11, 13, 14, 15, 16, 18, 19, 20, 21]);

/** Whether an OSC 4 / 10 / 11 / 12 payload asks for a colour: any `?` spec. */
const asksColour = (data: string): boolean => data.split(';').includes('?');

/**
 * Registers the handlers on `parser`. `replaying` says whether the output being parsed right now
 * is a replay (`SessionView.isReplaying`); outside one, every handler returns false and xterm.js
 * answers as usual. Dispose the result to remove them.
 */
export function guardReplies(parser: IParser, replaying: () => boolean): IDisposable {
  const always = (): boolean => replaying();
  const handlers: IDisposable[] = [
    parser.registerCsiHandler({ final: 'c' }, always), // DA1
    parser.registerCsiHandler({ prefix: '>', final: 'c' }, always), // DA2
    parser.registerCsiHandler({ prefix: '=', final: 'c' }, always), // DA3
    parser.registerCsiHandler({ final: 'n' }, always), // DSR, CPR
    parser.registerCsiHandler({ prefix: '?', final: 'n' }, always), // DECXCPR and other DEC DSRs
    parser.registerCsiHandler({ intermediates: '$', final: 'p' }, always), // DECRQM, ANSI modes
    parser.registerCsiHandler({ prefix: '?', intermediates: '$', final: 'p' }, always), // DECRQM, DEC modes
    parser.registerCsiHandler({ prefix: '>', final: 'q' }, always), // XTVERSION
    parser.registerCsiHandler({ prefix: '?', final: 'u' }, always), // kitty keyboard flags (session.ts answers live ones)
    // Only the reports: 22/23 (title stack) and the rest are applied as usual.
    parser.registerCsiHandler({ final: 't' }, (params: Params) => replaying() && WINDOW_REPORTS.has(Number(params[0] ?? 0))),
    parser.registerDcsHandler({ intermediates: '$', final: 'q' }, always), // DECRQSS
    // Colour sets in a replay still apply; only a payload with a query is swallowed (whole).
    ...[4, 10, 11, 12].map((osc) => parser.registerOscHandler(osc, (data) => replaying() && asksColour(data))),
  ];
  return {
    dispose() {
      for (const h of handlers) h.dispose();
    },
  };
}
