// Photos and videos for a message, in a chunk of its own: loaded when the first one is picked.
//
// Each photo is made smaller here and is a JPEG when it leaves (so nothing of where or when it was taken
// goes with it); of a video only a few stills are sent, never the video. They go to the PC as soon as they
// are picked, one at a time, and wait there under the names it gave until Send. What the connection drops
// is sent again by itself; what the PC refuses is taken off with a word.
import type { Client, Refusal } from './client';
import { h, icon } from './dom';
import type { How } from './together';

/** crates/kaava-ipc/src/remote.rs: `MAX_PHOTOS`, `MAX_PHOTO_BYTES`. */
export const MOST = 10;
export const MAX_BYTES = 1_400_000;
/** The longest side sent: enough to read a screenshot's small text. */
const EDGE = 2000;
const MAX_VIDEO_S = 120;
const THUMB = 144;

export interface Shot {
  thumb: HTMLCanvasElement;
  /** Each picture's bytes (base64), until its message has gone, and its name on the PC. */
  pics: Array<{ data: string; name: string | null; tries: number }>;
  /** A video's length. */
  secs: number | null;
  /** Its file is still being read. */
  making: boolean;
}

type Source = CanvasImageSource & { width: number; height: number };

function drawn(src: CanvasImageSource, sx: number, sy: number, sw: number, sh: number, w: number, hh: number, into = document.createElement('canvas')): HTMLCanvasElement {
  into.width = w;
  into.height = hh;
  const g = into.getContext('2d')!;
  // A JPEG has no transparency: what was clear is white, not black.
  g.fillStyle = '#fff';
  g.fillRect(0, 0, w, hh);
  g.drawImage(src, sx, sy, sw, sh, 0, 0, w, hh);
  return into;
}
/** The size to send: the longest side at most `edge`, never larger than it is. */
export function fitted(w: number, hh: number, edge: number): [number, number] {
  const k = Math.min(1, edge / Math.max(w, hh, 1));
  return [Math.max(1, Math.round(w * k)), Math.max(1, Math.round(hh * k))];
}
/** `src` as a JPEG (base64) of at most [`MAX_BYTES`]: a little coarser, then smaller, until it is. */
export function jpeg(src: CanvasImageSource, w: number, hh: number, most = MAX_BYTES): string {
  for (let edge = EDGE; ; edge *= 0.75) {
    const [a, b] = fitted(w, hh, edge);
    const c = drawn(src, 0, 0, w, hh, a, b);
    for (const q of [0.85, 0.65]) {
      const data = c.toDataURL('image/jpeg', q).split(',')[1] ?? '';
      if (data && (data.length / 4) * 3 <= most) return data;
    }
    if (edge < 200) throw new Error('no picture');
  }
}
/** The middle of it, square. */
function thumbOf(src: CanvasImageSource, w: number, hh: number, into: HTMLCanvasElement): void {
  const s = Math.min(w, hh);
  drawn(src, (w - s) / 2, (hh - s) / 2, s, s, THUMB, THUMB, into);
}
async function opened(file: Blob): Promise<Source> {
  try {
    return await createImageBitmap(file);
  } catch {
    // A kind only an image element reads here.
    const img = new Image();
    img.src = await new Promise<string>((ok, no) => {
      const r = new FileReader();
      r.onload = () => ok(String(r.result));
      r.onerror = no;
      r.readAsDataURL(file);
    });
    await img.decode();
    return img;
  }
}

/** When a video's stills are taken: evenly, never its very first or last moment. */
export function moments(secs: number): number[] {
  const n = secs <= 10 ? 4 : 6;
  return Array.from({ length: n }, (_, i) => ((i + 0.5) / n) * secs);
}
export const clock = (secs: number): string => `${Math.floor(secs / 60)}:${String(Math.round(secs) % 60).padStart(2, '0')}`;
const heard = (el: HTMLElement, name: string, ms = 15_000): Promise<void> =>
  new Promise((ok, no) => {
    const t = setTimeout(() => no(new Error(name)), ms);
    el.addEventListener(name, () => (clearTimeout(t), ok()), { once: true });
    el.addEventListener('error', () => (clearTimeout(t), no(new Error('error'))), { once: true });
  });

class TooLong extends Error {}

async function readVideo(file: Blob, shot: Shot): Promise<void> {
  const v = document.createElement('video');
  const url = URL.createObjectURL(file);
  try {
    Object.assign(v, { muted: true, playsInline: true, preload: 'auto' });
    const ready = heard(v, 'loadeddata');
    v.src = url;
    v.load();
    // iOS reads no picture of a video that was never played.
    void v.play().then(() => v.pause(), () => {});
    await ready;
    if (!Number.isFinite(v.duration) || v.videoWidth === 0) throw new Error('no video');
    if (v.duration > MAX_VIDEO_S + 1) throw new TooLong();
    v.pause();
    for (const t of moments(v.duration)) {
      const there = heard(v, 'seeked');
      v.currentTime = t;
      await there;
      shot.pics.push({ data: jpeg(v, v.videoWidth, v.videoHeight), name: null, tries: 0 });
      if (shot.pics.length === 1) thumbOf(v, v.videoWidth, v.videoHeight, shot.thumb);
    }
    shot.secs = v.duration;
  } finally {
    v.removeAttribute('src');
    v.load();
    URL.revokeObjectURL(url);
  }
}

