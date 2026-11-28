-- Migration 0017, step 16: Web Push to the installed phone app (docs/plans/2026-11-27-phone-companion.md,
-- CP8, §2.8, Task 10). Each row's secret part is wrapped by DPAPI on its own (CurrentUser, never a
-- prompt), as the key store's (0009) and the paired devices' (0015) are, with an entropy that names
-- the row (`kaava-phone-push-v1:<device id>`, `kaava-phone-vapid-v1`), so a wrapped value moved to
-- another row does not open. Not under the day keys, which expire.
-- `phone_push`: a paired device's push subscription (its endpoint, which is a capability, and its
-- keys), wrapped; since when, plain. Revoke deletes the device's row, Unpair all every row.
-- `phone_vapid`: the PC's VAPID private key, one row (Unpair all deletes it; a new one is made).
CREATE TABLE phone_push (
  device_id TEXT PRIMARY KEY,
  wrapped   BLOB NOT NULL,
  since     INTEGER NOT NULL
);
CREATE TABLE phone_vapid (
  id         INTEGER PRIMARY KEY CHECK (id = 1),
  wrapped    BLOB NOT NULL,
  created_at INTEGER NOT NULL
);
