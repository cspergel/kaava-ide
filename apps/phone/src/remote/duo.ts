// "Build, then critique" and "Let them discuss it" (crates/kaava-ipc/src/duo.rs): the PC's window runs
// both, by its own rules. The phone asks, shows the PC's words for how it goes, and has Stop. No DOM here.
import { MAX_TASK, type Agent } from './tasks';

type Obj = Record<string, unknown>;
export type DuoKind = 'critique' | 'discuss';
export interface Duo {
  /** The PC's number for this one: Stop names it. */
  run: number;
  tabs: number[];
  on: boolean;
  words: string;
  /** What else there is to say of the end. */
  more: string;
  /** When it ended, by the PC's clock. */
  at: number | null;
}
const NAME: Record<Agent, string> = { claude: 'Claude', codex: 'Codex' };
const num = (v: unknown): v is number => typeof v === 'number' && Number.isFinite(v);
const words = (v: unknown): string => (typeof v === 'string' ? v : '');

export const duos = (v: unknown): Duo[] =>
  (Array.isArray(v) ? (v as Obj[]) : []).flatMap((d) =>
    d && num(d.run) && words(d.words) ? { run: d.run, tabs: Array.isArray(d.tabs) ? d.tabs.filter(num) : [], on: d.on === true, words: words(d.words), more: words(d.more), at: num(d.at) ? d.at : null } : [],
  );

/** Its line in the conversation. With the PC's window closed nothing takes it further, so that is said. */
export const duoLine = (d: Duo, windowOpen: boolean): string => (d.on && !windowOpen ? `${d.words}. Kaava's window is closed on the PC, so it goes no further.` : [d.words, d.more].filter(Boolean).join('. ').replace(/([.?!])\. /g, '$1 '));

export const DUO: Record<DuoKind, { name: string; ask: string }> = {
  critique: { name: 'Build, then critique', ask: 'What should be built?' },
  discuss: { name: 'Let them discuss it', ask: 'What should they discuss?' },
};
/** Who does what, before it starts. */
export const duoSub = (kind: DuoKind, builder: Agent, critic: Agent): string => (kind === 'critique' ? `${NAME[builder]} builds, ${NAME[critic]} looks for problems` : 'They answer each other, up to 3 rounds');

/** Why `text` can't be sent, or null. */
export const notADuo = (text: string): string | null => (text.length > MAX_TASK ? 'That is too long to send at once.' : null);
export const LATE = 'The PC has not answered, so it may have started. Look at the chat before you start it again.';
