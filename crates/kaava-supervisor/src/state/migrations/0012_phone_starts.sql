-- Migration 0012, step 11: starts from the phone (docs/plans/2026-11-27-phone-companion.md,
-- "Decided 2026-11-27: start from phone"). One row for each start or Resume from a phone that passed
-- the setting, the device, the ids and the rate limit: when, which device (its id and the name the
-- user gave it at pairing, plain as a binder's name is), what (`start`, `start_isolated`, `resume`),
-- the binder or the ended tab, the new tab's key, and whether its process started. The newest 500
-- are kept. A restored tab's "Started from phone (device)" comes from here.
CREATE TABLE phone_starts (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    kind TEXT NOT NULL,
    device_id TEXT NOT NULL,
    device_name TEXT NOT NULL,
    binder_id TEXT,
    from_uuid TEXT,
    session_uuid TEXT,
    outcome TEXT NOT NULL
);
CREATE INDEX phone_starts_session ON phone_starts (session_uuid);
