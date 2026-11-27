-- Migration 0013, step 12: playbooks and their runs (docs/plans/2026-11-26-master-controller.md,
-- M2.2; MC19). `playbooks`: the user's saved playbooks (`kaava.playbook/1` JSON), plain, as
-- settings and binder names are, so they outlive the day keys; the built-ins are the supervisor's
-- own and never stored. `runs`: one row per run, its goal and step texts sealed (`Kind::Run`, for
-- the run's id) in `body_sealed`; `ended_at` absent while active (one per project); deleted 7 days
-- after it was last written, and by Clear all.
CREATE TABLE playbooks (
    id TEXT PRIMARY KEY,
    name TEXT NOT NULL,
    body TEXT NOT NULL,
    created INTEGER NOT NULL,
    updated INTEGER NOT NULL
);
CREATE TABLE runs (
    id TEXT PRIMARY KEY,
    n INTEGER NOT NULL,
    project TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    ended_at INTEGER,
    state TEXT NOT NULL,
    body_sealed BLOB NOT NULL
);
CREATE INDEX runs_active ON runs (ended_at);
