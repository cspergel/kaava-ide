# vte 0.15.0, with Kaava's patches

`0.15.0/` is the crate **vte 0.15.0** as published on crates.io (the parser under
`alacritty_terminal`, by the Alacritty authors, project <https://github.com/alacritty/vte>), with
the patches below. Kaava uses it only through `vendor/alacritty_terminal/` (the supervisor's
session engine, `crates/kaava-supervisor/src/engine/`); the workspace `Cargo.toml` points every
`vte` 0.15.0 at this copy with `[patch.crates-io]`.

| | |
|---|---|
| Source | `https://static.crates.io/crates/vte/vte-0.15.0.crate` (57,487 bytes) |
| crates.io checksum (SHA-256 of the `.crate`) | `a5924018406ce0063cd67f8e008104968b74b563ee1b85dde3ed1f7cb87d3dbd`, equal to the `cksum` of 0.15.0 in the crates.io index (`https://index.crates.io/3/v/vte`), not yanked; the copy in `~/.cargo/registry/cache` has the same hash |
| Upstream commit | `3b3da71c34cc1256c7e20981cf03f8eb95e08ffc` (`0.15.0/.cargo_vcs_info.json`) |
| Licence | `Apache-2.0 OR MIT` (`0.15.0/LICENSE-APACHE`, `0.15.0/LICENSE-MIT`); the crate has no `NOTICE` file |
| Retrieved and verified | 2026-11-23 |

Every file of the `.crate` is kept, byte for byte, except the hunks below (`.gitattributes` keeps
them out of line-ending conversion). Its own `.gitignore` hides `0.15.0/Cargo.lock` from git; the
lock file is still the published one.

**Code and data from xterm.js (MIT):** the national replacement character sets of P22
(`StandardCharset::xterm_map`, xterm.js 6.0.0's `common/data/Charsets.ts`) and the parser
behaviour P9, P16, P18 and P19 port (its `EscapeSequenceParser`, `OscParser`, `Utf8ToUtf32`)
come from xterm.js; its copyright and permission notice is
[`LICENSE-xterm.js`](LICENSE-xterm.js) (from the `@xterm/xterm` 6.0.0 package).

**Modified files (Apache-2.0 §4(b)):** Kaava modified `src/ansi.rs` and `src/lib.rs` (2026-11-23). Each changed
place carries a `Kaava P<n>` comment. The full diff against the published crate is
[`kaava-0.15.0.patch`](kaava-0.15.0.patch).

## Patches

| # | Where | What | Why |
|---|---|---|---|
| P5 | `src/ansi.rs`, `impl Default for SyncState` | `Vec::new()` instead of `Vec::with_capacity(SYNC_BUFFER_SIZE)` | Every `Processor` held 2 MiB up front for synchronized updates (`?2026`). Kaava's engine never holds an update (its `Timeout` is never pending), so the buffer is never used; it now grows only if it is. |
| P6 | `src/ansi.rs`, `enum Attr` | new `Attr::Overline` and `Attr::CancelOverline` | xterm.js draws SGR 53 / 55 (overline); the engine must keep them for its snapshots (`alacritty_terminal` P6). |
| P6 | `src/ansi.rs`, `attrs_from_sgr_parameters` | `[21]` → `Attr::DoubleUnderline` (was `Attr::CancelBold`); `[53]` → `Attr::Overline`, `[55]` → `Attr::CancelOverline` | xterm.js reads SGR 21 as a double underline (as ECMA-48 does); the engine's state must be xterm.js's. `Attr::CancelBold` is kept, unused, so the enum only grows. |
| P7 | `src/ansi.rs`, `trait Handler` and `Performer` | new `Handler::reset_join_state()`, called before every execute, CSI / ESC / OSC dispatch and DCS unhook; new `Handler::soft_reset()` for `CSI ! p` (DECSTR); both default to nothing | xterm.js joins a zero-width char only to a cell printed with nothing else in between (its parser's `precedingJoinState`); and DECSTR is xterm.js's `softReset` (alacritty_terminal P7). |
| P9 | `src/lib.rs`, `Parser` | C1 controls encoded in UTF-8 (U+0080..U+009F) are controls in every state, as in xterm.js 6.0.0's `VT500_TRANSITION_TABLE`. ST ends an OSC (dispatched), a DCS or a SOS / PM / APC string, and is ignored elsewhere. CSI, OSC and DCS start their sequence from anywhere; SOS / PM / APC start an ignored string; every other C1 is executed and returns to ground. A 0xC2 at the end of a call is held for the next one (`partial_c1`). | vte took them as plain bytes outside the ground state, so a title or link could carry an ST, CSI or OSC that xterm.js acts on (review I3). |
| P9 | `src/lib.rs`, `advance_osc_string` | CAN and SUB abort an OSC: it is not dispatched | As xterm.js (`OSC_END` with `success` false). |
| P9 | `src/lib.rs`, `advance_partial_utf8` | returns the bytes of the first character only (`c.len_utf8() - old_bytes`; was `valid_bytes - old_bytes`) | **An upstream bug:** a character completed across two `advance` calls was printed, but every valid byte copied after it counted as used, so the next character was dropped (found by Kaava's reflow fuzz, seed 1366, at the engine's 1 KiB parse step). |
| P9 | `src/ansi.rs` | `Performer::execute` runs IND (0x84), NEL (0x85) and HTS (0x88); the OSC 0 / 2 title is not trimmed | xterm.js 6.0.0's C1 handlers; xterm.js keeps a title as sent. |
| P11 | `src/ansi.rs`, `trait Handler` | new `Handler::repeat_preceding_char(count) -> bool` (default `false`: the parser repeats its last printed char, as upstream) for `CSI b`; new `Handler::index()` (default: `linefeed`) for IND (`ESC D`, 0x84) and NEL's line feed (`ESC E`, 0x85) | xterm.js repeats only right after a print, and the whole cell; its IND keeps the wrap flag and ignores LNM, which its LF does not (alacritty_terminal P11). |
| P12 | `src/lib.rs` `Parser::ground_dispatch`, `trait Perform`; `src/ansi.rs` `trait Handler`, `Performer` | runs of printable ASCII (0x20..=0x7E) in the ground state go to the new `Perform::print_ascii(&str)` in one call (default: `print` each char), which `Performer` hands to the new `Handler::input_ascii(&str)` (default: `input` each char), keeping `preceding_char` | Throughput: alacritty_terminal P12 prints such a run without a call per char. |
| P14 | `src/lib.rs`, `advance_partial_utf8` | a character completed across two `advance` calls that is a C1 control (U+0080..U+009F) goes to `Parser::c1` (a CSI, OSC, DCS or SOS / PM / APC starts, ST is ignored, the rest is executed), as when it comes whole (P9); upstream printed it | A UTF-8 C1 CSI split between two feeds printed its two bytes and ran its parameters as text (`abÂ` then `6n`: the cursor two columns on). PTY output is cut anywhere. |
| P16 | `src/lib.rs` `advance_non_ground`; `src/ansi.rs` | a character from U+00A0 in a CSI, ESC, DCS (not its string) or SOS / PM / APC sequence ends it, back to the ground state, the character used up (xterm.js 6.0.0's parser takes it as `NON_ASCII_PRINTABLE`, an error there); in a DCS string it is data whose bytes are not taken one by one (a raw 0x9C, vte's 8-bit ST, is a byte of U+672C). New `Handler::move_down_relative` for `CSI Ps e` (VPR; default: `move_down`, as upstream) | vte took such a character's bytes one by one and stayed in the sequence, which then went on with the text after it; xterm.js's VPR has no margins. |
| P18 | `src/lib.rs` `Parser::advance`, `advance_until_terminated`, `advance_ground`; `src/ansi.rs` `Processor::new` | With `Parser::set_xterm_utf8(true)` (which `Processor::new` sets; `Parser::new` and `Processor::default` keep upstream's decoding, so the crate's own tests of the raw parser hold), the input is decoded first as xterm.js 6.0.0's `Utf8ToUtf32` decodes it, in every parser state: every byte that is not part of a valid UTF-8 character is dropped (stray continuation bytes and F8-FF; a C0 / C1 lead with its continuation; a truncated sequence, the next byte read normally; a 3-byte overlong, a surrogate; a 4-byte sequence below U+10000 or above U+10FFFF, F5-F7 leads included), and so is U+FEFF. `Utf8ToUtf32` and the standard decoding drop the same bytes (both resume at the first byte that is not a continuation), so the runs `str::from_utf8` finds valid go to the parser, the rest is skipped. A sequence cut off at the end of a call is held (`utf8_held`) and completed by the next one, so where the stream is cut changes nothing; xterm.js's own interim bug (a character cut after a 0x80 continuation byte, `E2 80 \| 94`, is lost) is not reproduced. As the parser then sees only valid UTF-8 from a character's first byte, the ground state no longer validates its text again (`from_utf8_unchecked`, `debug_assert`ed) | Upstream printed U+FFFD for invalid UTF-8 (xterm.js prints nothing), executed a lone 0x80..=0x9F byte as a C1 control (0x85 a NEL, 0x9B a CSI; xterm.js drops it), took raw bytes into OSC strings, and printed U+FEFF as a zero-width cell (the review's I5 and P18). |
| P19 | `src/lib.rs` `Parser` (OSC string) | xterm.js 6.0.0's OSC payload limit (`PAYLOAD_LIMIT`, 10 000 000, in `OscHandler.put`): the payload after the identifier's `;` is counted in UTF-16 code units (two for a character past U+FFFF), and once it is longer than the limit the OSC is dropped: its bytes are no longer kept (the buffer is freed) and its end dispatches nothing (`OSC_PAYLOAD_LIMIT`, `osc_count`). A buffer that grew past 64 KiB is freed after its sequence rather than kept (`osc_reset`). From the 16th parameter on, the last one takes the rest of the string with its `;`s (upstream dropped everything after the 16th `;`, cutting a title or URI with semicolons short); the crate's `parse_osc_max_params` test expects that tail now | Upstream held an unterminated OSC whole with `std` (64 MiB of it held 128 MiB), and a title or URI of any length went into every snapshot; xterm.js keeps none past the limit. |
| P21 | `src/ansi.rs` | New `Handler` methods, defaulting to nothing (upstream ignored the sequences): `scroll_left` / `scroll_right` for `CSI Ps SP @` / `CSI Ps SP A` (SL / SR), `insert_columns` / `delete_columns` for `CSI Ps ' }` / `CSI Ps ' ~` (DECIC / DECDC), `set_character_protection` for `CSI Ps " q` (DECSCA), `selective_clear_screen` / `selective_clear_line` for `CSI ? Ps J` / `CSI ? Ps K` (DECSED / DECSEL, with ED's and EL's modes) | xterm.js 6.0.0 implements all of them (alacritty_terminal P21). |
| P22 | `src/ansi.rs` | xterm.js 6.0.0's charsets (`common/data/Charsets.ts`, `InputHandler.selectCharset` / `setgLevel` / `selectDefaultCharset`): `StandardCharset` gains the national replacement sets (British, Dutch, Finnish, French, French Canadian, German, Italian, Norwegian / Danish, Spanish, Swedish, Swiss), with `from_designation` (the keys of `CHARSETS`), `designation` and `xterm_map` (xterm.js's tables: the first UTF-16 code unit of its string, so Dutch `[` is `i`; its DEC graphics set leaves `_`); `map` gives the national sets the same. `ESC ( ) * + - .` with any of those finals designate G0, G1, G2, G3, G1, G2 (`GLEVEL`), `ESC /` nothing; LS2 / LS3 (`ESC n` / `ESC o`) and LS2R / LS3R / LS1R (`ESC }` / `ESC \|` / `ESC ~`) invoke G2 / G3 / G1; `ESC % @` and `ESC % G` select G0 and designate the default set there | vte designated only ASCII and DEC graphics, and had no locking shift but SO / SI. |
| P27 | `src/lib.rs` `Parser`, `src/ansi.rs` `Processor` | `Parser::is_ground()` and `Processor::is_ground()`: the parser is in the ground state and holds nothing from the last call (part of a UTF-8 character, P18's held bytes, P16's bytes to skip, P9's 0xC2 that may start a C1 control), and the processor holds no synchronized update. Read only | Kaava's engine holds plain lines back unparsed from a point where the parser is at rest (`alacritty_terminal` P27): what follows is then parsed as the start of a stream would be. Pinned by `vendored_engine::p27_a_parser_is_at_rest_only_between_characters_and_sequences`. |

The crate's own tests pass with the patches (`cargo test --manifest-path
vendor/vte/0.15.0/Cargo.toml --all-features`, with a scratch `CARGO_TARGET_DIR`): none of them
covered SGR 21, 53 or 55, nor C1 controls in UTF-8. Kaava's tests of the patches are in
`crates/kaava-supervisor/tests/vendored_engine.rs` and, against `@xterm/headless`, in the
`parser_*` scenarios of `crates/kaava-supervisor/fixtures/reflow/` (`tests/reflow_fixtures.rs`).

## Updating

1. Download the new `.crate` from crates.io and check its SHA-256 against the `cksum` in the
   crates.io index entry for that version.
2. Unpack it into a new `vendor/vte/<version>/` and apply `kaava-<old>.patch` (`git apply
   --directory=vendor/vte/<version> vendor/vte/kaava-<old>.patch`, or by hand from the table).
3. Regenerate the patch (`diff -ruN <unpacked> vendor/vte/<version>`, timestamps removed), update
   this README, the version in the workspace `[patch.crates-io]`, and delete the old directory.
4. Rerun the crate's tests and `cargo test -p kaava-supervisor --test vendored_engine`.
