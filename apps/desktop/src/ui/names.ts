// How the chrome names a session and an alert in words (the queue, the toast, the strip).
import type { QueueItem } from '../state/status';
import type { Store } from '../state/store';

/** "DippMe", from the shown projects (names told apart), else the folder's name. */
export function projectName(store: Store, key: string): string {
  return store.projects.value.find((p) => p.key === key)?.name ?? store.model.get(key)?.name ?? key;
}

/** The supervisor's title of a session ("S02 · Claude"), else "S02". */
export function sessionName(store: Store, id: number): string {
  return store.sessions.value.find((s) => s.id === id)?.title ?? `S${String(id).padStart(2, '0')}`;
}

/** The one line under an alert: why it failed, the topic its agent set, or what it waits for. */
export function alertLine(store: Store, item: QueueItem): string {
  const topic = item.title && item.title !== sessionName(store, item.session) ? item.title.replace(/^[^\p{L}\p{N}\s]+ /u, '') : null;
  if (item.kind === 'failed') return item.reason ? `Ended: ${item.reason}` : item.exitCode === null || item.exitCode === undefined ? 'Ended without an exit code' : `Exited with code ${item.exitCode}`;
  if (item.kind === 'done') return topic ?? (item.exitCode === 0 ? 'Exited with code 0' : 'Finished');
  if (item.kind === 'needsYou') return topic ? `Waiting for you: ${topic}` : 'Waiting for you';
  return topic ?? 'Working';
}

let clock: Intl.DateTimeFormat | undefined;
/**
 * A clock time ("14:05"): it never ticks, so nothing re-renders while a list is open. One formatter
 * for every call: `toLocaleTimeString` with options builds one each time (about 40 µs against 1), and a
 * collision banner's tooltip names a time per file and session (gate A1: 7 ms a second).
 */
export function clockTime(at: number): string {
  return (clock ??= new Intl.DateTimeFormat([], { hour: '2-digit', minute: '2-digit' })).format(at);
}
