-- Migration 0016, step 15: "Undo last change" for the approved writes to a project's
-- `.claude/settings.local.json` (docs/plans/2026-11-27-agent-adapters-and-profiles.md, "Decided
-- 2026-11-27 (the user): model and effort, easy to change"). A write's record now keeps what its
-- undo needs: the file's bytes right before and right after it, and whether it created the file.
--
-- The bytes are the user's own settings file (an `env` block may hold a key), so each copy is
-- wrapped by DPAPI on its own (CurrentUser, never a prompt), as the key store's values are (0009),
-- with an entropy that names the row and the side (`kaava-setting-file-v1:<id>:before`), so a
-- copy moved to another row does not open. Not under the day keys, which expire. Only the last
-- write to a file can be undone, so a newer write clears the older rows' copies.
ALTER TABLE claude_setting_writes ADD COLUMN before_wrapped BLOB;  -- the bytes before (NULL: no file then, or not kept)
ALTER TABLE claude_setting_writes ADD COLUMN after_wrapped BLOB;   -- the bytes after (NULL: the file was deleted, or not kept)
ALTER TABLE claude_setting_writes ADD COLUMN created INTEGER;      -- 1: this write created the file; 0: it was there; NULL: recorded before step 15
ALTER TABLE claude_setting_writes ADD COLUMN undoes INTEGER;       -- the write this one undid (NULL: none)
