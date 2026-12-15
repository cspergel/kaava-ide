-- Migration 0028, step 27: missions (kaava-native's docs/PLAN-next-stretch.md, Step 2). One row
-- per mission the book holds (the latest 200): its times and counts plain, its title and branch
-- sealed (`Kind::Mission`, for the mission's id) in `body_sealed`. No prompt text is ever kept.
-- A mission merged away is deleted; one idle for 90 days goes at the daily pass; Clear all
-- deletes them.
CREATE TABLE missions (
    id INTEGER PRIMARY KEY,
    title_from TEXT NOT NULL,
    started_at INTEGER NOT NULL,
    last_at INTEGER NOT NULL,
    turns INTEGER NOT NULL,
    agents INTEGER NOT NULL,
    body_sealed BLOB NOT NULL
);
CREATE INDEX missions_last ON missions (last_at);
