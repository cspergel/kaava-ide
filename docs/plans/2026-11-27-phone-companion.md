# The phone companion: design plan

> **Licence update (2026-12-08):** the whole kaava-ide repository, including the bridge, the PWA and the relay, is MIT-licensed (see `LICENSE`). Earlier drafts of this plan said GPLv3.

> **For Claude:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task by task. The free part (Tasks 1–12) is planned to task level. The Pro part (Tasks R1–R6) is planned to task level too, but waits for the user's Pro decision (question 1).

**Goal:** the whole workspace on the user's phone. One screen shows every project and session (Needs you, Done, Working), the review cards (read them, Approve), the collisions, the quota meter and read-only Peek frames of any tab. The phone can take a few actions, each a visible tap that you confirm:
- Approve;
- Interrupt;
- Hold;
- compose a message;
- **Open in Claude**, which takes you to that session's own Remote Control on claude.ai or in the Claude app.

It is the planned Pro feature, but only its hosted relay is paid. Everything else is free and local.

**What the companion is not.** Claude Code's Remote Control already answers *one* session from the phone: its prompts, its permission dialogs, its replies. Kaava does not rebuild that (the user, 2026-11-24 and again 2026-11-26). The companion shows the workspace and taps through to Remote Control for the session you want to answer. The user also noticed that when a local session under Remote Control is lost, claude.ai still shows where it left off and can usually pick it back up. So "Open in Claude" stays useful after Kaava's tab has gone (CP13).

