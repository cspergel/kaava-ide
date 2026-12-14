# The H14 recorder (`hook-recorder/`)

A separate, opt-in Claude Code plugin that writes each hook event's JSON into a folder you name in `KAAVA_HOOK_RECORD_DIR`. It is for one short session in a scratch Claude folder, to settle the open details of M8 (kaava-native `docs/M8-signal.md`, C1 to C9). It sends nothing anywhere, writes only into that folder, and is not the Kaava events plugin (Kaava never ships or installs it).
Build its exe with `cargo build --release -p kaava-hook-record` and copy `target/release/kaava-hook-record.exe` into `kaava-hook-recorder/bin/`. The steps are in kaava-native's `docs/user-guide-m7d.md`, under H14. `redact.py` makes the files safe to share.
