-- Migration 0011, step 10: the Remote Control link (docs/plans/2026-11-27-phone-companion.md, CP13
-- and §2.7). The last link of Remote Control's shape Claude Code drew on a session's screen, kept so
-- an ended or lost session still offers "Open in Claude". It names a conversation, so it is sealed
-- (P2, kind 9), with the session's row: Clear and expiry delete it with the title.
ALTER TABLE sessions ADD COLUMN remote_link_sealed BLOB;
