-- Migration 0025, step 24: shell profiles (approved 2026-11-29; kaava_ipc::shell). A shell
-- profile's command (a program and its argument list, never one string), starting folder, icon and
-- colour, as JSON. Null: a profile that only sets variables, as before. Plain, as a profile's other
-- settings are: the user's own choice of program, typed or picked in Customize -> Profiles.
ALTER TABLE profiles ADD COLUMN shell_json TEXT;
