-- Migration 1: the schema of docs/plans/2026-11-25-phase1-persistence-recovery.md ("Schema").
-- Applied in one transaction with `PRAGMA user_version = 1` (db.rs). `auto_vacuum` is set before
-- this, at creation. Plain columns hold only paths, ids, sizes, times, geometry and settings;
-- anything copied from terminal output or typed by the user is a sealed blob (P2), whose key id is
-- in its own header (seal.rs).

-- Day keys (keys.rs): one random 256-bit key per local day, wrapped by DPAPI. A day can have a
-- second key when its first would not unwrap (P6), so `day` is not unique.
CREATE TABLE keys (
  id         INTEGER PRIMARY KEY AUTOINCREMENT, -- never reused: a deleted key's id names no other key
  day        TEXT NOT NULL,                  -- '2026-11-25', the local date
  wrapped    BLOB NOT NULL,                  -- CryptProtectData(key, entropy 'kaava-state-key-v1')
  created_at INTEGER NOT NULL                -- Unix ms
);

-- An allow-list of keys (records.rs), plus the supervisor's own `clean_shutdown`.
CREATE TABLE settings (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE TABLE projects (
  id             INTEGER PRIMARY KEY,
  path           TEXT NOT NULL UNIQUE,       -- plain (P2)
  name           TEXT,
  save_screens   INTEGER NOT NULL DEFAULT 1, -- P5's per-project default
  created_at     INTEGER NOT NULL,
  last_opened_at INTEGER
);

CREATE TABLE sessions (
  uuid              TEXT PRIMARY KEY,        -- SessionInfo.key: stable across runs
  run_id            TEXT NOT NULL,           -- the supervisor run that owned it
  project_id        INTEGER REFERENCES projects ON DELETE SET NULL,
  program           TEXT NOT NULL,           -- 'claude' | 'shell'
  cwd               TEXT,
  cols              INTEGER NOT NULL,
  rows              INTEGER NOT NULL,
  state             TEXT NOT NULL,           -- 'live' | 'exited' | 'killed' | 'lost'
  exit_code         INTEGER,
  title_sealed      BLOB,                    -- P2
  cmdline_sealed    BLOB,                    -- P2
  save_screen       INTEGER NOT NULL DEFAULT 1, -- P5
  resumed_from      TEXT,                    -- the session a Resume came from (D13)
  pid               INTEGER,                 -- the child's, for the agent link
  proc_start        INTEGER,                 -- its creation time, FILETIME ticks
  spawn_head        TEXT,                    -- git HEAD at spawn, for the brief
  spawn_branch      TEXT,
  last_saved_offset INTEGER,                 -- the stream offset of its last saved screen
  created_at        INTEGER NOT NULL,        -- Unix ms, as every time below
  ended_at          INTEGER,
  last_saved_at     INTEGER
);

-- One per session, replaced on each save. `key_id` names its key without a foreign key: expiry
-- deletes keys whatever still refers to them (crypto-shredding is never blocked), and a record
-- whose key is gone opens as unreadable.
CREATE TABLE snapshots (
  session_uuid  TEXT PRIMARY KEY REFERENCES sessions ON DELETE CASCADE,
  key_id        INTEGER NOT NULL,
  format        INTEGER NOT NULL,            -- 1: the engine's snapshot VT, zstd, AES-256-GCM
  engine        TEXT NOT NULL,               -- the supervisor version that wrote it
  width_table   INTEGER NOT NULL,            -- engine::width's table version
  cols          INTEGER NOT NULL,
  rows          INTEGER NOT NULL,
  stream_offset INTEGER NOT NULL,            -- delivered bytes at the save
  kitty_flags   INTEGER NOT NULL,            -- not in the VT stream
  alt_screen    INTEGER NOT NULL,
  raw_len       INTEGER NOT NULL,
  written_at    INTEGER NOT NULL,
  data          BLOB NOT NULL                -- nonce(12) | ciphertext | tag(16)
);

-- A history: each conversation id a tab had (a /clear, /resume or fork makes a new row).
CREATE TABLE agent_links (
  session_uuid      TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  seq               INTEGER NOT NULL,
  adapter           TEXT NOT NULL,           -- 'claude-code'
  conversation_id   TEXT NOT NULL,
  cwd               TEXT,                    -- as the agent recorded it
  source            TEXT NOT NULL,           -- 'pidfile' | 'agents_json'
  detected_at       INTEGER NOT NULL,
  transcript_path   TEXT,
  transcript_offset INTEGER,
  brief_sealed      BLOB,                    -- P2
  brief_at          INTEGER,
  PRIMARY KEY (session_uuid, seq)
);

-- One window per client ('desktop', and 'native' later).
CREATE TABLE windows (
  client     TEXT PRIMARY KEY,
  monitor    TEXT,
  x          INTEGER NOT NULL,
  y          INTEGER NOT NULL,
  width      INTEGER NOT NULL,
  height     INTEGER NOT NULL,
  dpi        INTEGER NOT NULL,            -- the monitor's DPI then (96 is 100 %)
  maximized  INTEGER NOT NULL DEFAULT 0,
  updated_at INTEGER NOT NULL
);

CREATE TABLE tabs (
  client       TEXT NOT NULL,
  position     INTEGER NOT NULL,
  session_uuid TEXT NOT NULL REFERENCES sessions ON DELETE CASCADE,
  project_id   INTEGER REFERENCES projects ON DELETE SET NULL,
  label_sealed BLOB,                         -- a user-set tab name (P2); none yet
  PRIMARY KEY (client, position)
);

-- Per client and project ('' is the global layout): the preset, the split and panel sizes, as the
-- client's own JSON.
CREATE TABLE layouts (
  client       TEXT NOT NULL,
  project_path TEXT NOT NULL DEFAULT '',
  json         TEXT NOT NULL,
  updated_at   INTEGER NOT NULL,
  PRIMARY KEY (client, project_path)
);
