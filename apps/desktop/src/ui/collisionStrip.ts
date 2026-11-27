// The collision banner's place (the radar plan, Task 8; question 7's decided answer): a strip above
// the terminal, in the pane's own track. It's in the radar's lazy chunk (ui/RadarLines.tsx), loaded
// with the first collision: it decides, per tab, whether its pane has a strip, and hands the banner
// to the banner's chunk (ui/Collision.tsx) to draw.
//
// - The terminal refits exactly once when a strip appears and once when it goes (the pane's
//   padding grows by the strip's fixed height: styles.css `.pane.has-collision`), and only for a
//   pane on screen. A hidden tab is fitted when it is next shown anyway.
// - While a strip is up, a new banner redraws the strip only. Its height is fixed, so it never
//   refits the terminal, and a banner that says the same thing isn't drawn again. A hidden pane's
//   strip is drawn once it is shown (main.ts syncs the strips on each show), not on every write.
// - With no collision and no strip up, a sync does nothing at all: no tab is looked at and the
//   chunk isn't loaded (X2).
import type { Banner, Collisions } from '../state/collisions';
import { bannerFor } from '../state/collisionViews';
import type { SessionId } from '../state/status';

/** A tab's pane as the strips see it. */
export interface StripPane {
  pane: HTMLElement;
  session: SessionId;
  /** On screen now (its pane is laid out). */
  shown: boolean;
}

export interface StripDeps<K> {
  /** Fits tab `key`'s terminal to its pane again. */
  refit(key: K): void;
  /** Draws `banner` into `el` (the lazy chunk; null: takes it away). */
  render(el: HTMLElement, banner: Banner | null): void;
  /**
   * What else the banner shows beyond its model (the radar plan, Task 6: who of the pair is
   * Working or waiting, whether this one is held), as a key: a change redraws the strip, nothing
   * else (never a refit).
   */
  extra?(banner: Banner): string;
}

/** The class a pane with a strip carries (its padding makes the strip's room). */
export const HAS_STRIP = 'has-collision';
const sameBanner = (a: Banner, b: Banner): boolean => JSON.stringify(a) === JSON.stringify(b);

export class CollisionStrips<K> {
  // `drawn`: the banner the strip shows (null: none yet), with its `extra`. A hidden pane's strip is
  // drawn when it is next shown (gate X1: the hidden banners were redrawn with every write, about
  // twice a second).
  private readonly strips = new Map<K, { el: HTMLElement; pane: HTMLElement; drawn: Banner | null; extra: string }>();

  constructor(private readonly deps: StripDeps<K>) {}

  /** How many panes have a strip now. */
  get size(): number {
    return this.strips.size;
  }

  /** Each tab's strip as `book` says (`panes`: every tab, asked only when there is work). */
  sync(book: Collisions, panes: () => Iterable<readonly [K, StripPane]>): void {
    if (book.size === 0 && this.strips.size === 0) return;
    for (const [key, p] of panes()) {
      const banner = bannerFor(book, p.session);
      const had = this.strips.get(key);
      if (banner && had) {
        // Hidden: drawn as it is then, once shown.
        if (!p.shown) continue;
        const extra = this.deps.extra ? this.deps.extra(banner) : '';
        const was = had.drawn;
        if (was && had.extra === extra && (was === banner || sameBanner(was, banner))) {
          had.drawn = banner;
          continue;
        }
        had.drawn = banner;
        had.extra = extra;
        this.deps.render(had.el, banner);
      } else if (banner) {
        const el = document.createElement('div');
        el.className = 'collision-strip';
        p.pane.prepend(el);
        p.pane.classList.add(HAS_STRIP);
        const entry = { el, pane: p.pane, drawn: null as Banner | null, extra: '' };
        this.strips.set(key, entry);
        if (!p.shown) continue;
        this.deps.refit(key);
        entry.drawn = banner;
        entry.extra = this.deps.extra ? this.deps.extra(banner) : '';
        this.deps.render(el, banner);
      } else if (had) {
        this.drop(key);
        if (p.shown) this.deps.refit(key);
      }
    }
  }

  /** Tab `key` is gone (closed): its strip with it, nothing refitted. */
  forget(key: K): void {
    if (this.strips.has(key)) this.drop(key);
  }

  private drop(key: K): void {
    const s = this.strips.get(key)!;
    this.strips.delete(key);
    this.deps.render(s.el, null);
    s.el.remove();
    s.pane.classList.remove(HAS_STRIP);
  }
}
