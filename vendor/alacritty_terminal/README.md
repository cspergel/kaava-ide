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

**Modified files (Apache-2.0 §4(b)):** Kaava modified `src/grid/mod.rs`, `src/grid/row.rs`,
`src/grid/storage.rs`, `src/term/cell.rs`, `src/term/mod.rs`, `tests/ref.rs` and
`tests/ref/underline/grid.json`, and added `src/grid/xterm_reflow.rs` and `src/term/xterm_links.rs` (2026-11-23). Each changed place in the sources carries a `Kaava P<n>` comment. The full diff
against the published crate is [`kaava-0.26.0.patch`](kaava-0.26.0.patch), except
`grid.json` (one 774 KB line), whose only change is described under P6.

## Patches

| # | Where | What | Why |
|---|---|---|---|
| P1 | `src/grid/storage.rs`, `MAX_CACHE_SIZE` | 1 000 → 64 | History rows are allocated this many at a time: 2.9 MB at 120 columns for a session's first history row. |
| P2 | `src/term/mod.rs`, `impl<T> Term<T>` | read accessors `main_grid()`, `scroll_region()`, `active_charset()`, `title()`, `cursor_style_set()` | The snapshot serializer needs the main screen under the alternate one, DECSTBM, SO/SI, the title and whether the app set a DECSCUSR (`None`: it never did, so a snapshot writes none). |
| P3 | `src/term/mod.rs`, `Config`, `Term::input` | `Config::char_width: fn(char) -> Option<usize>`, default `UnicodeWidthChar::width`; `input` calls it instead of `c.width()`. `#[allow(unpredictable_function_pointer_comparisons)]` on `Config`, whose derived `PartialEq` now compares a fn pointer | Kaava's engine must give every char xterm.js 6's unicode11 width (`engine::width`); unicode-width differs on 0.77 % of codepoints. |
| P4 | `src/term/mod.rs` `Term::drain_history`; `src/grid/mod.rs` `Grid::drop_oldest_history` | hands the main grid's history rows older than the newest `keep` to a callback, oldest first, with "continues below" (the next row's `Row::wrapped`, P7; was `WRAPLINE`), then drops them; it extends the cut to the end of a wrapped line, so the kept history never starts inside one | The engine's hot/cold history split: whole logical lines leaving the hot history are serialized into the cold history. |
| P6 | `src/term/cell.rs` `Flags` | `u16` → `u32`; new `WRITTEN` (1 << 16), `BLINK` (1 << 17), `OVERLINE` (1 << 18). `Cell` stays 24 bytes (asserted by Kaava's test) | xterm.js tells written cells ("has content", a printed space included) from erased ones, and draws blink and overline; a snapshot must reproduce all three. |
| P6 | `src/term/mod.rs` `Term::input`, `decaln` | `WRITTEN` is set on the cell a char is printed into (a wide char's own cell, not its spacers), and by DECALN's `E`s; erase, scroll and reset fills never set it (`Cell::reset` starts from `Cell::default()`) | xterm.js's `hasContent`. |
| P6 | `src/term/cell.rs` `Cell::clear_wide` | also removes `WRITTEN` | The half of a wide char left behind when its other half is overwritten is a blank, as in xterm.js. |
| P6 | `src/term/mod.rs` `terminal_attribute` | `Attr::BlinkSlow` (SGR 5) sets `BLINK`, `CancelBlink` (25) clears it; `Overline` (53) / `CancelOverline` (55) set and clear `OVERLINE` | As xterm.js 6. SGR 6 (`BlinkFast`) stays ignored, as in xterm.js (the plan said 5/6; xterm.js's `charAttributes` has no 6). |
| P6 | `tests/ref.rs` | `WRITTEN` is removed from the term's cells before they are compared with the recorded grids | The recordings predate the flag. |
| P6 | `tests/ref/underline/grid.json` | the 10 cells `"flags":"UNDERCURL"` → `"flags":"DOUBLE_UNDERLINE"` (the only `UNDERCURL` cells in the file; `sed 's/"flags":"UNDERCURL"/"flags":"DOUBLE_UNDERLINE"/g'`) | The recording sends `ESC[4:3;21m`: SGR 21 is now a double underline (vte P6), as in xterm.js. The only test expectation changed. |

| P7 | `src/grid/xterm_reflow.rs` (new, 681 lines) | xterm.js 6.0.0's `Buffer.resize`, `_reflowLarger` / `_reflowSmaller`, `BufferReflow.ts` and the `BufferLine` helpers they use, ported function by function, each naming the function it ports (xterm.js tag `6.0.0`, MIT, (c) the xterm.js authors). It ports the configuration Kaava runs: no `windowsPty`, no `windowsMode`, `reflowCursorLine` off. Its quirks are kept, among them: the cursor's wrapped line is not reflowed; rows shrinking pop lines below the cursor whatever they hold; `CircularList.pop` leaves the line readable, so `_reflowSmaller` reflows lines it has just popped; a push into a full list drops the oldest line; `copyCellsFrom` reads past a row's end as 0 (a width-0 cell) and copies combined strings by its FIXME rule; the "sanity check" break. `Grid::xterm_resize` / `xterm_resize_empty` | Kaava's engine must hold the rows the xterm.js that draws it holds after a resize (docs/plans/2026-11-23-headless-vt.md, Task 6, gate G9). alacritty's own `Grid::resize` stays, unused by Kaava. |
| P7 | `src/grid/row.rs` | `Row::wrapped()` / `set_wrapped()`: xterm.js's `isWrapped`, owned by the row and moving with it; `Row::combined()` / `set_combined()`: xterm.js's per-line `_combined` map; `Row::set_len` (`BufferLine.resize`); `Row::reset` clears both | alacritty's `WRAPLINE` marks the row above and is lost when a scroll region moves rows apart, or when the last cell is erased; Kaava no longer reads it. |
| P7 | `src/grid/storage.rs` | `Storage::swap` for a 6-qword `Row`; `Storage::replace_rows` | `Row` grew a flag and a pointer. |
| P7 | `src/grid/mod.rs` | `pub mod xterm_reflow`; `Grid::scroll_up_in_place`; rows a scroll resets are the grid's width | `CSI S` / `DL` without history; xterm.js's new lines are `cols` wide, also on an alternate screen whose rows keep cells past a narrowing. |
| P7 | `src/term/cell.rs` | `Flags::ZERO_WIDTH` (a zero-width char printed on its own: width 0, with content); `Cell::set_zerowidth` | xterm.js's print of a combining mark that joins nothing. |
| P7 | `src/term/mod.rs` | `Term::xterm_resize(size, scrollback, history_above)`, and `Config::xterm_js` (off by default: upstream behaviour). The flag switches on xterm.js's parser semantics where they differ. **Wrapping and erasing:** `isWrapped` kept by wrap, LF, EL, ED and DECALN, ED 1's absolute `j + 1` quirk included; ED 2 in place; ED 0 with a wrap pending; ED 1 from the second row; `replaceCells`' wide-char edges on EL / ED / ECH, past the screen on a longer row; EL 1 / ED 1 one cell further with a wrap pending. **Scrolling:** `CSI S` and `DL` without history, and IL / DL homing the column; DECSTBM clamped before it is validated; CUU / CUD stopping at the margins, and an origin-mode cursor kept in the region. **Cursor:** LF, RI, ECH and DECRC ending a pending wrap, DECRC from `savedX`; a saved cursor that follows the lines scrolled into the history (xterm.js's `savedY` is absolute) and is clamped on DECRC. **Screens:** the alternate screen's own scroll region, saved cursor, history (an empty alternate buffer's `maxLength` never shrinks) and fresh rows; `?1049h/l` saving and restoring every time; `?47`, `?1047` and `?1048`. **Printing:** the join state of a print run (`Handler::reset_join_state`, vte P7); the end-of-run null of an orphaned second half; a print into a wide char's second half nulling the first with the pen; the null a wide char leaves on a recycled one-row screen. **Modes:** `?6l` homes the cursor; `?12` and `?1005` are ignored; LNM's line feed; `?45` reverse wraparound (`Term::reverse_wraparound`); DECSTR (`Handler::soft_reset`, vte P7). `Term::end_print_run`, `Term::reverse_wraparound`. P4's `drain_history` cuts by `Row::wrapped` | The fuzz and the review of Tasks 1-5 showed each one diverging from `@xterm/headless`; the engine's state must be xterm.js's. Gating on `Config::xterm_js` keeps the crate's own tests valid. |
| P8 | `src/term/cell.rs` | `Hyperlink::id_is_generated()` (`HyperlinkInner::generated`, left out of equality and hashing) | A snapshot writes a link without the id alacritty generated, and with any id the application gave, even one ending in `_alacritty`. |
| P10 | `src/grid/row.rs` | `Row::occ()`: the row's `occ` bound, read-only (no behaviour change). Every cell at or past it equals the row's last cell; P7's `set_len` and reflow keep that (`vendored_engine::p10_*` checks every row through printing, erasing and resizes) | The cold writer stops its last-used-cell scan there instead of at the row's end. |
| P11 | `src/term/mod.rs` | With `Config::xterm_js`, more of xterm.js 6.0.0's `InputHandler` (each found by the differential fuzz at a fixed size, `tests/snapshot_differential.rs`). **Charsets** (`CharsetService`): one set of G0-G3 and one level, mirrored into every cursor's `charsets` (`set_charsets`); the mapping printing uses (`Term::xterm_charsets`) follows SO / SI and a designation of the active level; DECSC saves only that mapping, per buffer, and DECRC restores only it; the DEC graphics set leaves `_` unmapped. **REP** (`Handler::repeat_preceding_char`, vte P11): only right after a print (`last_join_width`, the join state xterm.js's CSI handlers see), the whole string of the cell `x - width` (its combining marks too), as one print run. **Mouse:** resetting any of `?1000` / `?1002` / `?1003` ends tracking. **SD** (`CSI T`): its blank lines have the default attributes; RI no longer goes through `Handler::scroll_down`. **IND / NEL** (`Handler::index`, vte P11): a line feed that leaves the wrap flag of the row it moves onto, and LNM, alone | The engine's state must be xterm.js's (G8). |
| P12 | `src/term/mod.rs` | Throughput, no change in behaviour (the committed differential and reflow cases are unchanged, and the live fuzz finds the same seeds): `Term::input` gives printable ASCII width 1 without calling `Config::char_width` (P3: every width table agrees there); `write_at_cursor` sets P6's `WRITTEN` (and P7's `ZERO_WIDTH`) with the rest of the cell instead of indexing it again; `end_print_run` reads the cursor cell before it clones the pen; `Handler::input_ascii` (vte P12) prints a run of printable ASCII straight into the row's cells, with `Config::xterm_js` and outside insert mode, falling back to `input` for a pending wrap or half of a wide char | P7 and P9 had taken the parse from about 200 MiB/s to 132-160 (gate G2: at least 150; the plan's target 180 for flood). |
| P13 | `src/term/xterm_links.rs` (new), `src/term/mod.rs`, `src/term/cell.rs`, `src/grid/xterm_reflow.rs` | xterm.js 6.0.0's link lifetime (`OscLinkService` and the buffers' line markers, ported in `xterm_links.rs`), with `Config::xterm_js`. OSC 8 registers a link (its `urlId`, kept in `Hyperlink::url_id`, left out of equality) with a marker on the cursor's line; `id=` names one live link, an empty id is none. Every printed char adds its line before it wraps (so the char that wraps is added on the line it leaves). Markers are line numbers in xterm.js's list, counted from its `ybase` (`xbase_main`: the main buffer's, cold rows included; the alternate buffer's is its history), moved by the events xterm.js's list fires: a line feed at the bottom of a region at the top (an insert below it unless it is the last row; a trim when the buffer is full), SU / SD / IL / DL (a delete and an insert per line), ED 3 (a trim); ED's reset lines clear theirs (`clearMarkers`), leaving the alternate screen clears all of its own, a reset leaves the old ones in place for good; a region lower down scrolls without events. A link with no marker left has no data: `Term::link_alive` is false, its cells and the pen keep it (`Cell::url_id`). A resize replays the events xterm.js's reflow fires (`grid::xterm_reflow::LineEvent`, returned by `Grid::xterm_resize`: `reflowLargerCreateNewLayout`'s deletes, `_reflowSmaller`'s inserts and trims, the trims of `push` and of a shrinking `maxLength`); **not ported:** the cold rows are not reflowed, so a main-buffer trim (which takes the oldest, cold lines) is not applied, and markers on cold lines keep their numbers | xterm.js draws such cells with its link underline and opens nothing; the engine's state must be xterm.js's. |
| P14 | `src/term/mod.rs` | With `Config::xterm_js`: DECNKM (`?66`) is the application keypad (`TermMode::APP_KEYPAD`), as in xterm.js; RIS keeps what xterm.js 6.0.0's `reset` keeps (it resets the input handler's pen, the buffers, the charsets, `CoreService`'s modes and the mouse): a hidden cursor (`isCursorHidden` is not one of them), LNM (xterm.js's `convertEol` option) and the title and its stack | Found by the wiring agent's replies fixture (DECRQM `?66`, `?25` after RIS) and pinned by differential streams; the engine's state must be xterm.js's. |

With the patches, the crate's own tests pass (135 unit tests, 45 ref tests and 1 doc test):

    cargo test --manifest-path vendor/alacritty_terminal/0.26.0/Cargo.toml --config 'patch.crates-io.vte.path="vendor/vte/0.15.0"'

with a scratch `CARGO_TARGET_DIR`. Run on its own, the crate is not part of the workspace
(`exclude = ["vendor"]`), so cargo writes the patched `vte` into `0.26.0/Cargo.lock`: restore
that file from git afterwards (the published lock is kept). Kaava's tests of the patches are in
`crates/kaava-supervisor/tests/vendored_engine.rs`, and of P7 in `tests/reflow_fixtures.rs`,
`tests/reflow_fuzz.rs` (2 000 random seeds against a live `@xterm/headless`) and
`apps/desktop/src/reflow.fixtures.test.ts`.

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

**An xterm.js update** (P7 follows its 6.0.0 tag) means rerunning `node
apps/desktop/scripts/reflow-scenarios.mjs generate`, the fixture tests on both sides (they fail on
any change to xterm.js's resize) and the fuzz, then porting the diff of `Buffer.ts` /
`BufferReflow.ts` onto `xterm_reflow.rs` function by function.
