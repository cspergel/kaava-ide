-- Migration 0007, step 6: project binders (docs/plans/2026-11-27-project-binders.md, §2.1; Task 1).
-- All plain under P2: ids, folder paths, names, times and flags, never terminal output or a title
-- (gate W12). A binder's name is plain too, like `projects.name` (PB6: a sealed value expires with
-- its 7-day key, and a project's name must outlive that). Never written into a repository (N6).
--
-- A binder is a project (PB1): one folder, made by itself (implicit), or named, given more folders
-- or closed by the user (explicit). The rows are the supervisor's alone (src/binders/store.rs).
CREATE TABLE binders (
  id             TEXT PRIMARY KEY,           -- a UUID v4, stable
  name           TEXT,                       -- null: the primary root's folder name
  explicit       INTEGER NOT NULL DEFAULT 0, -- PB1
  open           INTEGER NOT NULL DEFAULT 1, -- PB7
  position       INTEGER,                    -- the sidebar's order (open ones)
  created_at     INTEGER NOT NULL,           -- Unix ms
  last_opened_at INTEGER
);

-- Its folders, in order: position 0 is the primary. `path_key` is CR4's key of `path`
-- (radar/path_key.rs: absolute, `\`-separated, folded as NTFS compares), so one folder however
-- spelled belongs to one binder (PB4).
CREATE TABLE binder_roots (
  binder_id TEXT NOT NULL REFERENCES binders ON DELETE CASCADE,
  position  INTEGER NOT NULL,
  path      TEXT NOT NULL,                   -- as the user wrote it, tidied
  path_key  TEXT NOT NULL UNIQUE,
  PRIMARY KEY (binder_id, position)
);

-- PB3's rule 1: the binder a tab was opened from or moved to. Null in rows an older build wrote,
-- and after its binder is forgotten.
ALTER TABLE tabs ADD COLUMN binder_id TEXT REFERENCES binders ON DELETE SET NULL;

-- The first open after this step fills one implicit binder per project that has a tab, in the
-- tabs' order (store.rs `fill_pending`, in Rust: a root's key is CR4's, which SQL can't fold). This
-- mark asks for it, and is deleted in the fill's own transaction, so the fill runs once.
INSERT INTO settings (key, value) VALUES ('binders_fill', 'pending');