/** The words that say which pictures are a video's stills; empty with no video. */
export function videoWords(shots: Array<Pick<Shot, 'secs'> & { pics: unknown[] }>): string {
  let at = 0;
  return shots
    .flatMap((s) => {
      const from = at + 1;
      at += s.pics.length;
      return s.secs === null ? [] : [`(${s.pics.length === at && shots.length === 1 ? 'The pictures' : `Pictures ${from} to ${at}`} are stills from a ${clock(s.secs)} video, in order.)`];
    })
    .join('\n');
}

export class Photos {
  private trays = new Map<string, Shot[]>();
  private busy = false;

  constructor(
    private readonly c: Client,
    private readonly say: (words: string) => void,
    private readonly changed: () => void,
  ) {}

  of(key: string): Shot[] {
    return this.trays.get(key) ?? [];
  }
  /** Something is picked and not sent. */
  get any(): boolean {
    return [...this.trays.values()].some((t) => t.length > 0);
  }
  /** `wait`: something is still on its way to the PC. */
  state(key: string): 'none' | 'wait' | 'ready' {
    const t = this.of(key);
    return t.length === 0 ? 'none' : t.some((s) => s.making || s.pics.some((p) => p.name === null)) ? 'wait' : 'ready';
  }
  /** Changes with what [`Photos.els`] shows. */
  mark(key: string): string {
    return this.of(key).map((s) => `${s.making}${s.secs}${s.pics.filter((p) => p.name !== null).length}/${s.pics.length}`).join();
  }
  els(key: string): HTMLElement[] {
    return this.of(key).map((s, i) => {
      const what = s.secs === null ? `Photo ${i + 1}` : `Video ${i + 1}, ${s.pics.length} stills`;
      const wait = s.making || s.pics.some((p) => p.name === null);
      return h(`div.shot${wait ? '.wait' : ''}`, { role: 'group', 'aria-label': wait ? `${what}, on its way to the PC` : what }, s.thumb, s.secs === null ? null : h('span', null, clock(s.secs)), h('button', { type: 'button', 'aria-label': `Remove ${what.split(',')[0]}`, onclick: () => (this.drop(key, s), this.changed()) }, icon('x')));
    });
  }
  private drop(key: string, s: Shot): void {
    this.trays.set(key, this.of(key).filter((x) => x !== s));
  }

  async add(key: string, files: File[]): Promise<void> {
    const count = (): number => this.of(key).reduce((n, s) => n + Math.max(1, s.pics.length), 0);
    for (const f of files) {
      const video = f.type.startsWith('video/');
      if (count() + (video ? 6 : 1) > MOST) {
        this.say(`One message takes ${MOST} pictures at most. A video counts as up to 6.`);
        break;
      }
      const s: Shot = { thumb: h('canvas') as HTMLCanvasElement, pics: [], secs: null, making: true };
      this.trays.set(key, [...this.of(key), s]);
      this.changed();
      try {
        if (video) await readVideo(f, s);
        else {
          const src = await opened(f);
          s.pics.push({ data: jpeg(src, src.width, src.height), name: null, tries: 0 });
          thumbOf(src, src.width, src.height, s.thumb);
          (src as ImageBitmap).close?.();
        }
        s.making = false;
      } catch (e) {
        this.drop(key, s);
        this.say(e instanceof TooLong ? 'A video can be 2 minutes long at most.' : `This phone couldn't read that ${video ? 'video' : 'photo'}.`);
      }
      this.pump();
      this.changed();
    }
  }

  /** Sends the next picture the PC doesn't have yet. */
  pump(): void {
    if (this.busy || !this.c.live) return;
    for (const [key, t] of this.trays)
      for (const s of t) {
        const p = s.making ? undefined : s.pics.find((x) => x.name === null);
        if (!p) continue;
        this.busy = this.c.photo(p.data, (name, why) => {
          this.busy = false;
          p.name = name;
          p.tries += 1;
          if (name === null && (why !== 'late' || p.tries >= 3)) {
            this.drop(key, s);
            this.say(why === 'off' ? 'Kaava Remote is off on the PC.' : `The PC didn't take that ${s.secs === null ? 'photo' : 'video'}. Add it again.`);
          }
          this.pump();
          this.changed();
        });
        return;
      }
  }

  /** Takes them out of the tray for a message. `went` says how that went: whoever lacks it gets them back. */
  take(key: string): { names: string[]; words: string; went: (how: How) => void } {
    const all = this.of(key);
    this.trays.set(key, []);
    return {
      names: all.flatMap((s) => s.pics.map((p) => p.name!)),
      words: videoWords(all),
      went: (how) => {
        if (how === 'has') return;
        // Gone from the PC (kept a week there): sent again.
        if ((how as Refusal) === 'no_photo') for (const p of all.flatMap((s) => s.pics)) p.name = null;
        this.trays.set(key, [...all, ...this.of(key)]);
        this.pump();
        this.changed();
      },
    };
  }
}
