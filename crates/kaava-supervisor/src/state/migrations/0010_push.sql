-- Migration 0010, step 9: push channels (docs/plans/2026-11-27-phone-companion.md, Part 1; the
-- review cards plan, §B4). One row per channel ('ntfy', 'webhook'), made when it is first saved;
-- no row is a channel that is off. Plain under P1's policy, as settings are: the switch, the
-- content level, ntfy's server URL and topic (shown to the user to subscribe), the webhook's host
-- (shown), the secret header's name. Every secret is a key store id, never a value: ntfy's access
-- token and the webhook's secret header value (`key_id`), and the webhook's whole URL (`url_id`:
-- Slack's and Discord's carry their secret in the path). A channel's last status is not kept: no
-- queue survives a relaunch (B2.7).
CREATE TABLE push_channels (
  kind       TEXT PRIMARY KEY,                 -- 'ntfy' | 'webhook'
  on_        INTEGER NOT NULL DEFAULT 0,
  level      TEXT NOT NULL DEFAULT 'minimal',  -- 'minimal' | 'summary' | 'detailed'
  url        TEXT NOT NULL DEFAULT '',         -- ntfy: the server URL; webhook: its host only
  topic      TEXT,                             -- ntfy: made at random
  header     TEXT,                             -- webhook: the secret header's name
  key_id     INTEGER,
  url_id     INTEGER,
  quiet_from INTEGER,                          -- quiet hours, local minutes from midnight [from, to)
  quiet_to   INTEGER,
  updated_at INTEGER NOT NULL                  -- Unix ms
);
