// The desktop's pure modules, the phone's one door to them (the phone companion plan, §2.10 and
// CP11): imported from apps/desktop/src where they live, never copied, so a session is "Needs you"
// on the phone exactly when the PC's status model says so (PH8). Only pure modules come through
// here: no DOM glue, no Tauri, no xterm.js (PeekScreen.ts imports xterm.js's types only).
export { StatusModel, countsLine, titleWords, LOST_WORD } from '../../desktop/src/state/status';
export type { SessionState, SessionView, StatusView, StatusEvent, ProjectRowView, QueueItem, Glyph } from '../../desktop/src/state/status';
export { AGENTS, sessionSignals } from '../../desktop/src/state/agents';
export type { SessionSignals } from '../../desktop/src/state/agents';
export { Projects, folderKey, folderName } from '../../desktop/src/state/projects';
export type { ProjectInfo, ProjectKey } from '../../desktop/src/state/projects';
export { chipFor, chipColour } from '../../desktop/src/state/chips';
export { parseLayout } from '../../desktop/src/state/persist';
export { planRestore } from '../../desktop/src/restore';
export type { SavedTabs } from '../../desktop/src/restore';
export { parseServerMsg } from '../../desktop/src/protocol';
export type { ServerMsg, ClientMsg, SessionInfo, SignalsMsg, StateMsg } from '../../desktop/src/protocol';
export { applyCollision, NO_COLLISIONS, BANNER } from '../../desktop/src/state/collisions';
export type { Collisions, Collision, CollisionServerMsg } from '../../desktop/src/state/collisions';
export { bannerFor, queueItems, fileName, refusedWords as interruptRefusedWords } from '../../desktop/src/state/collisionViews';
export { bannerWords } from '../../desktop/src/state/collisionWords';
export type { BannerWords } from '../../desktop/src/state/collisionWords';
export { isReviewed } from '../../desktop/src/review';
export type { ReviewMark, ReviewServerMsg } from '../../desktop/src/review';
export { segment, clock } from '../../desktop/src/state/usage';
export { checkUsage } from '../../desktop/src/usage-check';
export type { UsageState } from '../../desktop/src/usage';
export { minimal, needsYou, toolOk } from '../../desktop/src/osNotify';
export type { ReceiptState, ReceiptReason } from '../../desktop/src/compose';
