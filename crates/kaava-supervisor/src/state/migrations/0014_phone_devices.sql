-- Migration 0014, step 13: the phone companion's keys and paired devices
-- (docs/plans/2026-11-27-phone-companion.md, §2.2, Task 6; PH12). Each row's secret part is
-- wrapped by DPAPI on its own (CurrentUser, never a prompt), as the key store's (0009) are, with
-- an entropy that names the row (`kaava-phone-key-v1:<suite>`, `kaava-phone-device-v1:<id>`), so
-- a wrapped value moved to another row does not open. Not under the day keys, which expire.
-- `phone_keys`: the PC's static private keys, one per suite (Unpair all deletes them and new ones
-- are made). `phone_devices`: the device's name, suite and public key, wrapped; when it paired and
-- last connected, plain (times only).
CREATE TABLE phone_keys (
  suite      TEXT PRIMARY KEY,
  wrapped    BLOB NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE TABLE phone_devices (
  id        TEXT PRIMARY KEY,
  wrapped   BLOB NOT NULL,
  paired_at INTEGER NOT NULL,
  last_seen INTEGER
);
