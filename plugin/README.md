# The Kaava events plugin (`claude-plugin/`)

A Claude Code plugin that tells Kaava Terminal what Claude and its agents are doing, through `kaava-hook.exe` (built from `crates/kaava-hook`), on this PC only.
Kaava never installs it: the user adds it once with `/plugin marketplace add "<folder>"` and `/plugin install kaava-events@kaava`, and removes it with `/plugin uninstall kaava-events@kaava`.
Outside a Kaava Terminal tab the forwarder exits at once and sends nothing. `bin/kaava-hook.exe` is put in by the package, not kept here.
