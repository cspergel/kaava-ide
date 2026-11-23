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

**Modified files (Apache-2.0 §4(b)):** Kaava modified `src/ansi.rs` (2026-11-23). Each changed
place carries a `Kaava P<n>` comment. The full diff against the published crate is
[`kaava-0.15.0.patch`](kaava-0.15.0.patch).

## Patches

| # | Where | What | Why |
|---|---|---|---|
| P5 | `src/ansi.rs`, `impl Default for SyncState` | `Vec::new()` instead of `Vec::with_capacity(SYNC_BUFFER_SIZE)` | Every `Processor` held 2 MiB up front for synchronized updates (`?2026`). Kaava's engine never holds an update (its `Timeout` is never pending), so the buffer is never used; it now grows only if it is. |
| P6 | `src/ansi.rs`, `enum Attr` | new `Attr::Overline` and `Attr::CancelOverline` | xterm.js draws SGR 53 / 55 (overline); the engine must keep them for its snapshots (`alacritty_terminal` P6). |
| P6 | `src/ansi.rs`, `attrs_from_sgr_parameters` | `[21]` → `Attr::DoubleUnderline` (was `Attr::CancelBold`); `[53]` → `Attr::Overline`, `[55]` → `Attr::CancelOverline` | xterm.js reads SGR 21 as a double underline (as ECMA-48 does); the engine's state must be xterm.js's. `Attr::CancelBold` is kept, unused, so the enum only grows. |

The crate's own tests pass with the patches (`cargo test --manifest-path
vendor/vte/0.15.0/Cargo.toml --all-features`, with a scratch `CARGO_TARGET_DIR`): none of them
covered SGR 21, 53 or 55. Kaava's tests of the patches are in
`crates/kaava-supervisor/tests/vendored_engine.rs`.

## Updating

1. Download the new `.crate` from crates.io and check its SHA-256 against the `cksum` in the
   crates.io index entry for that version.
2. Unpack it into a new `vendor/vte/<version>/` and apply `kaava-<old>.patch` (`git apply
   --directory=vendor/vte/<version> vendor/vte/kaava-<old>.patch`, or by hand from the table).
3. Regenerate the patch (`diff -ruN <unpacked> vendor/vte/<version>`, timestamps removed), update
   this README, the version in the workspace `[patch.crates-io]`, and delete the old directory.
4. Rerun the crate's tests and `cargo test -p kaava-supervisor --test vendored_engine`.
