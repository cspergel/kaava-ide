// The change-request and mockups protocol, as the desktop reads it (docs/plans/
// 2026-11-29-change-requests-and-mockups.md, §3 and §5; crates/kaava-ipc/src/cos.rs, plan.rs,
// mockups.rs; the shared fixture crates/kaava-ipc/fixtures/cos_change_msgs.json). The contract
// only (task CM-A0): the types and the words of each enum, no reader, no view. Imported by no
// chunk yet, so nothing of it is in any bundle (K7); the lazy chunks that show it (CM-B) import
// the types from here.
//
// - **Additive:** every field below is optional on the wire (absent when empty), so a desktop from
//   before reads each message as before; the supervisor lists FEATURE_COS_CHANGES and
//   FEATURE_MOCKUPS only with `cos`.
// - **Words:** an enum's word this build doesn't know is `unknown` (`other` for a report's kind),
//   never guessed. The refusals are strict: one this build doesn't name refuses the message.
// - **Judgements:** the scores are the reviewers' and the lead's, each criterion 1-5 with its
//   reason, labelled "judged", never a gate by itself; totals on the wire, a client divides.

export const FEATURE_COS_CHANGES = 'cos_changes';
export const FEATURE_MOCKUPS = 'mockups';

// ---- The plan (§3.1; FEATURE_COS_CHANGES) ----

export const TASK_STATES = ['not_started', 'working', 'needs_you', 'in_review', 'done', 'failed', 'reopened', 'cancelled', 'unknown'] as const;
export type TaskStateV2 = (typeof TASK_STATES)[number];
export const TASK_KINDS = ['build', 'design_pass', 'unknown'] as const;
export type TaskKind = (typeof TASK_KINDS)[number];
export const CHANGE_KINDS = ['feature', 'design', 'scope_cut', 'other', 'unknown'] as const;
export type ChangeKind = (typeof CHANGE_KINDS)[number];
/** The plan says replanning, applied or declined; `sent` is the client's own (the composer's receipt); `waiting`, the supervisor's. */
export const CHANGE_STATES = ['sent', 'replanning', 'waiting', 'applied', 'declined', 'unknown'] as const;
export type ChangeState = (typeof CHANGE_STATES)[number];

export interface Resplit {
  from: string;
  into?: string[];
}
/** The task fields a change adds (each absent when empty). */
export interface TaskChangeFields {
  rev?: number;
  changes?: string[];
  split_from?: string;
  split_into?: string[];
  mockups?: string[];
  kind?: TaskKind;
  why?: string;
}
export interface PlanChange {
  id: string;
  at?: string;
  kind?: ChangeKind;
  summary?: string;
  rev?: number;
  state?: ChangeState;
  reopened?: string[];
  added?: string[];
  cancelled?: string[];
  resplit?: Resplit[];
  mockups?: string[];
  record?: string;
}
/** `plan.changes`, `phases[].spec_rev`, and the frontier's two additions. */
export interface PlanChangeFields {
  changes?: PlanChange[];
}
export interface FrontierChangeFields {
  cancelled?: string[];
  waits_on_cancelled?: { id: string; on: string }[];
}

// ---- Report lines (§3.4) ----

export const CHANGE_REPORT_KINDS = ['change_plan', 'change_notified', 'rescout', 'change_applied', 'look_question', 'feasibility'] as const;
export type ChangeReportKind = (typeof CHANGE_REPORT_KINDS)[number];
export const NOTIFY_HOWS = ['stopped', 'finishing', 'rebriefed', 'unknown'] as const;
export type NotifyHow = (typeof NOTIFY_HOWS)[number];

export interface Criterion {
  name: string;
  /** 1-5. */
  score: number;
  reason?: string;
}
/** A report line's fields for the new kinds (beside `ReportLine`'s own, state/cosView.ts). */
export interface ChangeLineFields {
  change?: string;
  rev?: number;
  reopened?: string[];
  added?: string[];
  cancelled?: string[];
  resplit?: Resplit[];
  unaffected?: number;
  design_pass?: boolean;
  tickets?: { ticket: string; how: NotifyHow }[];
  sections?: string[];
  screen?: string;
  mockup?: string;
  criteria?: Criterion[];
  gaps?: string[];
}

// ---- Reviews: the Look row and the scores (§3.5, "Decided 2026-11-29") ----

export const SCORE_AXES = ['look', 'usability', 'unknown'] as const;
export type ScoreAxis = (typeof SCORE_AXES)[number];
export const LOOK_VERDICTS = ['matches', 'close', 'differs', 'no_shot', 'unknown'] as const;
export type LookVerdict = (typeof LOOK_VERDICTS)[number];