**The agreed order** (the review plan's Part B):
1. **The Windows notification.** Built (the review plan's Task 9).
2. **Push through ntfy or a webhook,** opt-in, Minimal content by default (§B4). This plan's Tasks 1–3.
3. **The companion app:** a phone web app paired by QR, end-to-end encrypted, with a hosted relay as the paid part (§B5). Tasks 0 and 4–12 are its free part, and Tasks R1–R6 the relay. §B5's sketch said answering from the phone was out of scope. This plan keeps that for permission dialogs (Remote Control's job) and adds the five confirmed actions the user asked for, each through an existing supervisor path.

The documents this builds on:
- `docs/plans/2026-11-27-review-cards-timeline.md` ("the review plan"):
  - Part B: §B1 (Remote Control and what it leaves out), §B2 (the principles: off by default, the preview, the content levels, coalescing, secrets in the key store, the one egress module, never through the user's subscription), §B4 (ntfy and the webhook), §B5 (the hosted sketch: a QR-paired PWA, Web Push's own encryption), §B6 (gates N1–N5);
  - Task 5 (Approve: Kaava's own mark, no git), Task 9 (the Windows notification and its Minimal words, `osNotify.ts`).
- `docs/plans/2026-11-26-master-controller.md` ("the controller plan"):
  - MC1–MC3 (the composer types only a bracketed paste of the visible text, only when it's safe, and holds a Working recipient's message until its turn ends);
  - MC5 and M1.2 (receipts from the transcript: Sent, Delivered, Started, "not seen");
  - MC6 (who can be a recipient);
  - M1.1's `type_checked` primitive.
- `docs/plans/2026-11-27-collision-radar.md` ("the radar plan"): the collisions (`FEATURE_COLLISIONS`), Interrupt and Hold (`FEATURE_INTERRUPT`, Task 6), CR6 (nothing automatic).
- `docs/plans/2026-11-27-quota-forecaster.md`: the `usage` messages and their honest labels ("from Claude Code", "est.").
- `docs/plans/2026-11-26-agent-spy-status-bar.md` ("the Spy plan"): Peek (Task 6; `FEATURE_PEEK`, `PeekScreen`, at most 4 a second and 4 per connection).
- `crates/kaava-ipc/src/messages.rs`: every message the bridge reuses (§2.9).
- `apps/desktop/src/state/status.ts`: the status model, pure TypeScript. The phone runs the same file.
- `docs/research/2026-11-24-claude-terminal-signals.md` §2: Claude Code draws the Remote Control link on screen as an **OSC 8 hyperlink** (seen with the user's `remoteControlAtStartup`). The headless engine keeps hyperlinks (`engine/cold.rs`, `engine/snapshot.rs`).
- `docs/research/2026-11-25-persistence-privacy.md` (**P**): P1–P7, sealing.
- The user's notes: open source and Pro (MIT app; the paid part is a hosted service; never resell or proxy model access), Windows first, speed and parity as gates, estimates in agent hours, the plugin-cost warning before any real-Claude test.

**The hard rules** (the user's, and the plans above):
- **Never through the user's subscriptions.** The companion carries Kaava's own messages only. It never carries, proxies or resells model access: no Claude API traffic, no Remote Control traffic. "Open in Claude" opens claude.ai's own link in the phone's own browser or app.
- **Kaava never runs a mutating git command** (RS N16, S1), with one exception the user decided on 2026-11-29: `git init`, on the user's click at the PC, only in the new, empty folder New project just made (docs/plans/2026-11-29-new-project.md). The phone has no git actions at all: the bridge refuses `project_create`.
- **Kaava types into a terminal only under MC2,** only text the user saw. From the phone, that means only Compose (the composer's checks) and Interrupt (Esc, the radar's Working-only check).
- **Kaava never turns Remote Control on** (the review plan's question 12): no `--remote-control`, no `/remote-control` typed.
- **Off means off:** no process, no listener, no thread, no timer, no outside connection (gate PH1, which extends N1 and N5).
- **No telemetry.** Kaava collects nothing about how you use it, and neither does the relay.
- **Honest only:** the phone says what it knows and as of when ("as of 14:02, PC unreachable"), never a guess.

---

## 0. What Orca does, and what Kaava takes or changes

Orca (stablyai/orca, MIT) has a mobile companion in beta. These notes come from its public docs, all accessed 2026-11-26: `orca.dev/docs/mobile`, `/ways-to-run`, `/remote-servers`, `/notifications` and `/telemetry`.

| Orca | Kaava | Why |
|---|---|---|
| Pairing by a one-time code or QR. It gives a **separate, revocable token per device**, and revoking one "disconnects active clients using them". An unused code expires (the docs say both "10 minutes" and "a few minutes") | **Taken:** QR or a one-time code, one grant per device, and Revoke drops a live connection. **Changed:** the grant is the device's own public key, not a bearer token. Pairing is a key exchange with a short authentication string (CP5). The code lasts 2 minutes and works once | a token can be copied; a key in the phone's non-extractable store can't. The SAS catches a photographed QR |
| **Orca Relay** (needs a sign-in) or **direct LAN/Tailscale**. Remote servers: "keep the server and client on a private network path you control, such as the same Tailscale tailnet"; don't expose the port | **Taken:** Tailscale as the recommended free path; nothing exposed publicly. **Changed:** the bridge listens on 127.0.0.1 only, and Tailscale Serve brings the tailnet to it. Plain LAN waits for a native app (CP6). The relay sign-in is on the PC only; the phone gets its relay credential from the PC | a browser can't run a secure web app from a bare LAN address (§2.4) |
| **Encryption: the method is not stated** on any of the five pages | **Changed:** end to end, Noise with X25519. The relay and the push services see ciphertext and timing only (CP4) | the relay must not be able to read anything, so the claim has to be one a test can check |
| **Push** when an agent finishes, needs input, or rings the bell. Phone push is set per server. The payload's content isn't documented | **Taken:** the push settings live on the PC, per channel. **Changed:** Web Push goes straight from the PC, encrypted to the phone (RFC 8291), with Minimal content by default (CP8) | the lock screen shows it, and Apple and Google carry it |
| **The phone can:** reply and type free text, answer tool approvals under "Needs you", use the terminal (a key row, a Live mode that sends each key), stage, commit and resolve conflicts, start agents and workspaces, switch accounts | **Changed: read-mostly.** Five actions, each a confirmed tap through an existing supervisor message and its checks. Answering a dialog is Remote Control's job. No terminal input, no git, no spawning (CP1–CP3) | MC2 forbids keys into a permission dialog; Kaava never runs mutating git (N16); one wrong tap on a phone is easy |
| **Chat sends queue on the phone while offline** and "send in order when it reconnects". Drafts survive a restart | **Taken:** drafts survive. **Changed:** nothing that acts is queued. A send needs a live connection and fresh state (CP7) | a message typed into a session that has moved on can land in the wrong place |
| The server must stay awake; closing the desktop drops a direct session | **Taken, said out loud:** "PC asleep since 14:02" (the bridge's own last word before sleep) or "PC unreachable since 14:02" (CP7) | honest state |
| Mobile blocks a host "when either side is too old" | **Taken:** a version in the channel's first message, and a clear "update the PC" or "reload the app" | |
| **Telemetry is opt-out,** sent to PostHog Cloud (US); "Accounts, mobile/Relay, push notifications … have their own data flows" | **Changed: none.** No telemetry in the app, the bridge, the PWA or the relay (CP10) | the user's rule |
| Native iOS and Android apps | **Changed:** a PWA first, served by the user's own PC; native later, maybe (CP11) | no App Store review, no second codebase, the same pure modules as the desktop |

---

## 1. Decisions (provisional; each is a question at the end)

- **CP1. The workspace view, not a second Remote Control.** The phone shows the whole workspace and taps through to the session's own Remote Control to answer it. It never answers a permission dialog, never sends keys, has no terminal input and no key row.
- **CP2. Read-mostly, and every action is a confirmed tap.** There are five actions (§2.6). Each is a button, then a sheet that names exactly what will happen, then the sheet's own named button. Each maps onto an existing supervisor message and passes the same checks as on the PC. The supervisor checks them again for the bridge's role (CP9).
- **CP3. No git, no spawn, no close.** The phone can't run git, start or close a tab, resume or isolate. Those stay on the PC, where the preview and the checks live. **Changed 2026-11-27:** two starts are allowed, behind their own setting, off by default: a new `claude` in a project and Phase 1's Resume (see "Decided 2026-11-27: start from phone" at the end). Closing, isolating a running tab and git stay on the PC.
- **CP4. End-to-end encryption that the relay can't read.** The phone and the PC speak [Noise](https://noiseprotocol.org/noise.html) (rev. 34, 2018-07-11): `Noise_XXpsk3_25519_AESGCM_SHA256` to pair, then `Noise_IK_25519_AESGCM_SHA256` for each connection.
  - X25519, AES-GCM and SHA-256 are all in the browser's WebCrypto, so the phone needs no crypto library of its own.
  - On the PC, the `snow` crate (Apache-2.0 or MIT; a new crate, question 13).
  - Each connection has fresh ephemeral keys (forward secrecy). Frames are padded to size buckets. Anything that fails to decrypt closes the connection.
  - The relay and the push services see only ciphertext, sizes (in buckets) and timing.
- **CP5. Pairing by QR, with a key exchange and a short authentication string.** The PC shows a QR (or a 10-character code to type). It holds a one-time secret, good for 2 minutes and one use. The phone makes its own key pair, which never leaves it. The handshake proves both sides know the secret. Then both screens show the same 6 digits, and you confirm on the PC: "Pair 'Phone' (Safari, iOS)? Code 482 917 is on your phone too." A device is revoked from the PC's device list, and Revoke drops a live connection at once.
- **CP6. Three transports, in this order:**
  - **Tailscale** (free, recommended). The bridge listens on 127.0.0.1 only. Tailscale Serve (the user's own Tailscale) brings `https://<pc>.<tailnet>.ts.net` to it with a real certificate, and the bridge serves the PWA there too. On the same Wi-Fi, Tailscale goes direct over the LAN.
  - **The relay** (Pro). The PC and the phone each connect out to it, and it forwards ciphertext between them.
  - **Plain LAN without Tailscale**, only in a native app (deferred). A web app at `http://192.168.x.y` isn't a secure context, so it gets no WebCrypto, no service worker and no install. Its code could be swapped by anyone on the Wi-Fi.
- **CP7. When the PC sleeps or can't be reached, say so, and queue nothing that acts.**
  - The phone shows the last known workspace greyed, "as of 14:02", with "PC asleep" (the bridge's last message before sleep) or "PC unreachable" (no last word: off, asleep or offline).
  - Every action is disabled. A draft message stays a draft on the phone and is not sent on reconnect.
  - After a reconnect, actions come back only once fresh state has arrived, and each action carries what it was based on (§2.6), so the PC refuses a stale one.
- **CP8. Push straight from the PC, Minimal by default.**
  - Web Push ([RFC 8030](https://www.rfc-editor.org/rfc/rfc8030)) with the payload encrypted to the phone's subscription keys ([RFC 8291](https://www.rfc-editor.org/rfc/rfc8291)) and signed with the PC's own VAPID key ([RFC 8292](https://www.rfc-editor.org/rfc/rfc8292)). The bridge POSTs to the phone's push service (Apple's, Google's or Mozilla's) and needs no Kaava server, on the free path too.
  - The words are §B2's Minimal ("App · S02 Done", "S03 needs you"), the same function as `osNotify.ts`. Summary and Detailed are opt-in, as in §B2.3. The triggers, coalescing and quiet hours are §B2.4–B2.5.
  - ntfy and the webhook (Tasks 1–2) stay for people who don't use the PWA.
- **CP9. The PC side is a separate process, `kaava-bridge.exe`.** The supervisor starts it only while **Phone** is on in Customize, and stops it when that's turned off. It connects to the supervisor like any client, but says `role: "bridge"` in its `hello`. The supervisor then accepts only the allow-list of §2.9 on that connection, so the subset is enforced in the supervisor, not just trusted to the bridge. All the companion's network code lives in the bridge's crate, so the supervisor's own egress stays `notify/egress.rs` (§B2.8).
- **CP10. No telemetry, and a relay that keeps almost nothing.**
  - The relay stores the account, each PC's and device's routing credential, and a monthly byte and connection count per account for billing and abuse limits.
  - It keeps no content (it has none to read), no names and no IP addresses beyond a live connection, except for 24 hours for abuse (question 12).
  - Neither the app nor the PWA phones home for any other reason.
- **CP11. A PWA first, native later, maybe.** The phone app is a small Preact web app (§2.10). It reuses the desktop's pure modules (`state/status.ts`, `state/collisions.ts`, the Peek renderer and the review card's model), so a session is "Needs you" on the phone exactly when it is on the PC. A native app is a later step if the PWA falls short: iOS push, LAN without Tailscale, or keys in the Secure Enclave.
- **CP12. The live view shows what the PC shows; push and storage show less.**
  - Over the channel, the phone is the user's own device. It sees the review card as the PC does (Asked, Changes, Checks, Risks), the titles, and Peek's frames.
  - Push carries Minimal words.
  - The phone stores only the last workspace summary at Minimal level (project and chip names, states, times), so it can show something while the PC sleeps. It never stores Peek frames, reviews, titles or prompts. Unpair erases it.
- **CP13. "Open in Claude" uses the session's own Remote Control link.**
  - The supervisor's headless engine sees each OSC 8 hyperlink as it is drawn. A link that matches Remote Control's shape (strictly: `https`, host `claude.ai`, a `/code/` path; the exact shape is confirmed by H-P1) is kept for that session and sent as `remote_link`.
  - The link is kept sealed with the session's rows (P2), so an ended or lost session still offers it: the user's observation that claude.ai keeps the conversation.
  - A session with no link says "Remote Control isn't on for this session. Turn it on in Claude (`/remote-control`) on the PC." Kaava doesn't turn it on (the hard rule).
- **CP14. Open source plus Pro.** The app, the bridge and the PWA are MIT and complete without the relay. The hosted relay is the paid part. The relay's code is published under the same license and can be self-hosted (question 2).

## 2. Design

### 2.1 The pieces

```
 PC (Windows)                                              Phone
 ┌──────────────────────────────┐                         ┌─────────────────────────┐
 │ kaava-supervisor             │                         │ Kaava PWA (home screen) │
 │  sessions, engine, review,   │                         │  status.ts, collisions, │
 │  radar, usage, compose       │                         │  Peek renderer, cards   │
 │        ▲ ws 127.0.0.1        │                         │  WebCrypto: Noise IK    │
 │        │ hello role=bridge   │                         │  service worker: push   │
 │        │ (allow-list, §2.9)  │                         └──────────▲──────────────┘
 │ kaava-bridge (only when on)  │                                    │
 │  Noise IK, devices, push,    │  ── Tailscale Serve (HTTPS) ───────┤  free
 │  coalescing, PWA files       │  ── relay (WSS, ciphertext) ───────┤  Pro
 │  listens on 127.0.0.1 only   │  ── Web Push (RFC 8291) ── push ───┘  free
 └──────────────────────────────┘        service (Apple/Google/Mozilla)
```

### 2.2 Pairing

1. **On the PC:** Customize → **Phone** → **Pair a phone**. This needs a transport that works: Tailscale Serve answering, or the relay signed in. The PC shows:
   - the QR, which encodes `https://<origin>/#pair=v1.<secret, 16 bytes, base64url>.<transport hint>`;
   - the same secret as a 10-character code (50 bits) for typing;
   - "Expires in 2:00".

   The secret is in the URL **fragment**, which a browser never sends to the server, so neither the Tailscale host nor the relay's static host ever sees it.
2. **On the phone:** the camera opens the URL, and the PWA loads from the PC (Tailscale) or from the static origin (relay). On iOS, the page first asks you to add it to the Home Screen, because Web Push works only there. Whether pairing done in Safari carries over to the installed app is Task 0's question; if it doesn't, you scan again inside the installed app, using its own camera view or the typed code.
3. **The handshake:** `Noise_XXpsk3`, with the secret (through HKDF) as the pre-shared key.
   - Both static keys are exchanged, and both sides are authenticated by knowing the secret.
   - A passive eavesdropper can't try codes offline (the keys come from Diffie-Hellman). An active one gets one guess per try.
   - The PC allows **5 tries per code**, then the code is void.
   - The phone's static key is a **non-extractable** WebCrypto key in IndexedDB (X25519; P-256 as the fallback if Task 0 finds a browser without it).
4. **The SAS:** 6 digits from the handshake hash (`HKDF(h, "kaava-sas-v1")`), shown on both screens. The PC shows the device's name (which the phone suggests from its browser and OS, and you can edit), the time and the code, with **Pair** and **Cancel**. Nothing is shown to the phone and no device is saved until **Pair**.
5. **Saved:** the device list gets one row, `{ id, name, static_pub, paired_at, last_seen, transport, push? }`. It is kept in the DPAPI key store (§B2.6), as is the PC's own static key and its VAPID key. The secret is erased.
6. **Revoke:** Customize → Phone lists each device with its last connection. **Revoke** removes the row, closes a live connection within 1 s, deletes that device's push subscription, and, on the relay, revokes its routing credential. **Unpair all** also makes a new PC key, so every QR made before it is void.

### 2.3 The channel

- **Each connection** is `Noise_IK`, because the phone already knows the PC's static key. The PC accepts only statics in its device list. A revoked key's handshake is refused.
- **The first message carries no action.** IK's first message can be replayed, so the PC acts on nothing until the handshake is complete, and every action needs the live session's transport keys.
- **Frames:**
  - a Noise transport message (≤ 65 535 bytes), with a one-byte header (more or last) for larger messages;
  - padded to 256 B, 1 KiB, 4 KiB, 16 KiB or 64 KiB;
  - nonces are Noise's counters, so a replayed, reordered or dropped frame fails to decrypt and closes the connection.
- **Inside,** JSON:
  - `hello_phone { v, app_version }` → `welcome_phone { v, pc_name, features, transport, pc: awake }`;
  - then the subset of `ClientMsg` and `ServerMsg` as they are (§2.9), plus the companion's own few messages (§4.2).
  - Unknown major version: "Update Kaava on the PC" or "Reload the app", and nothing more.
- **Keepalive:** a ping every 25 s while the app is in the foreground (NATs and the relay need it). None while it's in the background: the phone closes the connection after 30 s in the background, and push takes over.

### 2.4 Transports

| | **Tailscale** (free, recommended) | **Relay** (Pro) | **Plain LAN** (deferred: native app) |
|---|---|---|---|
| Where the PWA comes from | the bridge, through Tailscale Serve: the user's own PC | a static host separate from the relay, with each release's hashes published | n/a |
| How the phone reaches the PC | the tailnet (direct over the LAN when both are home) | both connect out to the relay over WSS | a socket to the LAN address |
| What the middle sees | Tailscale's WireGuard; Tailscale's coordination server sees which devices exist, not traffic | ciphertext, bucketed sizes, timing, IP addresses, the account and the routing ids | n/a |
| Needs | Tailscale on the PC and the phone; MagicDNS and HTTPS certificates enabled in the tailnet; one `tailscale serve` command | a Kaava account on the PC | a native app |
| Push | Web Push from the PC (needs internet on both sides, not the tailnet) | the same | the same |

- **Tailscale Serve.** The bridge never binds anything but 127.0.0.1, and Kaava never changes the user's Tailscale setup by itself. Customize → Phone shows the one `tailscale serve` command that points HTTPS at the bridge's loopback port, with **Copy**. Kaava runs it only if the user clicks **Run it for me** (question 3), and only then. Afterwards Kaava checks that Serve answers, read-only (`tailscale serve status --json`).
- **The certificate is public.** Tailscale's HTTPS page (accessed 2026-11-26) says every certificate is recorded in the public Certificate Transparency logs, including machine names, and warns "Do not enable the HTTPS feature if any of your machine names contain sensitive information". The pairing sheet repeats that.
- **Why plain LAN waits.** A page from `http://192.168.x.y` isn't a secure context. `SubtleCrypto.deriveKey` is "available only in secure contexts" (MDN, accessed 2026-11-26), and so are service workers and install. A self-signed certificate means a warning page, and service workers refuse to register behind one. Worse, anyone on the same Wi-Fi could serve the page a changed script that reads the device key. With Tailscale the phone still goes direct over the LAN, with a real certificate.
- **The relay** (§2.11) forwards frames between a PC's routing id and its devices' ids. It can drop, delay, reorder or change frames. Each of those closes the connection (gate PH5), and none of them reveals content.
- **The PC asleep.** The bridge registers for Windows' suspend and resume notices (`RegisterSuspendResumeNotification`; no timer). On suspend it sends `pc { asleep, at }` to every connected phone and closes. On resume it reopens its listener or relay connection, and phones reconnect. With no last word, the phone says "PC unreachable since 14:02". On the relay, the PC's routing id going offline is a fact the relay already has, and it tells the phone. Kaava never wakes the PC (deferred).

### 2.5 What the phone sees

```
┌ Kaava · Desk ─────────────── ● Tailscale ┐   ┌ ‹ App · S02 Lint ─────────── Done ┐
│ Needs you (1)                            │   │ Asked  "Fix the lint errors in…"   │
│  App · S03 Tests   needs you · 3 min     │   │ Changes 5 files  +42 −17           │
│        [Open in Claude]                  │   │ Checks  Tests 877 passed (14:04)   │
│ Done (1)                                 │   │ Risks   1: also edited by S03      │
│  App · S02 Lint    done 14:05 · review   │   │ ┌ Peek ───────────────────────┐   │
│ Working (3)                              │   │ │ (read-only frame, 2 a sec)  │   │
│  App · S01 Lead    working · 12 min      │   │ └─────────────────────────────┘   │
│  Site · S01        working · 2 min       │   │ [Approve] [Message] [Open in Claude]│
│  Site · S04 shell  (shell)  [Peek]       │   │ Interrupt · Hold  (when Working)   │
│ Collisions (1)  App: S02 and S03, 3 files│   └────────────────────────────────────┘
│ Quota 5 h: 62% (from Claude Code) · 16:40│
└──────────────────────────────────────────┘
```

- **The workspace** is grouped Needs you, Done, Working, then the rest, per project, with the same chips and words as the PC. The groups and states come from `status.ts`, fed with the same messages the desktop gets. Chip numbers and project names come from the desktop's saved tabs (`load_state { client: "desktop" }`, read-only), so the phone's S02 is the PC's S02. A test holds this (PH8).
- **A session** shows its state, its title, its review card if Done or ended (`review_open`, read only, with Approve), its collisions, its receipts, and **Peek**. Peek uses `peek_start` at 2 frames a second by default (4 at most) and stops when the view closes or the app goes to the background. One Peek at a time from a phone. Shell tabs show Peek only, and are never recipients.
- **Collisions** use the radar's banner words (`state/collisionWords.ts`), read-only. Interrupt and Hold are offered as on the PC. **Not now** stays on the PC in this version (question 14).
- **The quota meter** shows the forecaster's figures with their own labels ("from Claude Code", "est.").
- **Not shown:** the Build Map's board, the timeline, Strategy Studio, settings. They are deferred (§9). **Changed 2026-11-27 (Task 8, lane `phone-views`):** the Build Map's *summary* is shown, read-only: per project with a plan, the phase now and its tasks done, and the tasks that need you, work or failed, with their owners' tabs.

### 2.6 Actions

Every action takes two taps (the button, then the sheet's named button). It needs a live connection and state no older than the last update. It carries `based_on`, which the PC checks against now. And it is answered by the existing reply message, which the phone shows.

| Action | The sheet says | Supervisor message (existing) | Checks (the same as the PC, plus) |
|---|---|---|---|
| **Approve** | "Approve S02's work? Covers its work up to 14:05 · 5 files · Tests 877 passed · 1 risk. Kaava's own mark: nothing is committed, merged or pushed." | `review_approve { session_id, seen_to }` → `reviewed` | the review plan's Task 5. **Plus `seen_to`** (additive, §4.1): the `to_at` of the review the phone showed. If the transcript has grown since, it's refused as `stale` ("S02 did more since you looked") |
| **Interrupt** | "Interrupt S03? Esc stops its current turn." | `interrupt { session_id }` → `interrupted` or `interrupt_refused` | the radar's X8: a settled, Working, linked Claude tab only, checked under the session lock |
| **Hold** / **Release** | "Hold S03? Kaava won't type more messages to it. Its current turn continues." | `set_hold { session_id, on }` → `SessionInfo.held` | the radar's Task 6 |
| **Message** | the exact text, the recipient, and "S02 is working: Kaava will type it when its turn ends" | `compose { id, to: [one], text, hold: true }` → `receipt`s; `cancel_held` | MC2 and MC3 unchanged (a draft at the PC, Needs you, a shell or Watch only: refused and named). **Plus, from the bridge role:** one recipient; `hold` always true (no Send now); no text starting with `/`, `!` or `#` (question 8) |
| **Open in Claude** | none: it opens a link, not an action on the PC | `remote_link { session_id, url }` (new, §4.1) | the link must match CP13's pattern; the phone opens it with the OS, so the Claude app may take it |

- **Nothing that acts is queued** (CP7). If the connection drops between the tap and the reply, the phone says "Not sent: the PC didn't answer. Check S02 before trying again", and it never retries by itself.
- **No action is automatic,** on the phone or because of it (the radar's CR6).
- **Receipts** come from the transcript (MC5): "Sent · Delivered · Started", or "not seen in the transcript".

### 2.7 Open in Claude, and the lost session

- The engine sees OSC 8 links as they are drawn. A small watcher in the supervisor (`remote_link.rs`) checks each new link's URI against CP13's pattern, keeps the latest per session, and sends `remote_link` to link watchers. It costs one string check per OSC 8 link, which Claude draws rarely, and reads no file.
- **Kept sealed** in `state.db` with the session (P2: it names a conversation), and deleted with the session's rows by Clear and by expiry.
- **The PC uses it too:** an ended or lost Claude tab's card offers **Open in Claude** beside Resume. That answers the user's note: when the local session is lost, claude.ai still has the conversation.
- **H-P1 confirms the shape** with one real session under Remote Control (about 2 prompts). It checks whether the link stays the same for the life of a session, and whether claude.ai picks the conversation up after its process has ended. Until then, the pattern is the narrow one above, and an unmatched link offers nothing.

### 2.8 Push

- **The trigger feed** (Task 3, shared with ntfy and the webhook) lives in the supervisor. It is built from the settled facts the composer already uses (Idle, Working, Needs you; exits):
  - **Done:** settled Working, then Idle;
  - **Needs you:** settled Needs you for 60 s (§B2.4);
  - **Failed:** an exit with a non-zero code.

  It is sent as `trigger { session_id, kind, at }`. A parity test runs the same recorded event fixtures through `status.ts` and the feed: the same Done, Needs you and Failed, at the same moments.
- **The words** come from one function, ported from `osNotify.ts` with a test against it: "App · S02 Done", from the session's folder and the desktop's saved tabs. Coalescing (one per project per 2 minutes, 30 an hour) and quiet hours follow §B2.5. The live preview and **Send test** follow §B2.2.
- **The send:** the phone gives the bridge its subscription (endpoint, `p256dh`, `auth`) over the channel. The bridge encrypts the payload (`aes128gcm`, RFC 8291) with a VAPID JWT signed by the PC's key and POSTs it. **Egress allow-list:** the endpoint's host must be a known push service (`*.push.apple.com`, `fcm.googleapis.com`, `updates.push.services.mozilla.com`, and the like, a list in one file), so a changed subscription can't make the PC POST anywhere else.
- **On the phone,** the service worker shows the payload's Minimal words. A tap opens the PWA at that session. iOS needs every push to show a notification (no silent pushes), and the design has none.
- **What the push service learns:** that a message went to this phone, when, and its size. That is stated in the opt-in text, as §B5 says.

### 2.9 The PC side: the bridge and the protocol subset

**`kaava-bridge.exe`** (`crates/kaava-bridge`, MIT):
- Started by the supervisor when Phone turns on, with its arguments on the command line (the endpoint file's path and the state folder). It is restarted at most 3 times in 10 minutes after a crash, then reports an error in Customize. Stopped when Phone turns off.
- It reads `supervisor.json`, says `hello { token, role: "bridge" }`, and keeps one supervisor connection. It subscribes only to what a connected phone is looking at, plus the trigger feed when push is on.
- It serves the PWA's files (built into the binary) and the Noise channel on one loopback port, holds the device list, sends push, and coalesces.

**The supervisor's allow-list for `role: "bridge"`** (enforced in `server.rs` by an exhaustive `match`, so a new variant is refused until it's listed; gate PH8):

| Allowed `ClientMsg` | Why |
|---|---|
| `list`, `load_state { client: "desktop" }` (read only) | sessions, chips, projects |
| `watch_signals`, `watch_links`, `watch_spy`, `spy_detail` | `status.ts`'s inputs; what each agent is doing |
| `watch_reviews`, `review_open`, `review_close` | review cards |
| `watch_collisions`, `touched_files` | collisions |
| `peek_start` (the bridge caps it at 2 fps by default, 4 at most, one session per phone), `peek_stop` | Peek |
| `watch_usage` | the quota meter |
| `watch_plan`, `unwatch_plan` (only for a folder a session works in; added 2026-11-27, Task 8) | the Build Map's summary |
| `watch_triggers` (new, §4.1) | push |
| `review_approve { seen_to }`, `interrupt`, `set_hold`, `compose` (role rules: one recipient, `hold: true`, no leading `/`, `!`, `#`), `cancel_held` | the five actions |

**Refused for the role**, among them:
- input and output: `attach`, `input`, `resize`, `focus`, `pause`, `resume`;
- lifecycle: `spawn`, `kill`, `shutdown`, `resume_check`, `resume_agent`, `spawn_isolated`, `isolate_check`, `isolate`, `reopen`;
- settings and storage: `save_window`, `save_layout`, `set_setting`, `flush`, `set_save_screen`, `set_project_save_screens`, `clear_saved`, `ignore_worktrees`, `set_usage_setting`, `timeline_keeps`, `set_timeline_keeps`;
- others: `send_held`, `collision_dismiss`, `brief`, `watch_repo`, `repo_view`, the timeline's and the plan's messages, `statusline_snippet`.

**Forwarded `ServerMsg`:**
- `welcome` (its features filtered to the subset);
- `sessions`, `spawned`, `exited`, `signals`, `activity` (coalesced), `link`, `spy`, `spy_detail`;
- `review`, `reviewed`, `review_mark`;
- `collision`, `collision_cleared`, `touched_files`;
- `peek`, `receipt`, `usage`;
- `interrupted`, `interrupt_refused`;
- `remote_link`, `trigger`;
- `error`, with its text reduced to a fixed reason.

Binary output frames are never forwarded, and nothing else is.

**Coalescing in the bridge:**
- `activity` at most once per session per 2 s.
- `signals` only when something besides the working glyph's alternation changes (Claude alternates `◐`/`◑` about once a second, research §2). The glyph starting or stopping is still sent, so `status.ts` still sees Working.
- Everything else at most 2 a second per type.
- While no phone is connected, the bridge holds no subscription but the trigger feed.

**Zero cost when off:** no bridge process. The supervisor's only additions are the role check, which runs once at `hello`, and the trigger feed and remote-link watcher, which do nothing without a watcher (the feed) or are one string check per rare OSC 8 link (the watcher).

### 2.10 The phone app (PWA)

- **The app:** `apps/phone` (Vite and Preact with signals, as the desktop). It imports `apps/desktop/src/state/status.ts`, `collisions.ts`, `collisionWords.ts`, the Peek renderer and the review card's pure model from a shared folder, so they're never copied.
- **It loads light:** the first screen is ≤ 120 KB gzip (gate PH11). Peek and the review card are lazy chunks.
- **The service worker** caches the app shell, so the installed app opens while the PC is unreachable, and receives push.
- **Updates** come only from the origin it was installed from: the PC (Tailscale) or the static host (relay).
- **Storage:** the device key (non-extractable), the PC's public key and transport hint, the last Minimal summary (CP12), drafts, and the push subscription. **Unpair** (on the phone) or a refused handshake after Revoke erases them all.
- **Optional app lock** (question 10): "Ask for Face ID or fingerprint to open Kaava", through WebAuthn's platform authenticator, off by default. The stolen-phone answer is Revoke on the PC.
- **Accessibility:** large tap targets, the same status words as text (not colour alone), no motion beyond the DESIGN §11 budget.

### 2.11 The relay (Pro)

- **What it is:** a small server (`crates/kaava-relay`, MIT, self-hostable: one binary or container). It does **rooms**: a PC's routing id and its devices' ids. Each side connects out over WSS. It forwards opaque frames between them and tells a phone when the PC's side is offline.
- **The account is on the PC only.** You sign in once in Customize → Phone (email link or passkey). The PC then mints each device's routing credential and gives it to the phone over the paired channel, so the phone never signs in. Revoke on the PC revokes the credential at the relay too.
- **What it stores and sees:** CP10. It has no content and no key, and can't link a frame to a session.
- **The code-origin caveat** (said in the opt-in text and the risks): a phone that loads the PWA from the static host trusts that host for its code, as with any web app. The host is kept separate from the relay. The build is reproducible, and each release's hashes are published, so a changed file can be detected. Tailscale users can install the app from their own PC and still use the relay when away (the cached app connects to the relay).
- **Never model access:** the relay carries Kaava's frames between your own devices, and nothing else.

---

## 3. Gates (PH1–PH12, on top of N1–N5)

Measured in Task 0 (the baseline: main with no bridge) and again in Task 12. Medians of 4 rounds, with bins alternated.

| # | Gate | Budget | How |
|---|---|---|---|
| PH1 | **Zero cost when off** | no `kaava-bridge` process; 0 listening sockets but the supervisor's own; 0 connections beyond 127.0.0.1 (N1); supervisor wakeups and CPU equal to the baseline over the Spy plan's `spy` case; desktop main bundle **+ ≤ 0.3 KB** gzip (Customize's row and the loader; the Phone page is a lazy chunk) | the socket counter, `Get-NetTCPConnection`, `idlewake`, `vite build` |
| PH2 | **Idle cost when paired** | phone connected, 8 agents at their prompt, 60 s: bridge **≤ 3 wakeups a minute** (the keepalive), CPU ≤ 0.05 points, supervisor + 0 wakeups; ≤ 2 KB a minute over the channel. Phone in the background or closed: the bridge **0 wakeups** (loopback listener only; relay: one keepalive a minute at most); bridge private bytes ≤ 24 MiB | the bridge's counters, `idlewake`, the byte counter |
| PH3 | **Working cost** | 8 agents working, phone on the workspace: ≤ 1 message a second to the phone in all (the glyph's alternation filtered out); with one Peek at 2 fps: ≤ 24 KB a second | the bridge's counters |
| PH4 | **Latency** | a PC state change → the phone's screen: p95 **≤ 1 s** over Tailscale on one Wi-Fi, **≤ 1.5 s** through the relay; an action tap → its reply shown: p95 ≤ 1 s; Needs you's 60 s → the phone's notification: measured and reported (Apple's and Google's push services aren't Kaava's), budget p95 ≤ 15 s | e2e with a headless phone stand-in (Chromium, WebKit); H-P3 on the real phone |
| PH5 | **Relay tamper** | a test relay that flips a bit, truncates, reorders, drops, replays, injects or splices frames from another connection: **0** plaintext accepted, **0** actions run; the connection closes ("The connection was tampered with: reconnecting") and a fresh handshake succeeds | `tests/channel_tamper.rs` and the PWA's tests through the same proxy; repeated through the real relay in R5 |
| PH6 | **Replay** | a recorded action frame replayed into the same connection or a new one: 0 run; a replayed IK first message: no action, no state sent; an action whose `based_on` is stale: refused, named | the same proxy; `seen_to` tests |
| PH7 | **Revoked device** | after Revoke: its live connection closed **≤ 1 s**, 0 frames after; its next handshake refused; its push subscription gone (0 pushes after); on the relay, its credential refused | e2e; R5 |
| PH8 | **The subset** | every `ClientMsg` variant sent under `role: "bridge"`: only §2.9's allowed ones accepted (an exhaustive test, so a new variant fails it until it's listed); **0** bytes into any PTY except through `compose`'s and `interrupt`'s checks; the phone's states equal the PC's over the recorded fixtures (`status.ts` both sides); the phone's chips equal the PC's | `server.rs` tests, the PTY byte counter, a parity test |
| PH9 | **Action safety** | each action needs its two taps (a UI test per action); the composer's matrix (C1) through the bridge role, plus one recipient, `hold`, and no leading `/ ! #`; the connection dropped mid-action: "Not sent", never retried; 0 actions queued while disconnected | `apps/phone` tests; `compose.rs` matrix extended |
| PH10 | **Privacy** | push payloads at Minimal equal the preview (N2) and hold none of the markers (N3: in a prompt, a screen, a title and a path); the test relay's full byte log holds 0 markers, and its frame sizes are only the buckets; with the companion on, connections only to the transport and the push-service allow-list (no telemetry) | golden tests, the relay log, the socket counter |
| PH11 | **Phone app weight** | the first screen ≤ **120 KB** gzip, the PWA's shell cached; first paint on a mid-range phone over Tailscale ≤ 1.5 s (H-P3) | `vite build`; the hands-on round |
| PH12 | **Keys at rest** | the PC's keys and device list only in the DPAPI key store (E8's grep extended); the phone's key non-extractable (a test that `exportKey` fails); Unpair and Revoke erase | tests; a key-store check |

---

## 4. Protocol (additive)

### 4.1 Supervisor messages (behind `welcome.features`)

- **`FEATURE_BRIDGE_ROLE = "bridge_role"`** (Task 4): `ClientMsg::Hello { token, role? }`. `role` is optional and absent for every client today. Its only value is `"bridge"`, which turns on §2.9's allow-list for that connection. A refused message is answered `error { message: "not allowed for this role" }`, and nothing happens.
- **`seen_to` on `ReviewApprove`** (Task 4, behind `FEATURE_REVIEW`): `ClientMsg::ReviewApprove { session_id, seen_to? }`, plus a new `ServerMsg::ReviewRefused { session_id, reason: stale | unknown }`. The PC's own card may send it too, for the same protection.
- **`FEATURE_REMOTE_LINK = "remote_link"`** (Task 4): `ServerMsg::RemoteLink { session_id, url }` to every `watch_links` connection, at once for each known link and on each change.
- **`FEATURE_TRIGGERS = "triggers"`** (Task 3): `ClientMsg::WatchTriggers` → `ServerMsg::Trigger { session_id, kind: done | needs_you | failed, at }`.

Every message gets fixtures, contract tests both ways, and the v1-client test, as the other plans' messages do.

### 4.2 The phone's own messages (inside the channel; bridge ↔ PWA)

- `hello_phone { v, app_version }` → `welcome_phone { v, pc_name, features, transport, pc: awake }`.
- `act { id, based_on: { kind: review | state, rev }, msg }`: one of §2.6's messages. The answer is the supervisor's own reply, or `act_refused { id, reason: stale | not_allowed | not_connected }`.
- `pc { asleep | awake, at }`.
- `push_subscribe { endpoint, p256dh, auth, level }` and `push_unsubscribe`.
- `ping` and `pong`.

The rest is the supervisor's own `ClientMsg` and `ServerMsg` JSON, so `apps/phone` reuses the desktop's `protocol.ts` parsing.

---

## 5. Conventions

- As the radar plan's §5: scratch state, `KAAVA_TEST=1`, `$env:CARGO_TARGET_DIR = "$env:TEMP\kaava-phone-target"`, tests that fail first and are mutation-checked.
- **Interop vectors:** one fixture file of Noise handshakes and transport frames, made by `snow`, read by the PWA's code, and the reverse, so neither side's crypto is tested only against itself.
- **The phone stand-in:** the PWA run headless in Chromium and WebKit (Playwright) for e2e. The real phone only at H-P0, H-P2 and H-P3.
- **No real Claude** except H-P1, with the user's OK and the plugin cost stated first.
- **No outside network in tests:** the push service, Tailscale Serve and the relay are local stand-ins. A test build that opens any other connection fails (PH10's counter).

---

## 6. Tasks

### Part 1, free: ntfy and the webhook (the review plan's §B4, step 2)

#### Task 1: The egress module, content levels, preview and Send test
**Files:** `crates/kaava-supervisor/src/notify/egress.rs`, `notify/levels.rs`, `notify/channels.rs`; the key store's entries for channel secrets; Customize → Notifications & alerts (a lazy chunk); a source test (no HTTP client outside `notify/egress.rs` and `crates/kaava-bridge`).
**Built:** §B2.1–B2.8. One HTTP client, measured as Task 9's crate was (question 13). The preview's bytes are the bytes sent. Up to 3 tries with backoff, then an error line.
**Tests:** N1, N2, N3, N5; a local echo server. **Mutants:** a payload field beyond its level; a title at Minimal; a token in a log; a thread started while every channel is off. **1.5 h.**

#### Task 2: ntfy and the webhook
**Files:** `notify/ntfy.rs`, `notify/webhook.rs`; the Customize rows.
**Built:** ntfy (a topic URL, optional access token in the key store, self-hosted or ntfy.sh with explicit opt-in); a webhook (any HTTPS URL, the JSON the preview shows). **Tests:** golden bodies per level; N4's rates and quiet hours. **1 h.**

#### Task 3: The trigger feed
**Files:** `crates/kaava-supervisor/src/notify/triggers.rs`, `messages.rs` (`FEATURE_TRIGGERS`), fixtures; `notify/words.rs` (ported from `osNotify.ts`).
**Built:** §2.8's feed from the settled facts; the words. **Tests:** the parity test with `status.ts` over recorded fixtures (Done, Needs you after 60 s and not 1 ms sooner, Failed, a killed tab raising nothing); the words equal `osNotify.ts`'s. **Mutants:** Needs you at once; Done on Idle with no Working before; a killed tab raising Failed. **0.75 h.**

#### Part 1 as built (2026-11-27, lane `push-channels`)

- **The trigger feed** (`notify/triggers.rs`): a pure `Feed` (each call given the time) inside a `TriggerHub` that `LinkHub` owns. The session tells it each settled change (`pump_signals_for`, beside the timeline's), each exit (`record_exit`) and each kill (`kill`, `kill_all`), behind one atomic load: with no sink it keeps nothing and arms nothing (N5). **Done** = settled Working then Idle; **Needs you** = settled Needs you for 60 s, any other phase starting the wait again (a tokio timer of the runtime the sink was added in, armed only then, and aborted when the last sink goes); **Failed** = a non-zero exit Kaava didn't cause. A clean exit raises nothing (`status.ts` calls it Done; B2.4 names a turn's end). A sink added sees each live tab's phase now, silently (`watch_triggers` seeds under the sessions' lock). Sinks: the push channels, and `watch_triggers` connections (`FEATURE_TRIGGERS`, always listed: `ServerMsg::Trigger { session_id, kind, at }`), for the companion. Parity: `fixtures/trigger_parity.json`, 9 cases through the feed (`triggers.rs`) and through `status.ts` with the tab never on screen (`state/triggerParity.test.ts`).
- **The words** (`notify/words.rs`): `osNotify.ts`'s Minimal, "App · S02 Done", "App · S03 needs you", plus "App · S04 failed"; the project is the tab's folder's last segment (`projects.ts`'s `folderName`), the chip the desktop's own, read from its saved layout's `chips` by the session's key ("a tab" when it has none). `fixtures/push_words.json` is read by both sides. **Not ported:** a binder's own name, and two same-named projects' parent folder (the words use the folder's name).
- **Levels** (`notify/levels.rs`): built from `Facts` only (project, chip, the files the radar saw its agents edit, its latest test run's counts from the checks' book), so nothing else exists to send. Minimal: the words. Summary: "· 3 files · Tests 12 passed" (or "Tests 1 failed"). Detailed: up to 5 file names, never a folder. Risks are not in Summary or Detailed (they live in the review, built only when its card opens).
- **ntfy** (`notify/ntfy.rs`): one POST of `{"topic","title","message"[,"priority":4 for Needs you and Failed]}` to the server URL (ntfy's "publish as JSON"); `Authorization: Bearer <token>` when a token is set. Server: `https://ntfy.sh` by default (the panel says its servers can read the messages) or the user's own; the topic is `kaava-` and 32 random hex digits, made at the first save, shown to subscribe to, with **New topic**.
- **The webhook** (`notify/webhook.rs`): one POST, schema **`kaava.push/1`**, keys in this order: `schema`, `event` (`done` | `needs_you` | `failed` | `test`), `at` (Unix ms), `level`, `title` ("Kaava"), `text` (the whole line; Slack reads it), `content` (the same; Discord reads it), `project` and `tab` (not on a test; `tab` only with a chip), `files` (Summary+), `tests: {passed, failed}` (Summary+, when a run printed counts), `file_names` (Detailed, when any). An optional secret header (name chosen, default `Authorization`; its value a key). No HMAC: the plan names none. **The URL itself is a key** (Slack's and Discord's carry their secret in the path): a client is told its host only.
- **Egress** (`notify/egress.rs`, the only file with an HTTP client; `tests/egress_source.rs` holds every other source file of the supervisor, `kaava-ipc`, the status line and the desktop's Rust to it, the two loopback connections that exist named): `reqwest` 0.13.5 (already in the lock through Tauri), `default-features = false`, `native-tls-no-alpn` (Windows' SChannel; no rustls, no HTTP/2, no proxy detection, no cookies). The **allow-list** is the configured URL's scheme, host and port, checked before any connection; no redirect followed, no proxy read; `https` only, plain `http` only to `127.0.0.1`, `::1` or `localhost`; no user name or password in a URL. 10 s per try.
- **Channels** (`notify/mod.rs`, `notify/channels.rs`, migration `0010_push.sql`, step 9): **off by default**, each its own switch; settings in `push_channels` (switch, level, ntfy's server and topic, the webhook's host and header name, quiet hours), secrets only as key store ids (ntfy's token, the webhook's URL and header value, DPAPI, write-only: `push_key` sends a value once). While no channel is live there is no HTTP client, no sink, no task (`Push::running()`). Rate per channel: one per project per 2 minutes, 30 an hour (a test counts toward the hour); a repeat is dropped, not queued. **Quiet hours** (local `[from, to)`, may span midnight) drop a message. **Failure:** 3 tries (2 s, 8 s), retrying only a connection failure, a timeout, 429 or 5xx; then the channel pauses with "Failed at 14:02: HTTP 500" until it is saved, switched on again or a test goes through (it stops listening meanwhile). **Send test** only while on. Status lives in memory (no queue survives a relaunch, B2.7). Nothing here logs.
- **Protocol** (`FEATURE_PUSH`, only with `state.db`): `push_channels` (answered at once and on each change), `push_save`, `push_key`, `push_test`; `push_channels { channels }` (each with its `preview`: the supervisor's own bytes for a Done at its level, N2), `push_refused`. Fixtures `push_msgs.json`.
- **Desktop:** Customize → **Phone and push…** (only with `push`), the `Push` chunk (lazy, CSS `?inline` + `adoptCss`): per channel the switch, the server and topic or the URL (as its host once set), the token or header fields (password inputs, cleared on send, then "set"), Minimal / Summary / Detailed (Detailed warns), quiet hours, Send test (disabled while off), the last status, the preview. Main bundle: `push.ts` (the link) and four lines.
- **The HTTP client's cost** (one clean `--profile release-supervisor` build of `kaava-supervisor` each, fresh targets, PC shared with other lanes): before 139.6 s, 11 056 128 bytes; after 141.3 s, 12 618 752 bytes (**+1.7 s, +1 562 624 bytes, 1.49 MiB**; 52 more crates compiled: reqwest, hyper, hyper-util, tower, native-tls, schannel, tokio-native-tls, hyper-tls and their deps, all MIT or Apache-2.0). A hand-written HTTP/1.1 POST over the `schannel` crate alone would cost far less and is the fallback if that is too much.
- **Tests:** `notify` unit tests (words, levels, golden bodies per level for ntfy and the webhook, rates and their edges, quiet hours, the allow-list, retries, the feed and its parity); `tests/push_channels.rs` (the real `Push`, real DPAPI, a loopback server the test starts: off is zero; the bytes sent are the preview's at each level, the token in its header only; markers in folders and file paths in no body at Minimal and Summary, keys in no body, reply or database file; only the configured origin is reached, a redirect never followed; 3 tries then paused, a test lifting it; a 401 tried once; the project rate; quiet hours); `tests/push_e2e.rs` (the real supervisor process and the fake Claude: Done, Failed, a kill raising nothing, a marker typed as the prompt and printed on the screen and in the tab's folders in no body, the token in neither `state.db`, its `-wal`, `-shm` nor `supervisor.log`); `tests/egress_source.rs`; `push_contract.rs`; `Push.test.tsx`, `push.main.test.ts`, `triggerParity.test.ts`.
- **Not built:** coalescing repeats into "3 tabs done" (dropped instead, as the Windows notification); "only while Kaava is in the background" or the PC idle (B2.4's options); Telegram and email; the bridge's Web Push (Part 2).

### Part 2, free: the companion over Tailscale

#### Task 0: Baseline and the phone spike (H-P0)
**What:** the PH1–PH3 baseline; and on the user's own phone, 20 minutes:
1. WebCrypto X25519, AES-GCM and HKDF in the phone's browser, installed and not;
2. a page through Tailscale Serve to a loopback port on the PC;
3. Web Push to the home-screen app from a `ts.net` origin;
4. whether storage set in Safari carries into the installed app;
5. the camera from the installed app.

**Output:** a short note in this plan ("Spike, 2026-11-2x"); the fallbacks chosen by fact (P-256; scan again in the app). **0.75 h** (+ the user's 20 minutes).

#### Spike, 2026-11-27 (H-P0, the user's phone)

- **Phone:** an iPhone, iOS 18.7, WebKit 605.1.15, run inside the Claude app's in-app browser (WKWebView), not Safari.
- **Works:** a secure context; WebCrypto X25519 (`deriveBits` agrees), P-256 ECDH, Ed25519 sign and verify, HKDF-SHA-256 deriving AES-GCM-256, an AES-GCM round trip with tampering detected; IndexedDB.
- **Not available in that in-app browser:** service worker, `PushManager` and `Notification` ("app only": they need Safari plus Add to Home Screen, which iOS has supported since 16.4); badging; `BarcodeDetector`.
- **Persisted storage:** "may be cleared".
- **Camera:** `getUserMedia` is present (the frame blocks its use).
- **Desktop baseline** (Chrome 159 on Windows): everything works, except `BarcodeDetector`.
- **Not tested yet, moved to H-P2** (the first real pairing): Tailscale Serve reaching a loopback port; Web Push from a `ts.net` origin; whether Safari's storage carries into the installed app; the camera inside the installed app.

**The fallbacks, chosen by these facts** (built in Task 6):
- **Key exchange:** X25519 first; P-256 as a fallback the phone chooses (the first frame names the suite) for a browser without X25519. Both are tested.
- **QR:** no `BarcodeDetector` on iOS, so the PWA ships a small QR decoder of its own (a lazy chunk), and uses `BarcodeDetector` where there is one. **The typed code is always offered.**
- **Storage can be cleared:** pairing again takes seconds (a new code on the PC). The installed app pairs by scanning again inside it. The PC lists the paired phones and revokes each.

#### Task 4: The supervisor's side
**Files:** `server.rs` (the role and its exhaustive allow-list), `compose.rs` (the bridge role's rules), `review/marks.rs` (`seen_to`), `crates/kaava-supervisor/src/remote_link.rs` (the OSC 8 watcher; sealed in `state.db` with a migration), `messages.rs`, fixtures, contract tests.
**Tests:** PH8's every-variant test; the role's compose rules (one recipient, hold, `/ ! #`); `seen_to` (one byte past is `stale`); the link pattern (a near miss like `claude.ai.example.com`, `http:`, another path: none); kept across a relaunch, deleted by Clear. **Mutants:** a new variant allowed by default; Send now through the role; `seen_to` ignored; the link kept plain. **1.25 h.**

#### Task 4 as built (2026-11-27, lane P-B)

- **The protocol** (`kaava-ipc/src/bridge.rs`, fixtures first for lane P-D): `hello { token, role? }` (`role: "bridge"`; an unknown role is no hello), `review_approve { session_id, seen_to? }`, `review_refused { session_id, reason: stale | unknown }`, `remote_link { session_id, url }`; `FEATURE_BRIDGE_ROLE` and `FEATURE_REMOTE_LINK`, always listed. The phone channel's own messages (§4.2) are typed there too: `hello_phone`, `act { id, based_on { kind: review | state, rev }, msg }`, `ping`; `welcome_phone`, `phone_refused { update_pc | reload_app }`, `act_refused { stale | not_allowed | not_connected }`, **`rev { session_id, rev }`** (added: what `based_on: state` names, the bridge's per-session revision), `pc { state, at }`, `pong`. `push_subscribe` is left to Task 10. Fixtures: `bridge_allow.json` (one message of every `ClientMsg` variant and its rule), `bridge_msgs.json` (with the link and compose rule cases, for the PWA's own tests), `phone_msgs.json`.
- **The allow-list** (`bridge::rule`, an exhaustive `match` with no wildcard, called by `server.rs`'s `Conn::role_allows` before every message): 15 reads (§2.9's), 5 actions, 60 refused; then the role's rules: `load_state` for `desktop` only, Approve only with `seen_to`, `compose` with one recipient, `hold: true`, no text starting (after white space) with `/`, `!` or `#`. A refusal is `error` "not allowed for this role" (with `: one_recipient`, `must_hold`, `command`, `seen_to` or `desktop` for the role's rules) and does nothing; an allowed action then goes through every check it has for any client. `send_held`, `collision_dismiss` and `set_setting` are among the refused.
- **`seen_to`** (`review/marks.rs`): each review built is noted with the transcript's length it covered (the newest 8 per session, memory only, kept when the card closes). Approve with `seen_to` reads the length once; any difference (one byte) is `stale`, a time no review had is `unknown`, and nothing is written; otherwise the checkpoint is that length. The PC's card may send it too; without it nothing changed.
- **The Remote Control link** (`remote_link.rs`, `vt.rs`): the output scanner keeps OSC 8 (one string check per link, `bridge::remote_link_matches`: `https`, host exactly `claude.ai`, no port or user, a path under `/code/` with something after it, no `..`, visible ASCII, at most 2048 bytes; a text cut at the scanner's 1024 is no link). Only a Claude tab's. A new link goes to every `watch_links` connection (and every known one at a `watch_links`), and is kept **sealed** (kind 9) in `sessions.remote_link_sealed` (**migration 0011, step 10**). Restored at a relaunch; deleted by Clear (one tab or all), by expiry with the title, and resealed with the title.
- **Tests:** `kaava-ipc/tests/bridge_contract.rs` (round trips, the v1 client unchanged, the allow-list against an exhaustive match and serde's own tag list); `tests/bridge_role.rs` (every variant over a real connection: 60 refused with that error alone, 20 taken, no output frame, the session untouched; the role's rules and their boundary; the token still needed); `review_marks.rs` (in process: `unknown` writes nothing, its own review is taken; end to end with the fake Claude: `stale` after the transcript grew, then taken; the link sent, a near miss not, not plain in `state.db`, back after a relaunch, gone after Clear); unit tests in `vt.rs`, `remote_link.rs`, `marks.rs`, `bridge.rs`. **Mutants (15, all caught):** a refused variant read; the role check skipped; Send now; a command; two recipients; Approve without `seen_to`; `seen_to` ignored; growth taken; the link plain; a near-miss host; `http`; Clear leaving the link; the link not restored; a cut link taken; another client's `load_state`.
- **Not built:** the PC card's **Open in Claude** (Task 11); the H-P1 check of the link's real shape.

#### Task 5: `kaava-bridge`
**Files:** `crates/kaava-bridge/` (lifecycle, the supervisor client, the subset filter, coalescing, the power notices); the supervisor's start and stop of it (`bridge_host.rs`); the parity source test (the bridge's argv fixed; no other spawn).
**Tests:** PH1 (off: no process, 0 sockets); PH2 and PH3's counters; the glyph filter (Working still seen by `status.ts`); restarts capped; `pc asleep` on a simulated suspend. **Mutants:** a subscription kept with no phone; the glyph's alternation forwarded; an `output` frame forwarded; the bridge left running when Phone is off. **1.5 h.**

#### Task 5 as built (2026-11-27, lane P-B)

- **The lifecycle** (`kaava-supervisor/src/bridge_host.rs`): the setting **`phone`** (`on` | `off`, in `set_setting`'s allow-list and sent in `state`; refused for the bridge's own role) starts or stops `kaava-bridge.exe`, found beside the supervisor's executable. Off is nothing: no process, task, thread or port. At start the supervisor starts it only if `phone` was left `on`. Its argv is fixed, `--state <state folder>`; stdin is a pipe the supervisor holds, stdout and stderr null, `CREATE_NO_WINDOW`. Stopped by closing that pipe (the bridge exits at EOF, so it also ends with a crashed supervisor), then killed by its handle after 2 s; stopped with the supervisor. A crash is restarted at most 3 times in 10 minutes, then Phone pauses with "kaava-bridge stopped 4 times in 10 minutes" (`BridgeHost::failed`, for Customize in Task 11) until it is turned on again. tokio's `process` feature is added to the supervisor (no new crate).
- **The bridge** (`crates/kaava-bridge`, MIT): one current-thread runtime; listens on **127.0.0.1 only** (`--port`, 0 by default until Task 7 fixes one for Tailscale Serve) and writes `bridge.json` (`pid`, `port`) to the state folder. One port serves the PWA's files (a placeholder `index.html` until lane P-D's app, with a strict CSP, `nosniff`, `no-referrer`) and `/channel`, a WebSocket of channel frames (a page's `Origin` must name the host it was sent to; at most 4 phones; frames at most 65 535 bytes).
- **The channel is behind a trait** (`channel.rs`: `Channel { open, seal, ready }`, `ChannelKind`). The default, `noise`, is `NotBuilt` until Task 6: every `/channel` connection gets 503, while the app's files are still served. **The plaintext channel is test-only:** it exists only with the `test-plaintext` feature and debug assertions. A release build started with `--channel plaintext-test` exits 2 ("for tests only") before it listens. `tests/release_refuses_plaintext.rs` builds the release binary with the feature on to prove it.
- **The relay** (`relay.rs`, pure; `phone.rs` runs it): `hello_phone` first. Another version gets `phone_refused` (`update_pc` if the phone is newer, `reload_app` if older), then the channel closes. Then **one supervisor connection per phone** with `role: "bridge"`, opened at its hello and closed with it. While no phone is connected there is no connection and no subscription. This differs from §2.9's one shared connection: it gives the same zero cost with no fan-out to keep. Without a supervisor, the welcome lists no features.
  - **Reads** go on as they are. `load_state` is always the desktop's. Peek runs at 2 fps by default, 4 at most, one session at a time.
  - **Actions** go only inside `act`, and only when all of these hold:
    - the handshake is complete (`ready`);
    - the supervisor connection is live, else `not_connected`, never queued;
    - the role's compose rules pass;
    - for `based_on: state`, the target session's `rev` is current, else `stale`. `rev` is bumped by each forwarded `sessions` change, `spawned`, `exited` and `signals`.
  - **Approve** goes with `seen_to` = `based_on.rev` (review).
  - **Anything else** is answered `error` "not allowed for this role".
- **To the phone:** only §2.9's list, plus `review_refused` and `state`:
  - `forwarded` is an exhaustive match, so a new `ServerMsg` is dropped until it is listed;
  - `state` goes without its window and settings;
  - `error` is reduced to "not allowed for this role[: why]" or "the PC refused this";
  - output frames are dropped;
  - a `signals` that only turns the spinner glyph (or repeats) is dropped, while Working's start and stop still go.

  Event-driven only: the bridge has no timer or keepalive of its own, and the phone pings.
- **Suspend** (`power.rs`): `PowerRegisterSuspendResumeNotification` with a callback, so no thread. On suspend every phone gets `pc { asleep, at }` and its channel closes. The listener stays open, and phones connect again after resume.
- **Tests:**
  - `kaava-bridge`: `relay.rs` unit tests (versions, reads and actions, freshness, never queued, `seen_to`, compose rules, the glyph filter, forwarding and error reduction, revs, Peek); `tests/bridge_e2e.rs` (an in-process supervisor, the real bridge binary, a phone stand-in on loopback: the welcome, the sessions and their rev, an action answered by the supervisor's checks, a stale one refused, input and kill refused, the app's files and CSP, the supervisor connection gone with the phone, the bridge gone with its stdin; without a supervisor `not_connected` and nothing sent later; the default channel's 503; netstat showing 127.0.0.1 only; a stand-in supervisor's output frame never reaching the phone); `tests/suspend.rs`; `tests/release_refuses_plaintext.rs`.
  - `kaava-supervisor`: `tests/bridge_host.rs`, with a stand-in bridge (`kaava-test-fake-bridge`):
    - off is no start;
    - on starts it once, with the fixed argv;
    - off stops it;
    - crash, restart ×3, then paused, and on again;
    - the setting from a client, refused from the role, kept for the next run, and off kept off;
    - the bridge ends with the supervisor.

    `tests/bridge_source.rs`: only `bridge_host.rs` starts it, with that argv; the bridge starts no process and binds only 127.0.0.1.
  - **Mutants (16, all caught):** the supervisor connection kept with no phone; the glyph's turn forwarded; a PC-only message forwarded; an output frame forwarded (it survived the real-supervisor tests, since the role can't attach, and is caught by the stand-in supervisor's test, added for it); the bridge left running when Phone is off; restarts not capped; a release build with plaintext; a stale action; an action with no supervisor; an action before the handshake; the bridge outliving its stdin; binding every address; an action outside `act`; another argv; Phone started at a run with it off; no last word before sleep.
- **The cost** (one clean `cargo build --release -p kaava-bridge`, a fresh target, the PC shared with other lanes): **27 s, 55 crates compiled, a 3 868 672-byte binary (3.69 MiB)**; the supervisor and the desktop gain no crate (the supervisor only tokio's `process` feature, not measured separately). **One new crate:** `httpdate` 1.0.3 (MIT or Apache-2.0, a few hundred lines; hyper's `server` feature needs it for `Date`), counted in the figures above. Everything else was in the lock: hyper 1.12, hyper-util, http-body-util, tokio-tungstenite and windows-sys. tokio's `process` feature adds `signal-hook-registry` to the lock, but it is built for Unix only (MIT or Apache-2.0).
- **Not built:**
  - Task 6's channel;
  - Task 7's fixed port and Serve check;
  - push (Task 10);
  - "everything else at most 2 a second per type", and `activity`'s 2 s, since the bridge never pauses and so never gets `activity`;
  - PH2 and PH3's counters;
  - the release packaging of `kaava-bridge.exe` beside the supervisor (`prepare-supervisor.mjs`). Until it is packaged, Phone in a release desktop pauses with "could not start". *Update (robustness lane):* packaged. `prepare-supervisor.mjs` builds it as one of its side commands (`SIDE_COMMANDS`, after `kaava-statusline`; its own exe, the supervisor's profile for a release) and installs it beside the desktop exe; the UI perf harness's `-BuildOnly` copies it beside the supervisor when present. Tests in `prepare-supervisor.test.mjs`. An installer still carries neither (bundling is off).

#### Task 6: Pairing and the channel
**Files:** `kaava-bridge/src/noise.rs` (`snow`), `pair.rs`, `devices.rs` (the key store); `apps/phone/src/channel/` (Noise over WebCrypto); the interop vectors; `tests/channel_tamper.rs` with the tamper proxy.
**Built:** §2.2 and §2.3. **Tests:** the vectors both ways; 5 tries then void; 2 minutes then void; one use; the SAS equal on both sides and no device saved before **Pair**; PH5, PH6, PH7; PH12. **Mutants:** an action accepted in IK's first message; the nonce check skipped; a revoked key accepted; the secret logged; the phone key extractable. **2 h.**

#### Task 6 as built (2026-11-27, lane `phone-pairing`)

- **The channel** (`kaava-bridge/src/noise.rs`, through `snow` 0.10.0; nothing here is a primitive of its own). The first frame is a 4-byte header, `[version 1, kind (1 pair | 2 connect), suite (1 X25519 | 2 P-256), mode (pair: 1 QR | 2 typed code; connect: 0)]`, then Noise's first message. The header is in the prologue (`kaava-channel-v1` + the header), so a changed header fails the handshake.
  - Pairing is `Noise_XXpsk3_<suite>_AESGCM_SHA256`. The PSK is HKDF-SHA-256 (salt `kaava-pair-v1`) of the QR's 16-byte secret (`psk:qr`) or of the typed code's ASCII (`psk:code`), so neither can stand in for the other. Each connection is `Noise_IK_<suite>_AESGCM_SHA256`. The PC is always the responder.
  - The SAS is 6 digits: HKDF-SHA-256 of the final handshake hash (`kaava-sas-v1`), 4 bytes big-endian, mod 10^6. The phone shows its digits only after the PC's first transport message (`pair_wait`) has opened, which proves the PC knew the code.
  - Transport frames are `[flags (0 last | 1 more), length u16 BE, data, zero padding]`, sealed to 256 B, 1 KiB, 4 KiB, 16 KiB or 65 535 B. A message may run to several frames, up to 2 MiB. Nonces are Noise's counters. A frame that doesn't open under the next nonce (replayed, reordered, dropped, changed, or sealed again under a used nonce), or isn't of that shape, closes the connection.
  - IK's first message must carry nothing: a payload closes the connection. Only frames under the session's own keys are acted on (`Channel::ready`).
- **The P-256 fallback** (Task 0's spike): the phone picks the suite, X25519 if its WebCrypto has it, otherwise P-256. The PC keeps one static key per suite. A device record names its suite. snow's `use-p256` gives 65-byte uncompressed keys and a 32-byte x-coordinate DH, as WebCrypto's ECDH does.
- **Offers** (`pair.rs`, pure, the clock given):
  - One offer at a time. A new one replaces the old (`replaced`).
  - The code may start a handshake for 2 minutes. A handshake started in time but finished at or after 2:00 is refused.
  - Each handshake takes a try, including one refused because another is running. After 5, the code is void (`tries`).
  - A finished handshake is pending: no second handshake can use the code. It waits up to 2 more minutes for Pair, then `expired`.
  - Cancel, or the phone leaving (`left`), ends it. A stalled handshake is dropped after 15 s (`phone.rs` `HANDSHAKE_WAIT`), and its try stays used.
- **The control link** (`kaava_ipc::phone_pair`; `bridge_host.rs`, `main.rs`): the bridge's stdin and stdout, which the supervisor already held, carry one JSON line each way. No phone can reach them, and the bridge role's allow-list is unchanged.
  - In (`ToBridge`): `keys`, `devices`, `pair_start`, `pair_confirm`, `pair_cancel`.
  - Out (`FromBridge`): `keys_made`, `offer`, `pending`, `ended`, `seen`.
  - The bridge makes the PC's keys when it is sent none. The supervisor seals them and sends them back at each start.
  - `SecretB64`'s and `BridgeDevice`'s `Debug` are redacted. Neither process logs any of it.
  - The bridge's stdout was null and is now a pipe. Its argv is unchanged.
- **Devices** (`devices.rs` in the bridge, in memory; `state/phone.rs` in the supervisor, migration **0014**, step 13):
  - `phone_keys` holds one private key per suite. `phone_devices` holds the name, suite and public key, wrapped. Each row is wrapped by DPAPI on its own, as the key store's are (`Wrap`, `DPAPI_FLAGS`), with an entropy naming its row (`kaava-phone-key-v1:<suite>`, `kaava-phone-device-v1:<id>`). `paired_at` and `last_seen` are plain.
  - This deviates from §2.2's "DPAPI key store" in where the records live, not in how they are sealed. They are not under the day keys, which expire. At most 16 devices.
- **Revoke and Unpair all:**
  - Revoke deletes the row and sends the bridge the list without it. The device's connection closes at once: the list's change wakes every connection, and a device no longer listed fails its very next frame either way. Its next handshake is refused at the first message.
  - Unpair all deletes every device and both PC keys. The bridge makes new keys, so every offer and every phone paired before is void.
- **The supervisor's side** (`phone_pair.rs`, `FEATURE_PHONE_PAIR`, only with `state.db`):
  - Messages: `phone_devices`, `pair_start`, `pair_confirm { offer_id, name }`, `pair_cancel`, `phone_revoke`, `phone_unpair_all`. Replies: `phone_devices`, `pair_offer` (to the asking connection only, with the bridge's port), `pair_pending { sas, name, suite, until }`, `pair_ended`, `pair_refused`.
  - All six are **refused for the bridge's role**: `bridge::rule`, 108 variants after the merge with main (23 taken, 85 refused). The relay drops all five replies.
  - The offer ends `cancelled` when its desktop's connection closes.
  - **Nothing is stored before Pair.** The device is stored once the bridge says the phone was told (`ended: paired`), with an id the supervisor makes (`ph-` and 16 hex digits) and the name the user typed.
- **The PWA** (`apps/phone/src/channel/`):
  - `noise.ts` is Noise's initiator for both patterns over WebCrypto: X25519 or ECDH P-256, AES-GCM, HMAC-SHA-256 and HKDF. Its static key is generated non-extractable.
  - `link.ts` pairs and connects over this origin's `/channel` only, with bounded waits.
  - `store.ts` keeps `{ device id, suite, the CryptoKey pair, the PC's key and name }` in IndexedDB.
  - `run.ts`:
    - the QR's link (`#pair=v1.<secret>.<hint>`) pairs at once, and the fragment leaves the address bar first;
    - a kept pairing connects;
    - a handshake the PC refuses erases the pairing and shows the pairing screen again;
    - an unreachable PC is retried after 1, 3, 10 and 30 s, only while the page is shown;
    - Unpair on the phone takes two taps.
  - `pairing.ts` holds the fragment and the typed code, held with the Rust side to `fixtures/pair_codes.json`.
  - The screens, each a lazy chunk:
    - `PairScreen.tsx`: the typed code (always), **Scan the QR** where there is a camera, and the six digits;
    - `QrScan.tsx`: `BarcodeDetector` where present, else the app's own decoder;
    - `qr/decode.ts`: a QR decoder written for this, with no dependency. It handles versions 1–25 as tested, ECC L–H, numeric, alphanumeric and byte modes, any rotation, mild perspective, blur, noise, and inversion.
- **The desktop:**
  - Customize → **Phone…** shows with either feature. `ui/Phone.tsx` (the lazy chunk) holds:
    - the **Phone companion** switch, off by default (the `phone` setting);
    - **Pair a phone…**: the code, the time left, and the address the phone opens (remembered in this window, `https` only). Once that address is typed, the QR, from `ui/phoneQr.ts`, a chunk of its own with `uqr` 0.1.3 (MIT), installed from the local package store. The QR's link carries the secret in its fragment only;
    - the six digits, the name, and **Pair** or **Cancel**;
    - the paired phones, with last connected, **Revoke…** (two taps) and **Unpair all…** (two taps);
    - the start-from-phone switch, as before.
  - The secret and the code are on the page only in the offer step. Closing the panel cancels a live offer.
  - The main bundle gains only `phoneStart.ts`'s fields and four lines in `main.ts`. Its CSS is `?inline` plus `adoptCss`.
- **Tests:**
  - `kaava-bridge`:
    - unit tests in `noise.rs`, `pair.rs`, `devices.rs` and `channel.rs`;
    - `tests/noise_vectors.rs` and `fixtures/noise_vectors.json`: six cases, XXpsk3 with the code and with the QR, and IK, each in X25519 and P-256, made by snow with fixed keys. The test holds the file to snow byte for byte, and snow's responder reads its initiator side.
    - `tests/channel_tamper.rs`, the real binary with this test as the supervisor's link, the phone stand-in, and a stand-in supervisor recording what reaches it:
      - both suites with both modes; the SAS equal; no connection before Pair;
      - one use; five wrong tries void the code, and four wrong then the right one pairs;
      - Cancel;
      - PH5, through a WebSocket proxy: a flipped bit, a cut frame, two frames swapped, one dropped, one replayed, random bytes, and another connection's frame. Each closes the connection with nothing reaching the supervisor, and a fresh handshake then works;
      - a frame under a reused nonce refused, while nonce 1 on its own connection is taken;
      - PH6: a recorded connection replayed. Its first message is answered, and nothing after it opens or reaches the supervisor. An action in IK's first message is closed unanswered;
      - PH7: Revoke closes the device within 1 s with no frame after, and its handshake is refused; another device stays; after Unpair all's new keys the old PC key is refused;
      - a stalled handshake is dropped, and its try counted.
    - `tests/pairing_e2e.rs`: the real supervisor in process with a real `state.db` (DPAPI), starting the real bridge itself:
      - off is `pair_refused off`;
      - the offer goes to its desktop only, with the port;
      - the SAS is equal; **0 device rows before Pair**;
      - Pair stores the device, then the phone connects and `last_seen` is set;
      - the name, the phone's key (raw and base64) and the code are in no byte of `state.db` or its WAL;
      - Revoke ≤ 1 s, then refused, then `no_device`;
      - Unpair all voids an earlier phone;
      - Phone off stops the bridge;
      - the role is refused all four messages it tried;
      - an offer goes with its desktop.
  - `kaava-ipc`: `tests/phone_pair_contract.rs` (`fixtures/pair_msgs.json` both ways, the strict reasons, secrets not printed, every desktop message refused for the role); the every-variant tests at 108.
  - `kaava-supervisor`: `state/phone.rs` (DPAPI round trip, nothing plain on disk, a row moved to another id doesn't open, bounds); `bridge_role.rs` (85 refused).
  - The PWA:
    - `channel/noise.test.ts`: snow's vectors byte for byte (messages, hash, SAS and frames), a wrong code, buckets and splitting, replayed, reordered and changed frames refused, keys not exportable in both suites;
    - `channel/pairing.test.ts`: the code and fragment fixtures, and the run's behaviour;
    - `qr/decode.test.ts`: 58 cases, including damage beyond RS returning null, never wrong text;
    - `size.test.ts`: the chunks, and one WebSocket only, to `/channel` on this origin.
  - The desktop: `ui/Phone.test.tsx`: the fixture; the fragment-only link; off by default; the code, the QR's path equal to the link's; the SAS; the secret gone after the offer step; Pair with the name; another offer's messages not taken; closing cancels; two taps for Revoke and Unpair all.
  - **The headless phone, `apps/phone/e2e/pairing.py`** (Python Playwright, Chromium 145; nothing downloaded): the built PWA on the real bridge's own origin.
    - A pairs by the QR's link with X25519: the six digits match, the fragment is cleared, it goes live, and its IndexedDB key has `extractable: false` and `exportKey` fails;
    - B pairs by the typed code with X25519 made to fail, so the P-256 fallback is used, and goes live;
    - a wrong code is said, and nothing is kept;
    - Revoke B: it is dropped, its retry refused, its pairing erased, and the pairing screen comes back;
    - A reloads and connects with its kept key.
  - **Not run:**
    - WebKit: this machine's Playwright 1.58 wants a WebKit build that isn't installed, and installing one is a download.
    - The Edge channel: the same script stalls before the bridge sees the handshake (Edge 158's WebCrypto passed a probe). This is not looked into further.
- **Mutants** (hand-made, each run against its tests, then restored): 21 in the channel and pairing, all caught. One survived the first round, "Pair skips the key check", and `devices.rs` was given a test for it.
  - **The channel:**
    - an action accepted in IK's first message;
    - a frame that fails to open skipped instead of fatal (the nonce check skipped);
    - the SAS from another HKDF info on the PC's side only;
    - a pairing channel ready for actions.
  - **Devices and pairing:**
    - a revoked key accepted (the list never checked);
    - a device list's change not applied;
    - Pair adding a key other than the one the handshake proved;
    - a code taken at 2:00;
    - a handshake finished after 2:00;
    - tries not counted;
    - a pending code taking a second handshake.
  - **The supervisor:**
    - the secret printed in `Debug`;
    - a device stored before Pair;
    - Revoke not passed to the bridge;
    - an offer outliving its desktop.
  - **The PWA:**
    - the phone's key extractable;
    - the receive nonce never moving (a reused nonce taken);
    - the QR's secret left in the address bar;
    - a refused handshake keeping the pairing.
  - **The desktop:**
    - the secret kept on the page after the offer step;
    - Revoke in one tap.

  The QR decoder had 9 mutants of its own: RS correction, Forney, Chien, two mask formulas, the inverted pass, the alignment search, the noise clamp, and the second format copy. All 9 are caught.
- **Sizes:**
  - the phone's first screen 32.76 → 39.07 KB gzip (of 60), the channel being in it;
  - the phone's lazy chunks: `PairScreen` 1.12, `QrScan` 1.01, `decode` 4.46 KB (of 8 each);
  - the desktop's main JS 181.44 KB (of 190) before the merge with main, 182.92 KB after it, the `Phone` chunk 4.30 KB and `phoneQr` 3.80 KB (of 6 each), main CSS unchanged;
  - the bridge's release binary: 3 868 672 → 5 074 432 bytes (+1 205 760, 1.15 MiB; question 13's line is +2 MB). Its clean build time was not measured, because the PC was shared with other lanes.
- **New crates** (RustCrypto and snow; Apache-2.0 or MIT):
  - snow 0.10.0, with `use-aes-gcm`, `use-sha2`, `use-curve25519`, `use-p256` and `use-getrandom`, plus `use-chacha20poly1305`. ChaCha20-Poly1305 is compiled but never chosen: snow 0.10.0 imports `KeyInit` only with it, so AES-GCM alone does not build. snow's own `std` feature is not used, because it pulls in ring and BLAKE2;
  - aes-gcm, p256, curve25519-dalek, hkdf, sha2, getrandom 0.3, zeroize and base64, with their dependencies. `ring`, `blake2` and `untrusted` appear in `Cargo.lock` as snow's optional dependencies and are not compiled.
  - The supervisor and the desktop's Rust gain no crate.
  - On npm: `uqr` 0.1.3 (the desktop's dependency, and a dev dependency of the phone's tests), from the local store. No QR decoder package was added.
- **Seen, unrelated:** under the whole-workspace run, `binders_resume_e2e` and `pty_session`'s mid-stream attach timed out. Each passed alone. This is timing under load (the PC was shared with other lanes), not this lane's code.
- **Not built:**
  - Task 7's fixed port and Serve check: the bridge still binds port 0, so the address the phone opens is typed on the PC for now;
  - the keepalive ping;
  - push (Task 10);
  - an app lock;
  - the relay.

#### Task 7: The Tailscale transport
**Files:** `kaava-bridge/src/serve.rs` (the loopback HTTPS-behind-Serve listener, the PWA's files, a strict CSP), `tailscale.rs` (the read-only `tailscale serve status --json` check, and the command text for Copy, or Run it on the user's click); Customize → Phone's transport row.
**Tests:** binds 127.0.0.1 only (a test that lists the sockets); the command text exact; Run only on the click; "Serve isn't set up" when the check fails. **0.75 h.**

#### Task 7 as built (2026-11-27, lane `phone-tailscale`)

- **Changed from the plan: no Run it for me.** The user's rule for this lane: Kaava never runs a command that changes Tailscale, only reads. It shows the one command, with **Copy**. Question 3's "or running it only on your click" is dropped.
- **The fixed port** (`kaava-bridge/src/port.rs`):
  - The first start picks a free port at random in 20000–44999 (below Windows' dynamic range; 32 tries, then one from the OS) and saves it in `bridge-serve.json` in the state folder. Every later start binds the same port.
  - A saved port that is taken (3 tries, 150 ms apart) is replaced by a new one, which is saved. The old one is kept as `moved_from`, so the check says "Port 40000 was taken, so Kaava now uses 41234: point Serve at it again." It is cleared once the check finds Serve ready on the new port, and kept across restarts until then.
  - `--port` still overrides it for tests and saves nothing. 127.0.0.1 only, as before; `bridge.json` is unchanged.
- **The check** (`kaava-bridge/src/tailscale.rs`; `kaava-ipc/src/phone_serve.rs`, `FEATURE_PHONE_SERVE`, listed with pairing):
  - It runs exactly two commands, with fixed argvs: `tailscale status --json` and, only if Tailscale is connected with a `ts.net` name, `tailscale serve status --json`. Both are read-only status commands (tailscale.com/kb/1080/cli, tailscale.com/kb/1242/tailscale-serve). The fields read are those of `ipnstate.Status` (`BackendState`, `Self.DNSName` with its trailing dot, `CertDomains`) and `ipn.ServeConfig` (`TCP["443"].HTTPS`, `Web["<name>:443"].Handlers["/"].Proxy`, and `Foreground`).
  - Each command is bounded at 5 s, killed by its handle after that, with no window and no stdin. One check runs at a time: an ask that comes while one runs gets that one's answer.
  - **Ready** needs `https://<name>/` proxied to `http://127.0.0.1:<port>` (or `localhost`), the bridge's own port exactly.
  - Where `tailscale` is found: `tailscale.exe` on `PATH`, else `%ProgramFiles%\Tailscale\`. A test names a stand-in with `KAAVA_TAILSCALE`, read only with `KAAVA_TEST=1`. With `KAAVA_TEST=1` and no stand-in named, Tailscale is "not installed", so no test can run the real one.
  - It runs **only when asked**: the desktop sends `phone_serve` when Customize → Phone opens with Phone on, when Phone is turned on, and on **Check again**. There is no timer, nothing runs at the bridge's start, and a phone can't trigger it. The supervisor (`phone_pair.rs` `serve_check`) asks the bridge over its pipe (`serve_check` → `serve`) and answers every desktop waiting. With Phone off the answer is `off` and nothing runs. An ask that comes while the bridge is starting is sent once it is up.
  - **`phone_serve` is refused for the bridge's role** (`bridge::rule`: 113 variants, 23 taken, 90 refused).
  - The states and their words (Customize → Phone):
    - `not_installed`: "Tailscale not installed", with a **tailscale.com/download** button that opens the page in the browser (`actions.openUrl`; nothing is downloaded);
    - `not_running {backend?}`: Tailscale isn't connected, or its service didn't answer;
    - `no_name`: no MagicDNS name;
    - `not_set_up {host, command, serving?, https}`: "Serve not set up: run this once in a terminal on this PC, then Check again", then the command, `tailscale serve --bg <port>` (the docs' own form), with **Copy**. It also says what Serve sends there now, and that Tailscale may ask to turn on HTTPS certificates;
    - `ready {url, foreground}`: "Ready at https://<pc>.<tailnet>.ts.net";
    - `failed {timeout | exit | unreadable}`.
- **Pairing fills in the address:** once the check says ready, the QR's address is the Ready URL, shown with **Another address…**, which brings back the typed field (the fallback; remembered as before).
- **The bridge's origin rules** (`serve.rs`):
  - A request's `Host` must be `127.0.0.1:<port>` or `localhost:<port>`, or the PC's own `ts.net` name (optionally with `:443`) as the last check read it. The name is saved with the port, so it is let in after a restart without a check. Any other host gets 403, the page included, so a name that resolves to 127.0.0.1 (DNS rebinding) reaches nothing.
  - A page's `Origin` must equal that host, `https` for the `ts.net` name and `http` for loopback.
  - Tailscale Serve keeps the incoming `Host` for a TCP backend (`ipn/ipnlocal/serve.go`: `r.Out.Host = r.In.Host`), so the browser's `Origin` and the `Host` the bridge sees agree.
  - The CSP header is now the phone app's own policy (`apps/phone/vite.config.ts`, held to it by a test) plus `frame-ancestors 'none'`: `default-src 'none'`, with no `unsafe-inline` left.
- **The phone app is built into the bridge** (`kaava-bridge/build.rs`):
  - `prepare-supervisor.mjs` builds `apps/phone` with its own vite into `<target>/kaava-phone-web` and builds the bridge with `KAAVA_PHONE_WEB` naming that folder. Every file in it is embedded with `include_bytes!`, and any file type outside a short list fails the build.
  - Without the variable (`cargo build` or `cargo test`), only a placeholder page is embedded, which says so. If `apps/phone` has no `node_modules`, the script says so and builds the placeholder.
  - Files are served at their exact paths only, with their types, the CSP, `nosniff`, `no-referrer` and `no-cache`.
- **Tests:**
  - **`kaava-bridge/tests/serve_e2e.rs`**: the real bridge binary and the stand-in `kaava-test-fake-tailscale` (`tests/helpers/fake_tailscale.rs`), which prints `fixtures/tailscale.json`'s documented shapes and logs every argv. It checks:
    - no command at start or while idle (1.5 s each), and only the two read-only argvs after asks;
    - the exact command for the bridge's port, Ready, and one port off (the boundary) not Ready;
    - the `ts.net` name refused before a check, then let in for the page and a WebSocket upgrade (101). Six other hosts or origins get 403, including `http://` for the name, a look-alike name and another PC's name;
    - after a restart, the same port and the name still let in, with no check run;
    - a taken port picked again with `moved_from` named, kept after a restart, and cleared at Ready;
    - not installed, not connected (Serve never read), the service down, and a 20 s hang cut off at 5 s.
  - **`pairing_e2e.rs`**: the check through the real supervisor:
    - `off` with nothing run;
    - asked right as Phone turns on, and answered once the bridge is up;
    - two desktops answered by one run;
    - the role refused.
  - **Unit tests:** `tailscale.rs` (every fixture state; `null`, `{}` and blank all mean nothing served; the proxy-target boundary), `port.rs`, `serve.rs` (hosts, origins, the CSP against the app's, exact paths) and `phone_serve.rs` (the `ts.net` name rule).
  - **Contract and source tests:**
    - `kaava-ipc/tests/phone_serve_contract.rs` and `fixtures/serve_msgs.json`;
    - `bridge_contract.rs` and `bridge_role.rs` at 113 variants;
    - `bridge_source.rs`: only `tailscale.rs` starts a process, its argv comes only from `Read`, and the two argvs are unchanged.
  - **The desktop:**
    - `ui/Phone.test.tsx`: every fixture state read and look-alikes refused; asked on open and on Check again, never in 30 fake minutes; each state's words; Copy copies the exact command and sends nothing; the download link opens only on its click; Ready fills in the QR with the typed fallback; not asked with Phone off or by an older supervisor;
    - `prepare-supervisor.test.mjs`: the app's build folder and `KAAVA_PHONE_WEB`.
  - The headless phone, `apps/phone/e2e/pairing.py`, still passes against the bridge with the app built in and the new origin rules.
- **Sizes:**
  - the desktop's main JS is 183.13 KB (of 190). The `Phone` chunk went from 4.30 to 4.70 KB, and the Tailscale row is its own chunk, `PhoneServe`, at 1.71 KB (of 6 each; with the row inside it, `Phone` was 5.71);
  - the phone app is unchanged (first screen 39.11 KB of 60);
  - the bridge's release binary (`cargo build --release`, the PC shared with other lanes) is 5 677 568 bytes with the placeholder and 5 826 560 with the phone app built in (+148 992). It gains no crate, only tokio's `process` feature, already in the lock.
- **Mutants** (16, each made by hand, run against its tests, then restored; all caught. One survived the first round, "the desktop polls every 5 s", because the test faked its timers after the panel had set its own; the test now fakes them first):
  - a mutating command run instead of `serve status`, or beside the reads (`serve --bg`);
  - the wrong port served (any proxy port taken), or the wrong port in the command;
  - a non-`ts.net` origin accepted, another `*.ts.net` host accepted, `http` accepted for the name, or a look-alike name taken as the PC's;
  - the port changing across a restart, or the move forgotten at a restart;
  - a background poll in the bridge, or in the desktop;
  - the role allowed to check;
  - a check asked while the bridge starts answered `off`;
  - the CSP loosened;
  - the QR address not filled in when ready.
- **Not built:**
  - a notice outside Customize when the port moved (the check says it when the panel opens);
  - Tailscale Services (`serve get-config --all`) and Funnel, which are not used.

#### Task 8: The PWA's views
**Files:** `apps/phone/` (Vite, Preact, the service worker, the manifest), the shared folder for `status.ts`, `collisions.ts`, `collisionWords.ts`, the Peek renderer and the card's model; the workspace, session, review, collision and quota views; the offline view.
**Tests:** the views over the desktop's fixtures; the same states and chips as the desktop's (PH8's parity); "as of 14:02" with the PC asleep or unreachable; Peek stopped in the background; PH11's size. **2 h.**

#### Task 8 as built (2026-11-27, lane P-D, `companion-d`)

- **Where:** `apps/phone`, its own package and lockfile (the desktop's Preact, signals, Vite and Vitest versions; no new dependency). No shared folder was moved: `src/shared.ts` imports the desktop's pure modules where they live (`state/status.ts`, `agents.ts`, `projects.ts`, `chips.ts`, `persist.ts`, `restore.ts`, `protocol.ts`, the collision and usage words; `state/review.ts` and `ui/PeekScreen.ts` in lazy chunks), with Vite's `dedupe` keeping one Preact and one signals. The desktop's only change: main.ts's `sessionSignals` moved to `state/agents.ts`, so both sides turn a `signals` message into the status model's facts the same way.
- **The model** (`src/model.ts`, pure): the desktop's `StatusModel`, fed the events main.ts feeds it, with nothing ever on screen (the phone can't know which tab the PC shows); chips from the saved layout in the desktop's restore order (`planRestore`), then the lowest free; the channel's close never turns a session Failed. Groups: Needs you, Failed, Done, Working, the rest. Keeps each session's `rev` and the open review's `to_at` for Task 9's `based_on`.
- **The channel's messages** (`src/bridge.ts`): held to P-B's `phone_msgs.json` both ways, and every ask the phone sends is a `read` in `bridge_allow.json`. `phone_refused` and a version mismatch say the one thing to do.
- **Screens:** the workspace (groups, collisions in the radar's queue words, project rows, the quota in the forecaster's words), a session (state, the collision banner's words, the review read-only, Peek at 2 fps, one at a time, stopped in the background and when the screen closes), "PC asleep since 14:02 · as of 14:00" or "PC unreachable since", greyed. The offline summary (CP12) keeps project, chip, state and time only. A service worker keeps the shell (this origin's GETs only); a CSP of `connect-src 'self'` and nothing else. `dev.html` drives the views over an in-memory channel.
- **PH11:** first screen 29.6 KB gzip, held to 60 KB (`pnpm size`, `src/size.test.ts`); the review chunk 3.1 KB, Peek 1.7 KB (8 KB each).
- **PH8's parity:** `apps/desktop/src/phoneParity.main.test.ts`, the same messages through the real main.ts and the phone's model, every tab's chip and accessible name and every project row compared after each step. Not compared, because the phone can't know them: the tab the PC shows with its window focused (Idle there, Done on the phone), and a session gone from a later list (the PC keeps its tab, ended; the phone forgets it). *Update (robustness lane, P-D's open doubt 1):* the PC's own kills are compared now. The supervisor marks an exit Kaava caused (a Kill or a close from any client, or its stop: where the trigger feed is told) with `exited`'s `killed: true` (sent only when true; `Session::killed`), the bridge passes it on, and the phone's model reads it as the PC's `killedByUser`: Ended, never Failed. The parity test kills a working tab through main.ts's close button. Not marked: an attach after the end, and a later `sessions` list (they carry no such fact), where the phone, like a reloaded PC, says Failed for a non-zero code.

#### Task 8 as built, second round (2026-11-27, lane `phone-views`)

The first round (above) built the workspace, a session's screen, the review, Peek and the offline states. This round adds what the views still lacked for the first real pairing (H-P2), and the end-to-end run.

- **The Build Map's summary** (changed from §2.5, at the user's brief for this lane):
  - The PC: `watch_plan` and `unwatch_plan` are **reads** for the bridge's role now (`bridge::rule`; `bridge_allow.json`). The role's own rule `folder` (`server.rs` `role_allows`): a plan only for a folder some session the PC has works in (a restored one too), as Windows compares paths (`plan_watch::key_of`); any other is `not allowed for this role: folder`, and nothing is watched. An ordinary client is unchanged. **113 variants: 25 taken, 88 refused.**
  - The bridge (`relay.rs`): `watch_plan` only for the folder of a session it forwarded to this phone (else `not allowed for this role`); `plan` forwarded reduced (`plan_summary`): the title, the phases (id, name), the tasks (id, phase, name, state, owner), `dropped` and `seen_at`. Never the file, `versions`, `commits`, `changed`, `source`, a phase's goal, a task's `does`, `fits` or `after`, or the revisions; an error only as "the plan file can't be read now" with its line. `plan` is in the phone's features.
  - The phone: one `watch_plan` per project shown, by its first session's folder (`model.planFolders`), once; `unwatch_plan` when the project's last tab goes; asked again on each channel, after the list. `ui/BuildPlans.tsx` (a lazy chunk): "Phase 1/2 Storage · 1/2 done · all phases 1/3 done" (the PC's header chip, `plan.ts` `chipFacts`), then each task that needs you, works or failed, its owner's tab and that tab's state now ("S02 · Working"). The plan is checked whole by the desktop's `checkPlan`; one it can't read is said, never half-shown. A project with no plan file is left out.
- **The keepalive** (§2.3, not built in Task 6): a `ping` 25 s after the last word from the PC, only while the app is shown; no word within 10 s after it and the channel is taken as gone ("PC unreachable since"), so a PC that vanished without a last word doesn't leave the actions on. None in the background.
- **Fresh state after a reconnect** (CP7): the model forgets every `rev` at a new `welcome_phone`, so no action is offered until the PC's fresh state names it ("Waiting for the PC's fresh state…").
- **The shared modules:** `shared.ts` adds the radar's Interrupt refusal words and the composer's receipt types. The Actions chunk imports `state/composeLogic.ts` (`receiptWords`) and `state/review.ts`; the Build Map chunk `plan.ts` and `state/buildmap.ts`. The desktop is unchanged.
- **Tests:** `src/plans.test.tsx` (the asks, once, only with the feature, again on a new channel, let go; the summary over `plan_msgs.json` as the bridge sends it; no plan left out; an unreadable file with its line; a plan it can't check said); `relay.rs` (a plan watched only for a forwarded session's folder, the path boundary: case, a trailing `\`, `/`; a sibling, a parent, a child and another drive refused; the folder gone with its session; the summary only, no marker of the plan's notes, commits, parser or path); `bridge_role.rs` (`the_role_watches_a_plan_only_for_a_sessions_folder`: four other folders refused `folder` with no `plan`, the same folder in another case with a trailing separator taken, an ordinary client unchanged; the every-variant test at 25 taken, 88 refused); `bridge_contract.rs` (the reads).
- **The headless phone, end to end: `apps/phone/e2e/companion.py`** (Python Playwright, Chromium; WebKit isn't installed and wasn't downloaded). The real supervisor (`kaava-supervisor run`, `KAAVA_TEST=1`, a scratch state folder, `KAAVA_CLAUDE_PATH` the fake Claude, `KAAVA_CLAUDE_CONFIG_DIR` a scratch Claude folder), the real bridge it starts when Phone turns on, a desktop client the script plays, and the built PWA on the bridge's own origin. Any request but that origin's is refused and fails the run. It pairs by the QR's link (the six digits equal), then: the workspace with the desktop's chips; the Build Map summary from a `docs/BUILD-PLAN.json` (its notes never on the phone); a session's screen as text (Peek). The actions are Task 9's (below). Every wait is bounded (20 s; 60 s for the reconnect after Phone comes back on). Cleanup, even on a failure: the supervisor's own `stop`, then its PID; the bridge's and the fake Claudes' PIDs (from `bridge.json` and the scratch Claude folder's pid files), each killed only if its image is this run's; never by name.
- **Sizes (PH11, `pnpm size`):** the first screen 39.11 → 42.57 KB gzip (of 60; `actions.ts`, the model's additions, the keepalive); the lazy chunks: `Actions` 3.18, `BuildPlans` 1.20, `review` (the card's model, now shared by the review view and Approve's sheet) 2.48, `ReviewPanel` 3.09 → 0.84, `StartSheet` 0.98, `PeekPanel` 1.76 KB (of 8 each).
- **Not built:** the Build Map's board, its timeline and evidence on the phone; collisions' Not now (question 14); push (Task 10).

#### Task 9: The PWA's actions
**Files:** `apps/phone/src/actions/` (the sheets, `act` with `based_on`, the receipts, Open in Claude).
**Tests:** PH9 (two taps each; offline disabled; a drop mid-action says "Not sent" and doesn't retry; a draft kept and not sent on reconnect); stale refusals worded. **Mutants:** one tap enough; a queued action sent on reconnect; Approve without `seen_to`; Open in Claude with an unmatched link. **1.25 h.**

#### Task 9 as built (2026-11-27, lane `phone-views`)

- **Files:** `apps/phone/src/actions.ts` (pure: the acts, what is offered, the role's message rules, the words), `phone.ts` (the sheets, `based_on`, the answers, the deadline, the keepalive, the drafts), `model.ts` (each session's folder and its last message's receipt; the plans), `bridge.ts` (`review_refused`, `watch_plan`), `ui/Actions.tsx` (a lazy chunk: the buttons, the composer, the receipt, Approve, the sheets), `ui/App.tsx`, `styles.css`, `dev.tsx` (the dev page plays the acts); `src/actions.test.tsx`; `e2e/companion.py`.
- **What is offered** (`offered`): only what the bridge's role can do, and only where the PC's checks could take it, and only when the PC lists `bridge_role` (an older PC: no action anywhere). **Interrupt…** on a Working Claude tab; **Hold…** or **Release…** on a live Claude tab; the composer on a live Claude tab (a shell is never a recipient; Needs you: shown off, "S01 needs you: answer it in Claude first"); **Approve…** under the review the phone shows, once it came and can be read, and not while its Approve stands. **Open in Claude** as before (start from phone). Nothing else: no Send now, no Not now, no Kill, no keys.
- **Two taps each:** the button opens the sheet (nothing is sent); the sheet says exactly what will happen, in §2.6's words ("Approve S02's work? Covers its work up to 14:05 · 5 files · vitest: … · 1 risk. Kaava's own mark: nothing is committed, merged or pushed."; "Interrupt S03? Esc stops its current turn."; "Hold S03? Kaava won't type more messages to it. Its current turn continues."; a message's exact text, "To S02 only." and what Kaava will do with it; "Cancel the message to S02? It waits on the PC and hasn't been typed."); its own button is the second tap, and sends the one act. A second confirm sends nothing; Cancel sends nothing.
- **`based_on`, always:** Approve `{ review, rev: window.to_at }` of the review the sheet showed (the bridge sends it as `seen_to`); every other act `{ state, rev }`, the session's rev when the sheet opened. **Stale:** a sheet whose session moved on before the second tap (a new rev, or a newer review) turns its button off and says "S03 changed since you opened this: close it and look again"; a confirm then is refused on the phone, unsent, in the PC's words. The PC's own refusals: `review_refused stale` "S02 did more since you looked: open its review again.", `unknown` "The PC no longer has the review you saw: open it again.", `act_refused stale` "S03 changed since you looked: check it before trying again.", `not_connected`, `not_allowed`, and the role's `error` "Not allowed from the phone."
- **A message** (§2.6, question 8): the composer keeps a draft per session (in memory only: CP12 keeps no prompt in storage; it survives a dropped channel and is never sent by a reconnect); **Message…** only when the role's rules pass (`messageRefusal`: not empty; no leading `/`, `!` or `#`, after white space, held to `bridge_msgs.json`'s cases; at most 64 KB; no control character); the act is `compose { id: "phone-<act>", to: [one], text, hold: true }`. Its receipts show on the session's screen in the composer's own words ("Your last message: Held: working · sends when idle", "Delivered"), with **Cancel it…** (`cancel_held`, two taps) while it waits.
- **Hold** has no reply of its own, so the phone asks `list` right after the act (the same connection, in order): `SessionInfo.held` says whether it was taken.
- **The answers:** `reviewed` "Approved at 14:06: Kaava's own mark. Nothing was committed, merged or pushed."; `interrupted` "Esc typed into S03: its turn stops."; `interrupt_refused` in the radar's words; a message's first receipt. **No answer in 10 s:** "No answer from the PC in 10 seconds. Check S03 before trying again." **A drop with the act in flight:** "Not sent: the PC didn't answer. Check S03 before trying again." Never retried, never queued.
- **Offline and before fresh state:** every button off, with "Actions come back once the PC is connected." or "Waiting for the PC's fresh state…"; the asks open nothing; nothing is sent.
- **Start from phone** is the earlier lane's (off by default, two taps, rate-limited, "Started from phone (device)"); this lane runs it end to end through the real channel.
- **Tests:**
  - `src/actions.test.tsx` (21): the acts exactly `phone_msgs.json`'s; the role's message rules over `bridge_msgs.json`'s cases with their boundaries (a `/` that isn't first; 64 KB and one byte more); `review_refused` parsed whole and nothing like it; what is offered (a shell, Needs you, no role); two taps for Interrupt, Hold (then `list`), a message and its cancel, Approve; Cancel sends nothing; the PC's refusals in words; a stale sheet refused here and by the bridge; offline and before fresh state: off and unsent; a drop mid-action: "Not sent", nothing sent on the reconnect, the draft kept; the 10 s answer bound at 9 999 ms and 10 000 ms; the keepalive at 25 s, its 10 s bound, none in the background.
  - `e2e/companion.py` (12 checks, the real supervisor, bridge and fake Claude, through the encrypted channel only): **Interrupt** of a Working tab, two taps, one Esc (the fake says `interrupted` once); **Hold**, a message to the held tab (held: on hold), its **Cancel** (never typed), **Release**; a **message** to an idle tab, typed exactly, its receipt Delivered, and `/clear` never offered; **Approve, stale on the PC:** the PC's frames to the phone are held back by Playwright's WebSocket route (queued in order, never changed) while the transcript grows, so the Approve reaches the PC on the review the phone saw, and the PC refuses it ("S02 did more since you looked"), the desktop seeing no mark; then the fresh review approved and the desktop's mark seen; **a drop with the act in flight:** "Not sent", the phone reconnects, and the fake saw no second Esc; **the PC unreachable** (Phone turned off): "PC unreachable since 14:02 · as of 14:02", greyed, actions off, then Phone on: live, actions on; **start from phone:** no button while the setting is off, then on: two taps, "Started from phone (Test phone)", the 4th start in 10 minutes refused with its time, off: the button gone; no request beyond the bridge's origin.
- **Mutants** (hand-made, each run against its tests, then restored; no `cargo mutants`):
  - the phone, 19, all caught (one survived the first round, "Approve without the review shown", and the test now checks the button stays away while the review is asked for, and for one it can't read): an act without `based_on`; a command shown as allowed; a message to a tab that needs you allowed; a stale Approve sheet confirmed; a stale state sheet confirmed; one tap enough; an act in flight sent again on reconnect; a drop mid-action not said; actions on while the PC is unreachable; actions before the fresh state (revs kept across channels); the keepalive never giving up; a ping in the background; Hold without its `list`; the draft lost on a drop; no answer waited for forever; Approve without the review shown; a plan watched without the feature; a plan not let go; a half-read plan shown;
  - the PC, 8, all caught: the bridge watching a plan for any folder, the plan's notes reaching the phone, the parser's words reaching the phone (`relay.rs`'s tests); the supervisor taking the role's `watch_plan` for any folder (`bridge_role.rs`); **a stale Approve accepted** (`marks.rs`'s `seen_to` ignored: `review_marks.rs` and the headless e2e); **start from phone while its setting is off** (`phone_start_e2e.rs`); **the rate limit ignored** (`phone_start_e2e.rs` and the headless e2e); Send now through the role (`relay.rs`).
- **Not built:** Interrupt and Hold on the collision banner's own row on the phone (they are on the session's screen); "Not now" (question 14); Send now and messages to many (question 8); an app lock (question 10); push (Task 10).

#### Task 10: Web Push from the PC
**Files:** `kaava-bridge/src/push.rs` (VAPID, RFC 8291, the host allow-list), the service worker's `push` and `notificationclick`; the words from Task 3.
**Tests:** RFC 8291's own test vector; the allow-list (an endpoint elsewhere is refused, no connection made); Minimal words equal the preview; a revoked device gets none; coalescing. **1 h.**

#### Task 10 as built (2026-11-27, lane `phone-push`)

- **Changed from the plan: the supervisor sends, not the bridge.** The push goes through the supervisor's one HTTP client (`notify/egress.rs`), beside ntfy and the webhook, so there is still exactly one HTTP client in Kaava. The bridge has none: `tests/egress_source.rs` now also holds `crates/kaava-bridge/src` and its manifest to that (no `reqwest`, no hyper client, its only outward connection the loopback one to the supervisor). The plan's `kaava-bridge/src/push.rs` is `kaava-supervisor/src/notify/webpush.rs` (the crypto) and `phone_push.rs` (the hub).
- **The protocol** (`kaava-ipc/src/phone_push.rs`, `FEATURE_PHONE_PUSH`, only with `state.db`; fixtures `phone_push_msgs.json`):
  - `phone_push { op: state | subscribe | unsubscribe, subscription?, device? }` (one message in place of §4.2's `push_subscribe` and `push_unsubscribe`; every struct `deny_unknown_fields`), answered `phone_push { key, on, refused?: host | shape | device | store }`. `key` is the PC's VAPID public key, the phone's `applicationServerKey`.
  - **A new rule, `own`** (`bridge::rule`): the phone sends `phone_push` as it is, but the bridge passes it on only from a channel whose handshake proved a paired device (`ready` and `Channel::device`), rebuilt with that device; the phone's own `device` never goes on. The supervisor takes it from the bridge's role only ("comes through the bridge only" for anyone else), and the role's rule `device` needs one of its shape. **116 variants: 26 taken (18 reads, 7 acts, 1 own), 90 refused.**
  - `phone_push_test { device_id }` (Send test): the desktop's alone, refused for the role. `DeviceInfo.push { since, last? }` (present while a subscription is kept) in `phone_devices`; `pair_refused` gains `no_push`.
- **The subscription** is kept only for a device that is paired now, only for an endpoint `https` on port 443 to a push service on `push_host_ok`'s list (`*.push.apple.com`, `fcm.googleapis.com`, `updates.push.services.mozilla.com`, `*.notify.windows.com`), no user or password, at most 1024 bytes, with a P-256 point of 65 bytes and a 16-byte auth secret. Plain `http://127.0.0.1` only in a test process (`state::guard::test_mode`, `KAAVA_TEST=1`), for the stand-in push service. It is checked again at every send. Stored sealed in `phone_push` (**migration 0017, step 16**), each row DPAPI-wrapped on its own (`kaava-phone-push-v1:<device id>`); the VAPID private key in `phone_vapid` (`kaava-phone-vapid-v1`), made at the first ask.
- **The send** (`phone_push.rs`): the trigger feed's Done, Needs you (after 60 s) and Failed, as ntfy and the webhook. **Minimal only**: the payload is `{"title":"Kaava","body":"App · S02 Done","session":7}` (`PushPayload`; the words from `levels::message` at Minimal, `words.rs`'s, the same as `osNotify.ts`'s), nothing else exists to send: the hub builds it from the project's folder name and the desktop's chip, never files, tests, titles or prompts. Encrypted per RFC 8291 (`aes128gcm`, one record, a fresh P-256 key and 16-byte salt per try), signed per RFC 8292 (ES256 JWT, `aud` the endpoint's origin, 12 hours, `sub` a no-reply address), `TTL: 3600`, `Urgency: high` for Needs you and Failed. Per device, the channels' rate (one per project per 2 minutes, 30 an hour; a repeat dropped, never queued); 3 tries with the channels' backoff, stopped if the device goes or Phone turns off meanwhile. A 404 or 410 from the push service deletes the subscription ("turn alerts on again on the phone"). Summary and Detailed are not offered for Web Push (the lock screen shows it; ntfy and the webhook have them).
- **Off is zero:** no HTTP client, no trigger sink and no task while the `phone` setting is off or no device has a subscription (`Hub::running`).
- **Revoke and Unpair all** delete the device's subscription row in the same transaction as the device (`state/phone.rs`), and the hub forgets it at once: nothing is pushed after. Unpair all deletes the VAPID key too, so the phone's next ask gets a new key; the phone drops a kept browser subscription of another key and subscribes again.
- **The phone** (`apps/phone`): `src/alerts.ts` (strict parsing, the three messages, `#session=<n>`), the lazy `ui/Alerts.tsx`:
  - In Safari's tab or an in-app browser (no `display-mode: standalone`, no `navigator.standalone`, or no `PushManager`, service worker or `Notification`): exactly "Add to Home Screen to get alerts", no switch.
  - Installed: **Turn on alerts**. `Notification.requestPermission()` is called only in that tap's handler, never on load; then `pushManager.subscribe` with the PC's key, then `phone_push { op: subscribe }` over the channel. Denied: "Notifications are blocked for Kaava in Settings." **Turn off** drops the browser's subscription and tells the PC. Off while the channel is down.
  - `public/sw.js`: `push` shows the payload's title and words only (bounded), tagged per session; a payload it can't read still shows "Kaava / Something changed: open Kaava" (iOS needs a notification for every push). `notificationclick` tells an open window the session (`kaava-open`), or opens `./#session=<n>`; the app opens that session once the PC names it. The CSP is unchanged.
- **The desktop** (`ui/Phone.tsx`, `ui/phonePair.ts`): each paired phone says "Alerts on since 14:23 · last sent 14:25" (or "· failed 14:26: HTTP 403") or "Alerts off (turn them on in the Kaava app on the phone)", with **Send test** only for a phone with alerts on and a supervisor that lists `phone_push`.
- **Tests:**
  - `notify/webpush.rs`: **RFC 8291's own Appendix A example**, byte for byte, and its decryption; a fresh salt and key each time; a changed byte or another auth secret doesn't open; one record's bound (3993 bytes taken, 3994 refused); the VAPID JWT verified ES256 for the endpoint's origin; the endpoint rules (eight hosts and schemes refused, the test loopback only with `test`); the keys' shapes.
  - `state/phone.rs`: sealed, never plain on disk, only for a paired device, a row moved to another device doesn't open, Revoke and Unpair all delete, a new VAPID key after Unpair all.
  - `kaava-bridge` `relay.rs`: refused before the handshake and with no proven device, the phone's device word replaced, never inside `act`, nothing queued, Send test refused, the answer forwarded.
  - **`tests/phone_push_e2e.rs`**: the real supervisor process, the fake Claude, two paired devices, a stand-in push service on 127.0.0.1. Seven refusals with **0 connections** to the push service (three hosts, two key shapes, no subscription, an unpaired device), from the desktop's connection and from the role without a device; Phone off: nothing pushed, Send test `off`; on: a Done reaches both devices, the VAPID JWT checked (ES256, the key the phone was given, the origin, `exp` ≤ 24 h), the body opened with the browser's keys: exactly the words and the session, no marker (typed in the prompt, in the folders) and no word plain in the body; the 410 device's subscription deleted; the rate's boundary (a second Done in the project dropped, another project's sent); Send test's words; **Revoke: nothing pushed after**, `no_device`, a revoked device can't subscribe; the endpoint and keys plain in none of `state.db`, its WAL, `-shm` or `supervisor.log`.
  - `egress_source.rs` (the bridge has no client), `bridge_contract.rs` and `bridge_role.rs` (116), `phone_push_contract.rs`, `server_contract.rs`.
  - The PWA: `src/swPush.test.ts`, `src/alerts.test.tsx` (no permission or subscribe at mount, exactly one each at the tap; the tab's note; the messages; offline; Turn off; an old key's subscription replaced, a refused subscribe tried once more), `bridge.test.ts`, `size.test.ts`. The desktop: `ui/Phone.test.tsx`.
  - **Headless Chromium** (Playwright, `channel="chromium"`: the installed build's new headless mode, as the default headless shell reports notifications denied; WebKit isn't installed and wasn't downloaded):
    - `apps/phone/e2e/push_sw.py`: the built app on 127.0.0.1, pushes delivered by the DevTools protocol (`ServiceWorker.deliverPushMessage`): the fixture's words, a marker field never shown, the plain notification for a payload it can't read, a tap telling the page its session.
    - `apps/phone/e2e/push_e2e.py`, **the whole chain**: the real supervisor, bridge and fake Claude, the PWA paired by the QR link and made to look installed, `PushManager.subscribe` stood in for by a subscription to a Python stand-in push service with keys the script made. No permission ask before the tap; the desktop shows alerts on; a Done gives one POST whose VAPID the script checks and whose body it opens with **its own RFC 8291 decryptor (Python `cryptography`, first checked against the RFC's example)**: exactly `{"title":"Kaava","body":"App · S01 Done","session":1}`; that plaintext delivered to the worker shows the notification, and its tap opens App · S01; Send test's POST; after Revoke, no POST in 3 s (shown able to fail without the Revoke).
- **Mutants** (hand-made, each run against its tests, then restored; no `cargo mutants`):
  - **Rust, 29; 28 caught.** The crypto: the two public keys swapped in RFC 8291's key info; no padding delimiter; a fixed salt (it survived the first round, as a fresh sender key still changed the body, and the test now checks the salt and the key each); `aud` the whole endpoint; `exp` beyond 24 hours. The hosts: any host ending in `push.apple.com`; plain `http` to any host in a test; another port on a push service; a 15-byte auth secret; the host list skipped at subscribe. The store: Revoke leaving the subscription's row; the subscription kept plain; one kept for a device that isn't paired. The bridge: a subscription from a channel whose handshake isn't complete; **from an unpaired channel** (no device); the phone's own device word passed on; `phone_push` made a read (sent as it is); Send test taken from the role. The supervisor: **a prompt or file text in the payload** (the tab's folder in the words); **an unencrypted payload**; **a revoked phone still pushed** (the hub's copy kept); the subscription taken from a non-bridge connection; the role's `device` rule skipped; the rate ignored; a 410 keeping the subscription; **a second HTTP client outside `egress.rs`**, in the supervisor and in the bridge. The survivor, "the hub's paired check skipped", is held by the store's own check (`push_set` keeps nothing for a device that isn't paired, its mutant caught above): two layers, each enough.
  - **The PWA and the desktop, 21; 20 caught:** **the permission asked on load**; subscribing before the permission is granted; a prompt-like field shown beside the words; a tap opening no session, or another one; the Add-to-Home note missing in Safari's tab; an unreadable push showing nothing; the PC asked without the feature; a subscription sent with extra fields; Turn off not telling the PC; the pairing fragment or junk read as a session; a tapped session opened before the PC names it; the PC's answer parsed with an extra field; an old key's subscription reused; a refused subscribe not retried; Send test for a phone with alerts off, or with an older supervisor; a refusal not said; a push of any shape accepted. The survivor, the button's own `!live` check removed alone, is equivalent: the push state is cleared on a drop, so the button is off anyway, and the send refuses too.
- **Sizes:** the phone's first screen 42.57 → 43.13 KB gzip (of 60), the `Alerts` chunk 1.41 KB (of 8); the desktop's main JS 184.16 KB (of 190), the `Phone` chunk 5.09 KB (of 6), main CSS 46.29 KB (of 50).
- **New crates: none.** The supervisor now uses `p256` 0.13 (`ecdh`, `ecdsa`: RFC 6979 signatures), `hkdf` 0.12, `aes-gcm` 0.10, `sha2` 0.10 and `base64` 0.22, all already in the lock for the bridge (RustCrypto, MIT or Apache-2.0); `ecdsa`, `rfc6979`, `hmac` and `signature` were in the lock as `p256`'s. `Cargo.lock` changes only the supervisor's dependency list. **The cost:** `kaava-supervisor.exe` (`--profile release-supervisor`, the same shared target before and after, not clean, the PC shared with other lanes) 16 494 080 → 16 899 584 bytes (**+405 504, 0.39 MiB**); the build took 2 min 49 s before and 3 min 33 s after, which is not a clean measurement. The bridge and the desktop's Rust gain nothing.
- **Not built:** Summary and Detailed for Web Push; quiet hours for it; a desktop toast when a push fails; the real phone (H-P3: a push on the lock screen) and WebKit.

#### Task 11: Customize → Phone on the desktop
**Files:** `apps/desktop/src/ui/Phone.tsx` (a lazy chunk): the switch (off by default), the transport row, **Pair a phone** (the QR, the code, the timer, the SAS sheet), the device list (last seen, Revoke, Unpair all), the push level and its preview; the ended card's **Open in Claude**.
**Tests:** off by default; the chunk not loaded until opened; the QR's URL with the secret in the fragment only; the SAS sheet's words; Revoke's confirmation; PH1's bundle budget. **1 h.**

#### Task 12: Gates, docs and the hands-on rounds
PH1–PH12, 4 rounds alternated; DESIGN §7 and §13 (the companion); `docs/ROADMAP.md`; "As built" notes.
- **H-P1 (with the user's OK):** one real Claude session with Remote Control on, about 2 prompts in an excluded `%TEMP%\kaava-claude-tests` folder. It checks the link's shape, whether it's stable, and the lost-session pickup.
- **H-P2, the first pairing:** a real phone; the QR, the SAS, Pair; Revoke and pair again.
- **H-P3, a real phone test:**
  - on Wi-Fi, then on cellular data through Tailscale: the workspace, a review, Approve, a message with its receipts, Interrupt, Hold, Peek, Open in Claude;
  - the PC put to sleep: "PC asleep", actions disabled; then woken;
  - a push on the lock screen in Minimal words.

**1.5 h** (+ about 1 h of measuring wall clock, + the user's time for H-P1 to H-P3).

### Part 3, Pro: the relay (after the Pro decision)

#### Task R1: The relay server
**Files:** `crates/kaava-relay/` (rooms, WSS, forwarding, the PC-offline notice, rate limits, CP10's storage, no logging of frames); a container file.
**Tests:** forwarding only within a room; a credential for another room refused; rate limits; memory per connection; nothing written but the account, credentials and counters. **2 h.**

#### Task R2: The relay transport
**Files:** `kaava-bridge/src/relay.rs` (outbound WSS, reconnect with backoff, the PC's routing id), `apps/phone/src/channel/relay.ts`; the QR's relay hint.
**Tests:** the same channel tests as Task 6 through a local relay; reconnect after a network drop; "PC unreachable" from the relay's notice. **1 h.**

#### Task R3: The account and device credentials
**Files:** Customize → Phone's sign-in (PC only), `kaava-bridge/src/account.rs` (the session in the key store), credentials minted per device and revoked with it; the entitlement check at the relay.
**Tests:** a phone never signs in; Revoke revokes at the relay; sign-out stops the relay transport and leaves Tailscale working. **1 h.**

#### Task R4: The static origin and the privacy page
**Files:** the PWA's build for the static host (separate from the relay), the reproducible build and its published hashes, a draft privacy page (what the relay and the push services learn; no telemetry).
**Tests:** two clean builds give the same hashes; the CSP allows only the relay. **0.75 h.**

#### Task R5: Relay security and load
PH5–PH7 through the real relay binary; 100 rooms, each with a PC and 2 phones, idle and working; the relay's byte log (PH10). **1 h.**

#### Task R6: Deploy and the away-from-home round (H-P4)
Hosting, the domain, the deploy, and the real phone on cellular data with no Tailscale. **0.75 h** (+ the user's hosting and domain decisions).

---

## 7. Size, order and parallel work

| Task | What | Agent hours | Depends on | Lane |
|---|---|---|---|---|
| 1 | egress, levels, preview | 1.5 | — | P-A |
| 2 | ntfy, webhook | 1 | 1 | P-A |
| 3 | trigger feed | 0.75 | — | P-A |
| | **Part 1 (B4), free** | **3.25** | | |
| 0 | baseline, phone spike | 0.75 | **H-P0** | P-B |
| 4 | supervisor side | 1.25 | — | P-B |
| 5 | `kaava-bridge` | 1.5 | 4 | P-B |
| 6 | pairing, channel | 2 | 0 (the fallbacks) | P-C |
| 7 | Tailscale transport | 0.75 | 5, 6 | P-C |
| 8 | PWA views | 2 | 4's fixtures | P-D |
| 9 | PWA actions | 1.25 | 6, 8 | P-D |
| 10 | Web Push | 1 | 3, 6 | P-C |
| 11 | Customize → Phone | 1 | 6's pairing messages | P-D |
| 12 | gates, docs, hands-on | 1.5 (+ ~1 h wall clock) | all; **H-P1–H-P3** | last |
| | **Part 2 (companion over Tailscale), free** | **13** | | |
| R1 | relay server | 2 | the Pro decision | P-R |
| R2 | relay transport | 1 | R1, 6 | P-R |
| R3 | account, credentials | 1 | R1 | P-R |
| R4 | static origin, privacy page | 0.75 | 8 | P-R |
| R5 | relay security, load | 1 | R2, R3 | P-R |
| R6 | deploy, H-P4 | 0.75 | all R | last |
| | **Part 3 (relay), Pro** | **6.5** | | |
| | **Total** | **≈ 22.75** (free 16.25, Pro 6.5) | | |

- **Four parallel worktrees for the free part:**
  - **P-A**, notifications: 1 → 2, with 3 beside them;
  - **P-B**, the PC side: 0 → 4 → 5;
  - **P-C**, crypto and transport: 6 → 7 → 10;
  - **P-D**, the phone: 8 → 9, then 11.

  With four agents, about 5 agent hours elapse before Task 12. The relay is one lane after the decision, about 4 hours elapsed with two agents (R1 and R4 at once).
- **Part 1 is useful alone** (ntfy on the phone), and the companion needs only its Task 3. Part 2 can start with Tasks 0, 4 and 8 before Part 1 is done.
- **Merge friction:** `messages.rs` and its fixtures (append-only blocks, as before); `server.rs`'s hello; `compose.rs`'s role rule; one `state.db` migration (numbered at merge); the shared state modules moved into a folder both apps import (one move, in Task 8, with the desktop's tests unchanged).

**Human checkpoints:**
- **H-Q:** the questions below, before Task 4.
- **H-P0:** the phone spike (Task 0), about 20 minutes on the user's phone.
- **H-P1:** the Remote Control recording, about 2 real prompts, only with the user's OK and the plugin cost stated first.
- **H-P2:** the first pairing, on a real phone.
- **H-P3:** the real phone test: home Wi-Fi, cellular data through Tailscale, the PC asleep, push on the lock screen.
- **Pro:** the Pro decision and pricing (question 1), a domain and hosting, then H-P4 away from home with no Tailscale.
- **Measuring windows:** Tasks 0 and 12 need a quiet PC (about 1 h each), serialized with the other plans' measuring.

---

## 8. Risks

1. **The App Store question.** A PWA needs no store review, which is one reason it comes first. A native app later would face Apple's review of an app that controls another computer (remote-desktop-style apps are allowed, but review is unpredictable), plus a paid developer account and a second codebase. *Mitigation:* the PWA proves the design first; native only if the PWA falls short (CP11); the relay and the protocol don't change for it.
2. **PWA push on iOS.** Web Push works only for a web app added to the Home Screen, since iOS 16.4 (WebKit, 2023-02-16). Every push must show a notification. Apple's handling of Home Screen web apps in the EU changed in early 2024, when it was first removed in a beta and then restored. Safari's storage rules have evicted website data before (home-screen apps count their own days of use). *Mitigation:* Task 0 checks on the user's phone; ntfy (Task 2) as the fallback channel; the app works without push (live view only); a native app is the last resort.
3. **Tailscale dependence.** The free path needs Tailscale on both devices, MagicDNS and HTTPS certificates on, and a `tailscale serve` set-up. That means another account, a third party in the path (its coordination server sees the devices), and machine names in the public certificate logs. *Mitigation:* the content is end-to-end over the top of it, so Tailscale sees no Kaava content; the pairing sheet states the certificate-log warning; the relay is the alternative; a self-hosted relay is free; plain LAN comes with a native app.
4. **The code-origin caveat.** A web app is only as trustworthy as the host that serves its code. *Mitigation:* the user's own PC serves it on the free path; on the relay path, a separate static host, reproducible builds, and published hashes; said plainly in the opt-in text.
5. **A stolen, unlocked phone.** It can take the five actions. *Mitigation:* none of them is destructive (Approve is a mark, Hold and Release reverse, a message waits for the turn's end with receipts, Interrupt stops a turn); every one needs two taps; Revoke on the PC drops it within 1 s; the optional app lock (question 10).
6. **The Remote Control link's shape changes,** or claude.ai stops picking up lost sessions. *Mitigation:* the strict pattern offers nothing rather than a wrong link; H-P1 pins it to a version; the lost-session pickup is shown as "may continue on claude.ai", never promised.
7. **The phone's state drifts from the PC's.** *Mitigation:* the same `status.ts` and the parity test (PH8); `based_on` on every action.
8. **Battery and data on the phone.** *Mitigation:* the bridge's coalescing (PH3), Peek at 2 fps only while shown, no keepalive in the background, push for the rest.
9. **New crates and a new binary** (`snow`, an HTTP client, a TLS stack, P-256 for VAPID). *Mitigation:* measured before they're added (question 13); in the bridge's own binary, so the desktop's and the supervisor's sizes don't move.
10. **The relay costs money to run** before anyone pays. *Mitigation:* it is small (forwarding only), it waits for the Pro decision, and the free path doesn't need it.

## 9. Deferred

| What | Why | Where |
|---|---|---|
| Answering a permission dialog or a question from the phone | Remote Control's job; MC2 forbids keys into a dialog | not planned (Remote Control) |
| Terminal input, a key row, Live mode | the composer's checks are the only typing path | not planned |
| Git from the phone | N16, S1 | not planned |
| Closing or isolating a tab from the phone | they need the PC's preview and checks | later, if asked, each as a confirmed action through its existing message. Starting and resuming: built ("Decided 2026-11-27: start from phone") |
| "Not now" on a collision, "Send now", messages to many | kept on the PC for v1 (questions 8 and 14) | after H-P3 |
| The Build Map's board, the timeline, the brief on the phone | read-only and possible, but not the first need | after H-P3 (the Build Map's summary: built, Task 8) |
| Plain LAN without Tailscale | no secure context in a browser | a native app |
| Native iOS and Android apps | App Store review, a second codebase | if the PWA falls short |
| Waking the PC from the phone | Wake-on-LAN doesn't cross the tailnet or the relay simply | not planned |
| Several PCs on one phone | one PC first; the device list already allows it | later |
| Telegram and email (B4) | after ntfy and the webhook (the review plan's question 10) | Part 1's follow-up, about 1 h each |

---

## Questions for the user

Each has a recommended answer. The plan follows it until told otherwise.

1. **Pro pricing.** *Yours to set.* The plan assumes one flat monthly price per account, with no per-device or per-message metering, because metering would make the relay count and keep more. Build the relay only after the free path has been in use for a while.
2. **Is the relay self-hostable?** *Recommended: yes.* Publish its code under the app's MIT licence as one binary or container. What's paid is the hosted convenience. It costs little, because the relay holds nothing worth protecting. It's also the best proof that the relay can't read anything.
3. **Tailscale as the recommended free path,** with Kaava showing the `tailscale serve` command to copy, or running it only on your click. *Recommended: yes.* It gives a real HTTPS certificate, goes direct on your Wi-Fi, and needs no Kaava server. Its cost is a Tailscale account and machine names in the public certificate logs, which the pairing sheet states.
4. **Plain LAN without Tailscale only in a later native app.** *Recommended: yes.* A browser can't run the app securely from a bare LAN address.
5. **The bridge as a separate process,** started by the supervisor only while Phone is on, with the subset enforced by the supervisor. *Recommended: yes.* Off is then truly zero, and the network code stays out of the supervisor.
6. **What the live view shows:** the review card, titles and Peek, as on the PC, over the encrypted channel; push and the offline summary at Minimal. *Recommended: yes.* The alternative, Summary only on the phone, hides what you'd need to decide on Approve.
7. **Push straight from the PC through Web Push,** with Apple's, Google's or Mozilla's push service carrying ciphertext. *Recommended: yes.* ntfy and the webhook stay for people without the PWA.
8. **Messages from the phone:** one recipient, waiting for the turn to end, no slash, `!` or `#` commands, and no Send now. *Recommended: yes.* Messages to many and Send now stay on the PC for v1.
9. **Open in Claude** uses the session's own Remote Control link, read from its screen. Kaava never turns Remote Control on, and keeps the last link sealed so an ended or lost session still opens on claude.ai. *Recommended: yes,* with H-P1 (about 2 real prompts, the plugin cost stated first) to confirm the link's shape.
10. **An app lock on the phone** (Face ID or fingerprint to open). *Recommended: optional, off by default.* Revoke on the PC is the answer to a lost phone, and no action is destructive.
11. **The relay sign-in on the PC only;** the phone gets its credential from the PC. *Recommended: yes.* Orca asks for a sign-in on the phone; Kaava doesn't need one.
12. **What the relay keeps:** the account, routing credentials, monthly counts; IP addresses only for 24 hours, for abuse; no content (it has none). *Recommended: yes.*
13. **New crates** (`snow`; an HTTP client and TLS for push and the relay; P-256 for VAPID; a QR encoder in the desktop's lazy chunk), measured as the notification plugin was. *Recommended: accept each if the bridge's clean build grows ≤ +10 s and its binary ≤ +2 MB;* the desktop and the supervisor don't grow.
14. **Collisions on the phone are read-only** (with Interrupt and Hold), and Not now stays on the PC for v1. *Recommended: yes.*
15. **The free and Pro line:** everything but the hosted relay is free: pairing, Tailscale, Web Push, the PWA, ntfy and the webhook. *Recommended: yes,* as the open-core note says.

**Decided 2026-11-27** (the user, answering the list): every question takes its recommended answer, except Q1 (pricing), which the user asked for help with. **Proposed, not final:**
- **Free:** everything local, plus the companion over Tailscale.
- **Pro:** $5 a month or $48 a year. It covers the hosted relay, push from anywhere, and later encrypted sync.
- **Founding supporters:** $36 a year, locked for life, for the first few hundred.
- **Team (later):** about $12 a seat a month.
- **No metering.** Until the relay exists, a sponsors page.

**The basis:** the relay only forwards ciphertext, so its cost is pennies a user a month. Termius Pro is about $10 a month (Team $20 a seat). Tailscale's paid personal tier is reported at about $5 a month (unconfirmed).

---

## Decided 2026-11-27: start from phone

**The user (2026-11-27):** "If a session crashes or something… is there any way to start a new session within a project from your phone? … technically right now there's no way to start a new local session from your phone." CP3 refused it. This adds a tightly limited "start from phone": two actions, behind a setting of their own, off by default.

### The design

**Two actions, nothing more.**
1. **New session in a project.** The phone picks one of the PC's projects (an open binder, by id) and optionally one of the user's launch profiles (by id). The PC builds the command itself: exactly `claude`, resolved as a desktop "New Claude tab" resolves it (`agents/claude/adapter.rs` `resolve`, through `programs::spawn_spec_profiled`), in the binder's primary folder. Optionally **isolated**: `claude --worktree <name>`, built only by `worktree.rs` (`SessionManager::spawn_isolated_with`), the name Kaava's own (`kaava-s<NN>`, no words from the phone). A profile sets environment variables only, as on the PC; absent, the project's default applies, as for a desktop start.
2. **Resume an ended or crashed Claude session.** Phase 1's click-only Resume, `claude --resume <id>` (built only in `resume.rs`), chosen by session id from the PC's own list: `resume_check` first, then `resume_agent` in `ResumeMode::Resume`, which runs the checks again under its spawn (linked, a transcript, no live writer, its folder). Never Fork, never Choose, never `--continue`. The new tab is linked from its start; on the desktop it goes right after the old one, which turns "Before · " with its last screen and Dismiss, as the PC's own Resume does, and the brief is the old tab's as before.

**The phone sends ids and one switch.** Never a path, a command, an argument or an environment value: only ids from lists the PC sent it.

**The setting:** "Allow starting sessions from my phone" (`phone_start`: `on` | `off`, absent is off), in `set_setting`'s allow-list and in `load_state`'s settings. Distinct from Phone on/off (`phone`). The bridge's role can't change it (`set_setting` is refused for the role, as before). It is read again at every start, so turning it off holds at once; each phone that asked for the options is told at once.

**The protocol** (`crates/kaava-ipc/src/phone_start.rs`; `FEATURE_PHONE_START = "phone_start"`, listed only with `state.db`; fixtures `phone_start_msgs.json`):
- `start_options` (a read) → `start_options { on, binders: [{ id, name, folder, isolate? }], profiles: [{ id, name }], resumable: [{ session_id, conversation_id, folder }] }`, at once and again to that connection on each change of the setting. Off: `on: false` and empty lists. `binders` are the open ones; `isolate` says the folder is in a git repository; `resumable` are the ended Claude tabs whose Resume checks pass now; a profile is its id and name only, never a variable.
- `start_session { binder_id, profile_id?, isolated?, device }` and `resume_session { session_id, device }`: each a struct with `deny_unknown_fields`, so any other field, at any level (beside the ids, or inside `device`), makes the message no message. `device { id, name }` is the bridge's, from its own device list (the plaintext test channel names one, "Test phone"; Task 6's channel will name the paired device); whatever the phone put there is replaced. The supervisor takes them from `role: "bridge"` only (anything else: `error` "a start from the phone comes through the bridge only").
- `phone_started { session, from? }`: the reply, and the same to every desktop that loaded its state (not the bridge), which makes the tab.
- `start_refused { reason: off | not_allowed | unknown_binder | unknown_profile | folder_missing | not_isolated | rate_limited | not_resumable | failed, session_id?, retry_at?, resume? }`.
- `SessionInfo.started_from { device, at }` (optional, additive): "Started from phone (device)".
- **Inside the phone channel:** `act { based_on: { kind: options, rev }, msg: start_session }`, `rev` the count of `start_options` the bridge forwarded on this channel (a new `BasedKind::Options`); `act { based_on: { kind: state, rev }, msg: resume_session }`, the session's own rev.

**The allow-list** (`bridge::rule`, still an exhaustive `match`): `start_options` is a **read**; `start_session` and `resume_session` are **acts**. Everything else stays as it was: 16 reads, 7 acts, 65 refused (with the Codex lane's `agents` and `spawn_agent` and the Build Map's three M2 messages, merged 2026-11-27), 88 variants in `bridge_allow.json` and the every-variant tests. The role's own rule adds one check: a start needs a device of its shape (1 to 64 of `A-Z a-z 0-9 - _ .`; a name of 1 to 64 bytes, no control character), else `not allowed for this role: device`.

**The bridge** (`relay.rs`) passes a start on only when: the channel's handshake is complete and it names a device; the supervisor connection is live (never queued); the last `start_options` said `on`; `rev` is current; the binder id is one the list named, the profile one it named or "Your environment", `isolated` only where offered; a Resume only for a session the list named resumable, on its current rev. It rebuilds the message from its typed fields with the channel's device. It forwards `start_options`, `phone_started` and `start_refused`; `phone_started` bumps the new session's rev as `spawned` does. `phone_start` is in the phone's features.

**The supervisor** (`kaava-supervisor/src/phone_start.rs`; `server.rs`'s own block): the checks in order, each with its refusal: the setting (off: nothing else is looked at, nothing written); the device; the binder (open, known) and its folder; the profile; for isolated, a repository; then **the rate limit**, at most 3 starts (new or resumed) per device per 10 minutes (a sliding window in memory, checked and taken under one lock, so two at once can't both take the last; `retry_at` says when the next may go); then the spawn, under the spawns' guard, through the same calls a desktop click makes. Every start that got that far is **recorded**: a row in `phone_starts` (migration **0012, step 11**: when, kind `start` | `start_isolated` | `resume`, the device's id and name, the binder or the ended tab, the new tab's key, `started` or `failed`; the newest 500 kept), and the tab's `started_from`, restored from those rows after a relaunch.

**Parity:** `claude` starts exactly as typed: no flag but the adapter's own `isolate_args` or `resume_args`, which the parity guard already holds to `worktree.rs` and `resume.rs`. Kaava never edits Claude's config and never turns Remote Control on. If the user's own settings turn Remote Control on at startup, the new tab's link reaches the phone through the existing sealed remote-link path (`watch_links` → `remote_link`) once Claude prints it, and the phone shows **Open in Claude**.

**The PC must be awake:** no wake-on-LAN (§9). The Kaava window needn't be open: the supervisor spawns the session itself, and the desktop makes its tab when it next connects (the session is in its list).

**The phone** (`apps/phone`): **New session** on a project row (and a row for each of the PC's projects with no tab), **Resume…** on an ended Claude session the PC names, both only while the PC says the setting is on. Each opens the **confirm sheet** (a lazy chunk, `StartSheet.tsx`), which says exactly what will run (`claude`, `claude --worktree kaava-s<NN>` or `claude --resume <id>`) and where, with the profile and Isolated choices for a new session; its own button is the second tap. Then the PC's answer in words, or "No answer from the PC: check its tabs before trying again" if the channel drops with the act in flight: never retried, never queued. Turned off on the PC while a sheet waits for its second tap: the sheet goes. **Open in Claude** shows on a session's screen for a link of the strict shape (`starts.ts` `remoteLinkOk`, held to the PC's cases).

**The desktop:** Customize → **Phone…** (only with the feature; a lazy chunk, `ui/Phone.tsx`): the one switch, off by default, and what it allows in plain words. A tab started from the phone carries a **Phone** mark, "Started from phone (device)" as its title and accessible name, and never takes the window's tab away.

### Gates

| # | Gate | Budget | How |
|---|---|---|---|
| SP1 | **Off by default** | with the setting off (absent), a start and a Resume are refused `off`; 0 sessions, 0 `claude.exe` under the supervisor, 0 audit rows; the options are empty; on then off again holds at once | `tests/phone_start_e2e.rs` (the real supervisor, the fake Claude) |
| SP2 | **Only three argvs** | the fake Claude's own argv is exactly `[claude]`, `[claude, --worktree, kaava-s<NN>]` or `[claude, --resume, <uuid>]` | the same, reading `fake-claude argv:` |
| SP3 | **No smuggling** | a folder, a command, arguments, an environment, a program or a mode, beside the ids or inside the device, is no message (bridge and supervisor); look-alike ids are unknown; a start from the desktop's connection or without a device is refused; none of them spawns or counts | `phone_start_contract.rs`, `relay.rs`'s fuzz, `kaava-bridge/tests/phone_start_e2e.rs` (a stand-in supervisor records every frame: only the canonical start, byte for byte), `phone_start_e2e.rs` |
| SP4 | **The rate limit** | a device's 4th start in 10 minutes refused with `retry_at` = the first + 10 min; another device's taken; the boundary: 1 ms before the window, refused; at it, taken | `phone_start.rs` unit test, `phone_start_e2e.rs` |
| SP5 | **The record** | one `phone_starts` row per start, in order, with its device and the new tab's key; `started_from` on the reply, on the desktop's `phone_started`, and on the restored tabs after a relaunch | `phone_start_e2e.rs` |
| SP6 | **The setting is the desktop's** | `set_setting phone_start` (and `phone`) from the bridge's role: `not allowed for this role`, nothing written | `phone_start_e2e.rs`, `bridge_role.rs` (every variant) |
| SP7 | **Two taps, never retried** | the first tap sends nothing; the second exactly one act of ids; a second confirm nothing; Cancel nothing; a drop says so and nothing is sent on reconnect | `apps/phone/src/starts.test.tsx` |
| SP8 | **Weight** | the phone's first screen within 60 KB, the sheet's chunk within 8 KB; the desktop's main JS within K7's 190 KB, the Phone chunk within 6 KB | `pnpm size`, `pnpm k7` |

### As built (2026-11-27, lane `phone-start`)

- **Files:** `crates/kaava-ipc/src/phone_start.rs` (types; `messages.rs` holds only the variants and `SessionInfo.started_from`), `bridge.rs` (the rule's lines, `BasedKind::Options`), `fixtures/phone_start_msgs.json`, `bridge_allow.json` (+3), `tests/phone_start_contract.rs`; `crates/kaava-supervisor/src/phone_start.rs` (the limiter, the options, the two starts, the record), `server.rs` (its own block: the messages, the setting's push, the desktops told), `session.rs` (`set_started_from`, the restore), `state/records.rs` (the setting), `state/migrations/0012_phone_starts.sql`, `tests/phone_start_e2e.rs`; `crates/kaava-bridge/src/relay.rs` (the acts, the device, the forwards), `channel.rs` (`Channel::device`), `phone.rs`, `tests/phone_start_e2e.rs`; `apps/phone/src/starts.ts`, `model.ts`, `phone.ts`, `ui/App.tsx`, `ui/StartSheet.tsx`, `styles.css`, `starts.test.tsx`; `apps/desktop/src/phoneStart.ts`, `ui/Phone.tsx`, `protocol.ts`, `main.ts`, `ui/Customize.tsx`, `ui/mount.tsx`, `phoneStart.main.test.ts`.
- **Sizes:** the phone's first screen 30.27 → 32.76 KB gzip (of 60), `StartSheet` 0.96 KB (of 8); the desktop's main JS 179.95 → 180.31 KB (of 190), the `Phone` chunk 0.70 KB (of 6).
- **The security tests:** `kaava-supervisor/tests/phone_start_e2e.rs` (the real supervisor, the fake Claude, a desktop and a `role: "bridge"` connection: off refused and nothing spawned or recorded; the role can't set `phone_start` or `phone`; on then off holds; the desktop's own connection, a missing or malformed device, seven smuggled fields, a field inside the device, six look-alike binder ids, an unknown profile, a closed binder and an unknown session all refused with nothing started; the three argvs from the fake's own report; a live tab never resumed; the 4th start refused with `retry_at`, another device's taken; four audit rows in order; `started_from` on the reply, the desktop's message and the restored tabs after a relaunch); `kaava-bridge/tests/phone_start_e2e.rs` (the real bridge binary with the test-only plaintext channel: a stand-in supervisor records that of 23 fuzzed acts only the canonical start reached it, byte for byte, with the channel's device; with a real in-process supervisor and no state database, the phone told `on: false` and both starts refused, nothing started); `relay.rs`'s unit tests and its fuzz (13 fields at four levels, look-alike tags and types: a refusal, or exactly the canonical start); `phone_start_contract.rs`; `bridge_contract.rs` and `bridge_role.rs` (88 variants: 23 taken, 65 refused); `phone_start.rs`'s limiter test (the boundary at the window); `apps/phone/src/starts.test.tsx`; `apps/desktop/src/phoneStart.main.test.ts`. Every wait is bounded (15 or 30 s).
- **Mutants (34, all caught; two survived the first round, "a live tab resumable" and "a closed binder started", and the e2e test was given a check for each):** the setting ignored; a start from the desktop's connection taken; no device check in the role; a device of any shape; unknown fields taken; a 4th start in the window; one limit for every device; the window kept 1 ms longer; Resume as a Fork; words added to the worktree name; no audit row; no `started_from`; `started_from` not restored; the desktop not told; the bridge allowed `set_setting`; options sent while off; a live tab resumable; a closed binder started; the setting's change not pushed; the phone's own device sent on; any binder id sent on; a stale sheet taken; isolated where not offered; a Resume of any session; a start while off on the PC; one tap enough; buttons while off; a lost act sent again on reconnect; any link opened; a folder sent with a start; a second confirm sending again; a phone start taking the window's tab; no mark on the tab; the switch on by default.
- **The merge with main** (the Codex lane's `SessionInfo.agent`, `agents`, `spawn_agent`): every literal carries both fields; `started_from` is boxed, since with both fields `ServerMsg` passed clippy's `large_enum_variant` bound in the backlog's queue (the wire is unchanged).
- **The merge with main at 74001bf** (the M2 Build Map, the robustness fixes): `exited.killed` carried through the relay; `StartRefusal` joins the strict refusals and the start messages' structs ignore a later field (`tests/forward_compat.rs`); migration 0012 still free.
- **Seen, unrelated:** under a whole-workspace run, `repo::watch`'s two storm tests and `pty_session`'s mid-stream attach timed out once each; each passed alone (timing under load, no code of this lane).
- **Not built:** a list of the audit's rows on the desktop (they are in `state.db`); a desktop toast when a phone starts a tab; starting a shell from the phone; the device list itself (Task 6: until it exists, only the test channel names a device, so no real phone can start anything yet).
