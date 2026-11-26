// The radar's lazy chunk's handle (ui/RadarLines.tsx: the rail's line, the queue's group, the
// pill's count, the strips' placer). main.ts loads it the first time the radar's book holds
// anything (an L3 included: it is cheap, and the line or the queue may need it next); until then
// the rail, the queue and the pill draw nothing of the radar, and nothing of it has been parsed.
import { signal } from '@preact/signals';
import type { RadarUi } from './RadarLines';

/** The chunk's parts, once it is in: a signal, so the rail, the queue and the pill draw them then. */
export const radarChunk = signal<RadarUi | null>(null);
let loading: Promise<RadarUi> | null = null;

/** Loads the chunk (once): every caller gets the same promise. */
export const loadRadar = (): Promise<RadarUi> => (loading ??= import('./RadarLines').then((m) => (radarChunk.value = m.radarUi)));