export interface ReviewScore {
  axis: ScoreAxis;
  screen: string;
  criteria?: Criterion[];
}
export interface LookNote {
  severity: 'high' | 'medium' | 'low' | 'unknown';
  area?: string;
  text: string;
  ticket?: string;
}
export interface LookPair {
  screen: string;
  mockup?: string;
  mockup_found: boolean;
  shot?: string;
  shot_found: boolean;
  verdict: LookVerdict;
  notes?: LookNote[];
  more?: number;
}
/** `CosReview.scores` and `CosReviews.look`. */
export interface ReviewChangeFields {
  scores?: ReviewScore[];
}
export interface ReviewsChangeFields {
  look?: LookPair[];
}

// ---- A goal's additions (FEATURE_COS_CHANGES, FEATURE_MOCKUPS) ----

export interface SpecRev {
  rev: number;
  at?: string;
  change?: string;
  frozen?: { rev: number; path: string; edited?: boolean }[];
  gaps?: number[];
}
export const MISMATCH_KINDS = ['counts', 'no_ack', 'spec_before_ack', 'unknown'] as const;
export type MismatchKind = (typeof MISMATCH_KINDS)[number];
export interface ChangeEntry extends Omit<PlanChange, 'state'> {
  state: ChangeState;
  mismatches?: { kind: MismatchKind; list?: string; said?: number; found?: number; ids?: string[] }[];
}
export interface ScoreTotal {
  axis: ScoreAxis;
  total: number;
  criteria: number;
}
export interface LookHistory {
  screen: string;
  at: number;
  rev?: number;
  verdict: LookVerdict;
  notes: number;
  scores?: ScoreTotal[];
}
export interface GoalChangeFields {
  spec_rev?: SpecRev;
  changes?: ChangeEntry[];
  dangling_changes?: { task: string; change: string }[];
  look_history?: LookHistory[];
}

// ---- The project's mockups and shots (§3.3; FEATURE_MOCKUPS) ----

export const MOCKUP_KINDS = ['png', 'jpeg', 'webp', 'gif', 'svg', 'html', 'unknown'] as const;
export type MockupFileKind = (typeof MOCKUP_KINDS)[number];
export interface MockupEntry {
  screen: string;
  file: string;
  current?: boolean;
  added?: string;
  change?: string;
  source?: string;
  superseded_by?: string;
  kind: MockupFileKind;
  bytes: number;
  w?: number;
  h?: number;
  missing?: boolean;
}
export interface ShotEntry {
  screen?: string;
  ticket?: string;
  file: string;
  at?: number;
  w?: number;
  h?: number;
  before_mockup?: boolean;
}
export interface CosStateMockupFields {
  mockups?: MockupEntry[];
  mockups_error?: { line?: number; message: string };
  shots?: ShotEntry[];
}

// ---- The inbox, image reads and Capture (§3.6, §3.7, §5; FEATURE_MOCKUPS) ----

export const INBOX_REFUSALS = ['too_large', 'too_many', 'wrong_type', 'not_found', 'unreadable'] as const;
export const INBOX_STATES = ['staged', 'copied', 'unknown'] as const;
export const IMAGE_REFUSALS = ['outside_roots', 'too_large', 'not_found', 'wrong_type'] as const;
export const CAPTURE_REFUSALS = ['not_local', 'outside_project', 'not_allowed', 'no_edge', 'timed_out', 'failed'] as const;

export type MockupsClientMsg =
  | { type: 'inbox_stage'; project: string; from: { path: string } | { bytes: string }; name: string }
  | { type: 'inbox_remove'; id: string }
  /** `path` as `cos`, `inbox_staged` or `captured` named it (a capture: `capture:<id>`). */
  | { type: 'image_read'; project: string; path: string }
  | { type: 'capture_allow'; project: string; origin: string }
  | { type: 'capture'; project: string; target: { url: string } | { file: string }; w: number; h: number; screen?: string }
  | { type: 'capture_hand'; id: string };
export const MOCKUPS_CLIENT_TYPES = ['inbox_stage', 'inbox_remove', 'image_read', 'capture_allow', 'capture', 'capture_hand'] as const;

export type MockupsServerMsg =
  | {
      type: 'inbox_staged'; project: string; name: string; id?: string; path?: string; sha256?: string; bytes?: number; kind?: MockupFileKind; w?: number; h?: number;
      refused?: (typeof INBOX_REFUSALS)[number];
    }
  | { type: 'inbox_state'; project: string; entries?: { id: string; name?: string; state: (typeof INBOX_STATES)[number]; copied_to?: string }[] }
  | { type: 'image'; project: string; path: string; mime?: string; data?: string; text?: string; w?: number; h?: number; refused?: (typeof IMAGE_REFUSALS)[number] }
  | { type: 'captured'; project: string; id?: string; at?: number; w?: number; h?: number; screen?: string; refused?: (typeof CAPTURE_REFUSALS)[number] };
export const MOCKUPS_SERVER_TYPES = ['inbox_staged', 'inbox_state', 'image', 'captured'] as const;
