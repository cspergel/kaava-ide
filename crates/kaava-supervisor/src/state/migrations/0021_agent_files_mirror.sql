-- Migration 0021, step 20: an agent files write made in a Chief of Staff lead's own worktree on the
-- same Approve as the project's (docs/plans/2026-11-28-chief-of-staff-teams.md, "E2E fixes,
-- 2026-11-28", B3). The worktree's write is a row of its own, under the worktree's folder as its
-- `project`, and names the project's write it went with, so the same Undo puts both back, all or
-- nothing. Plain: a write's id. NULL: a write of a project's own (every write before this one).
ALTER TABLE agent_file_writes ADD COLUMN mirror_of INTEGER;
