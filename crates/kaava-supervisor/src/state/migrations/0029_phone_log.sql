-- Migration 0029, step 28: what phones did (Kaava Remote; phone_log.rs). Times and counts plain; the
-- act, the phone's name and the tab's sealed (`Kind::PhoneLog`, for the entry's id). Never what was
-- typed. The latest 300; one 90 days old goes at the daily pass; Clear all deletes them.
CREATE TABLE phone_log (
    id INTEGER PRIMARY KEY,
    at INTEGER NOT NULL,
    last INTEGER NOT NULL,
    count INTEGER NOT NULL,
    body_sealed BLOB NOT NULL
);
