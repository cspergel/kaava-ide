// The collision banner in words (the radar plan, Task 8; X9), pure. Only the banner's lazy chunk
// (ui/Collision.tsx) reads this, so the words stay out of the main bundle (X10).
// Each banner names its evidence and its limit. L2 says the file changed and whose edits don't
// explain it, never who changed it. Times are clock times, never a ticking duration.
import type { Banner, CollisionFile } from './collisions';
import { fileName } from './collisionViews';
import type { SessionId } from './status';

/** What the banner's words are made of: a session's name, a clock time. */
export interface Namer {
  name(id: SessionId): string;
  time(at: number): string;
}

/** The banner in words: a title and three lines, each one line (the strip's height never changes). */
export interface BannerWords {
  title: string;
  lines: [string, string, string];
  /** The evidence and the limits, whole (the tooltip). */
  tooltip: string;
}

const plural = (n: number, one: string, many = `${one}s`): string => `${n} ${n === 1 ? one : many}`;

/** "(and 2 more files)", or nothing. */
function andMore(b: Banner): string {
  const n = b.files.length - 1 + b.more;
  return n > 0 ? ` (and ${plural(n, 'more file')})` : '';
}

/** Who edited the first file when: "S02 at 14:02, S03 at 14:05" (each session once, its last). */
function whoWhen(f: CollisionFile, n: Namer): string {
  const last = new Map<SessionId, number>();
  for (const by of f.by) last.set(by.session_id, Math.max(last.get(by.session_id) ?? 0, by.at));
  return [...last].sort((a, b) => a[1] - b[1]).map(([s, at]) => `${n.name(s)} at ${n.time(at)}`).join(', ');
}

/**
 * The banner's words by level (X9): each names its evidence and its limit. L2 says the file
 * changed and whose edits don't explain it, never who changed it.
 */
export function bannerWords(b: Banner, n: Namer): BannerWords {
  const f = b.files[0];
  const file = f ? fileName(f.path) : 'a file';
  const files = b.files.map((x) => `${x.path}: ${whoWhen(x, n)}`).join('\n') + (b.more > 0 ? `\n+${b.more} more` : '');
  const others = b.others > 0 ? ` Also in ${plural(b.others, 'other collision')}.` : '';
  if (b.level === 'edited_outside') {
    return {
      title: 'Edited the shared copy after it was isolated.',
      lines: [
        `${n.name(b.me)} edited ${file}${andMore(b)} in ${b.worktree}, outside its own copy.`,
        `Its conversation still holds the shared copy's paths, so it may keep using them.${others}`,
        "Kaava changed nothing; it can't tell whether the edits conflict.",
      ],
      tooltip: `Seen in ${n.name(b.me)}'s own transcript: an edit call naming a file outside its worktree, after it was isolated.\n${files}`,
    };
  }
  const other = b.other === null ? 'another session' : n.name(b.other);
  if (b.level === 'changed_under') {
    // The model lists the file's touchers' edits first and the session working there last.
    const toucher = f?.by.find((x) => x.session_id !== f.by[f.by.length - 1].session_id)?.session_id ?? b.me;
    const suspect = f && f.by.length > 0 ? f.by[f.by.length - 1].session_id : b.other;
    const working = [toucher, suspect].filter((s, i, a): s is SessionId => s !== null && a.indexOf(s) === i).map((s) => n.name(s)).join(' and ');
    return {
      title: 'Changed while two sessions worked.',
      lines: [
        `${file}${andMore(b)} changed while ${working} were working, and ${n.name(toucher)}'s edits don't explain it.`,
        `Something else changed it: maybe ${suspect === null ? 'a command' : `${n.name(suspect)}'s command`}, a formatter, or you.${others}`,
        "Kaava can't tell what wrote it.",
      ],
      tooltip: `Seen: the file changed on disk at a moment no edit call explains, while ${working} were working in ${b.worktree}. Shell commands name no files, so Kaava can't say which one wrote it.\n${files}`,
    };
  }
  const since = b.dirty ? 'since it was last committed' : 'since it was last clean';
  return {
    title: 'Possible collision.',
    lines: [
      `${other} is also editing ${file}${andMore(b)} in ${b.worktree}.`,
      `Edited by both ${since}: ${f ? whoWhen(f, n) : ''}.${b.alsoChangedUnder ? ' It also changed on disk in a way neither edit explains.' : ''}${others}`,
      "Kaava can't tell whether the edits conflict.",
    ],
    tooltip: `Seen: both sessions' edit calls named these files while they stayed uncommitted.\n${files}`,
  };
}
