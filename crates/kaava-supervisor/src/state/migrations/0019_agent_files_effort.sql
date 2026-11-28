-- Migration 0019, step 18: an agent files write remembers the settings write made on the same
-- Approve (docs/plans/2026-11-26-master-controller.md, Team Builder, "Undo covers the lead's
-- effort"), so one Undo puts back both the files and the project's `effortLevel`, all or nothing.
-- The id is a `claude_setting_writes` row (NULL: that Approve changed no setting).
ALTER TABLE agent_file_writes ADD COLUMN setting_write INTEGER;
