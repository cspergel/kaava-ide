// The window's placement, between the Rust side and the supervisor (Phase 1 plan, Task 5).
//
// At start, the page tells Rust where the window goes, once: the placement the supervisor kept
// (`state.window`), or none (`placement: null`: an older supervisor, or nothing kept). Rust shows
// the window there (lib.rs `place_window`; it shows it by itself after 1.5 s otherwise).
//
// As the window moves, Rust tells the page what to save (`kaava://placement`); the page hands the
// latest to the supervisor (`save_window`) once the moves have stopped for SAVE_DELAY_MS, so a drag
// is one save, not hundreds.
import type { WindowPlacement } from './protocol';

/** A drag or a resize is saved once it has been still this long. */
export const SAVE_DELAY_MS = 500;

/** Calls `place` once, with the first placement it is given (later ones, after a reconnect, are not where the window goes). */
export class Placer {
  private done = false;
  constructor(private readonly place: (placement: WindowPlacement | null) => void) {}

  /** Places the window, the first time only. */
  placeOnce(placement: WindowPlacement | null): void {
    if (this.done) return;
    this.done = true;
    this.place(placement);
  }
}

/** Hands the latest placement to `save`, once the placements have stopped coming for `delayMs`. */
export class PlacementSaver {
  private timer: ReturnType<typeof setTimeout> | null = null;
  private latest: WindowPlacement | null = null;
  constructor(
    private readonly save: (placement: WindowPlacement) => void,
    private readonly delayMs = SAVE_DELAY_MS,
  ) {}

  /** A new placement: saved once none has come for `delayMs`. */
  queue(placement: WindowPlacement): void {
    this.latest = placement;
    if (this.timer !== null) clearTimeout(this.timer);
    this.timer = setTimeout(() => {
      this.timer = null;
      const p = this.latest;
      this.latest = null;
      if (p) this.save(p);
    }, this.delayMs);
  }
}
