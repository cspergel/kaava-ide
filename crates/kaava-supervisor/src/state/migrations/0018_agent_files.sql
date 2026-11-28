-- Migration 0018, step 17: the record of each approved write of a Team Builder team's subagent
-- files (docs/plans/2026-11-26-master-controller.md, Team Builder, "Decided 2026-11-28 (the user):
-- per-individual-subagent models and effort"). Kaava writes `kaava-<slug>.md` files, and the
-- folder's `.gitignore`, into a project's `.claude/agents/kaava/` only after the user approved the
-- exact texts; this is how it knows later which files there are its own (with the marker line in
-- each), and how Undo puts back what was there before.
--
-- Plain under P1's policy, as settings and playbooks are: the files are Kaava's own text, made
-- from the team's labels, models and efforts. Only the project's last write can be undone.
CREATE TABLE agent_file_writes (
  id      INTEGER PRIMARY KEY AUTOINCREMENT,
  project TEXT NOT NULL,                     -- the project's folder, as a tab's cwd
  at      INTEGER NOT NULL,                  -- Unix ms
  undoes  INTEGER                            -- the write this one undid (NULL: none)
);
-- Each file one write changed: its bytes right before (NULL: there was none) and the SHA-256 of
-- its bytes right after (NULL: the write removed it). A file whose bytes hash to the last recorded
-- `after_sha` for its name (and that has the marker line) is Kaava's; any other is never touched.
CREATE TABLE agent_file_entries (
  write_id  INTEGER NOT NULL REFERENCES agent_file_writes(id) ON DELETE CASCADE,
  file      TEXT NOT NULL,                   -- its name in .claude/agents/kaava/, lower case
  before    BLOB,
  after_sha TEXT,
  PRIMARY KEY (write_id, file)
);
CREATE INDEX agent_file_writes_project ON agent_file_writes (project, id);
