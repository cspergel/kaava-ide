# alacritty_terminal 0.26.0, with Kaava's patches

`0.26.0/` is the crate **alacritty_terminal 0.26.0** as published on crates.io (the terminal
model of the Alacritty terminal emulator, by the Alacritty authors, project
<https://github.com/alacritty/alacritty>), with the patches below. It is the supervisor's
headless VT: each session's `Engine` (`crates/kaava-supervisor/src/engine/`) holds a `Term` fed
every delivered byte, and serializes it into snapshots (`docs/plans/2026-11-23-headless-vt.md`).
The workspace `Cargo.toml` points `alacritty_terminal` 0.26.0 at this copy with
`[patch.crates-io]`; `crates/kaava-supervisor/Cargo.toml` asks for `=0.26.0` with default
features off. Its parser, `vte` 0.15.0, is patched too: `vendor/vte/`.

| | |
|---|---|
| Source | `https://static.crates.io/crates/alacritty_terminal/alacritty_terminal-0.26.0.crate` (411,445 bytes) |
| crates.io checksum (SHA-256 of the `.crate`) | `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59`, equal to the `cksum` of 0.26.0 in the crates.io index (`https://index.crates.io/al/ac/alacritty_terminal`), not yanked; the copy in `~/.cargo/registry/cache` has the same hash |
| Upstream commit | `94e7c8874e526b1e67b349d9ba30ddf81669119e`, path `alacritty_terminal` (`0.26.0/.cargo_vcs_info.json`) |
| Licence | `Apache-2.0` (`0.26.0/LICENSE-APACHE`); the crate has no `NOTICE` file |
| Retrieved and verified | 2026-11-23 |

Every file of the `.crate` is kept, byte for byte, except the hunks below (`.gitattributes` keeps
them out of line-ending conversion).

**Modified files (Apache-2.0 §4(b)):** Kaava modified `src/grid/mod.rs`, `src/grid/storage.rs`,
`src/term/cell.rs`, `src/term/mod.rs`, `tests/ref.rs` and `tests/ref/underline/grid.json`
(2026-11-23). Each changed place in the sources carries a `Kaava P<n>` comment. The full diff
against the published crate is [`kaava-0.26.0.patch`](kaava-0.26.0.patch), except
`grid.json` (one 774 KB line), whose only change is described under P6.

## Patches

| # | Where | What | Why |
|---|---|---|---|
| P1 | `src/grid/storage.rs`, `MAX_CACHE_SIZE` | 1 000 → 64 | History rows are allocated this many at a time: 2.9 MB at 120 columns for a session's first history row. |
| P2 | `src/term/mod.rs`, `impl<T> Term<T>` | read accessors `main_grid()`, `scroll_region()`, `active_charset()`, `title()`, `cursor_style_set()` | The snapshot serializer needs the main screen under the alternate one, DECSTBM, SO/SI, the title and whether the app set a DECSCUSR (`None`: it never did, so a snapshot writes none). |
| P3 | `src/term/mod.rs`, `Config`, `Term::input` | `Config::char_width: fn(char) -> Option<usize>`, default `UnicodeWidthChar::width`; `input` calls it instead of `c.width()`. `#[allow(unpredictable_function_pointer_comparisons)]` on `Config`, whose derived `PartialEq` now compares a fn pointer | Kaava's engine must give every char xterm.js 6's unicode11 width (`engine::width`); unicode-width differs on 0.77 % of codepoints. |
| P4 | `src/term/mod.rs` `Term::drain_history`; `src/grid/mod.rs` `Grid::drop_oldest_history` | hands the main grid's history rows older than the newest `keep` to a callback, oldest first, with "continues below" (`WRAPLINE`), then drops them; it extends the cut to the end of a wrapped line, so the kept history never starts inside one | The engine's hot/cold history split: whole logical lines leaving the hot history are serialized into the cold history. |
| P6 | `src/term/cell.rs` `Flags` | `u16` → `u32`; new `WRITTEN` (1 << 16), `BLINK` (1 << 17), `OVERLINE` (1 << 18). `Cell` stays 24 bytes (asserted by Kaava's test) | xterm.js tells written cells ("has content", a printed space included) from erased ones, and draws blink and overline; a snapshot must reproduce all three. |
| P6 | `src/term/mod.rs` `Term::input`, `decaln` | `WRITTEN` is set on the cell a char is printed into (a wide char's own cell, not its spacers), and by DECALN's `E`s; erase, scroll and reset fills never set it (`Cell::reset` starts from `Cell::default()`) | xterm.js's `hasContent`. |
| P6 | `src/term/cell.rs` `Cell::clear_wide` | also removes `WRITTEN` | The half of a wide char left behind when its other half is overwritten is a blank, as in xterm.js. |
| P6 | `src/term/mod.rs` `terminal_attribute` | `Attr::BlinkSlow` (SGR 5) sets `BLINK`, `CancelBlink` (25) clears it; `Overline` (53) / `CancelOverline` (55) set and clear `OVERLINE` | As xterm.js 6. SGR 6 (`BlinkFast`) stays ignored, as in xterm.js (the plan said 5/6; xterm.js's `charAttributes` has no 6). |
| P6 | `tests/ref.rs` | `WRITTEN` is removed from the term's cells before they are compared with the recorded grids | The recordings predate the flag. |
| P6 | `tests/ref/underline/grid.json` | the 10 cells `"flags":"UNDERCURL"` → `"flags":"DOUBLE_UNDERLINE"` (the only `UNDERCURL` cells in the file; `sed 's/"flags":"UNDERCURL"/"flags":"DOUBLE_UNDERLINE"/g'`) | The recording sends `ESC[4:3;21m`: SGR 21 is now a double underline (vte P6), as in xterm.js. The only test expectation changed. |

With the patches, the crate's own tests pass (134 unit tests and 45 ref tests):

    cargo test --manifest-path vendor/alacritty_terminal/0.26.0/Cargo.toml --config 'patch.crates-io.vte.path="vendor/vte/0.15.0"'

with a scratch `CARGO_TARGET_DIR`. Run on its own, the crate is not part of the workspace
(`exclude = ["vendor"]`), so cargo writes the patched `vte` into `0.26.0/Cargo.lock`: restore
that file from git afterwards (the published lock is kept). Kaava's tests of the patches are in
`crates/kaava-supervisor/tests/vendored_engine.rs`.

## Updating

1. Download the new `.crate` from crates.io and check its SHA-256 against the `cksum` in the
   crates.io index entry for that version.
2. Unpack it into a new `vendor/alacritty_terminal/<version>/` and apply `kaava-<old>.patch`
   (`git apply --directory=vendor/alacritty_terminal/<version> vendor/alacritty_terminal/kaava-<old>.patch`,
   or by hand from the table), plus the `grid.json` edit.
3. Regenerate the patch (`diff -ruN -x grid.json <unpacked> vendor/alacritty_terminal/<version>`,
   timestamps removed), update this README and the version in the workspace `[patch.crates-io]`
   and in `crates/kaava-supervisor/Cargo.toml`, and delete the old directory.
4. Rerun the crate's tests and `cargo test -p kaava-supervisor --test vendored_engine`.
