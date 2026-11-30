-- Migration 0027, step 26: New project's record (docs/plans/2026-11-29-new-project.md). One row for
-- each "New project…" Create the supervisor acted on: when, the folder (as made, or as asked when
-- refused), whether `git init` ran in it (the user's one exception to "Kaava never runs mutating
-- git", decided 2026-11-29: only in the new, empty folder Kaava just made), how many files were
-- copied in, and the outcome (`created`, or the refusal's word). Plain, as a binder's folders are:
-- the user's own folder names. The newest 500 are kept.
CREATE TABLE project_creates (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    path TEXT NOT NULL,
    git INTEGER NOT NULL,
    files INTEGER NOT NULL,
    outcome TEXT NOT NULL
);
