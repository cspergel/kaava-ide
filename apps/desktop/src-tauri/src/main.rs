// A GUI app in every build: no console window opens beside it (closing one would kill Kaava).
// What it prints goes to desktop.log in the state directory instead (`redirect_stdio_to_log`).
#![windows_subsystem = "windows"]

fn main() {
    // First: a panic anywhere after this is written to desktop.log, with its place.
    kaava_desktop_lib::desktop_log::install_panic_hook();
    kaava_desktop_lib::redirect_stdio_to_log();
    kaava_desktop_lib::run()
}
