// The composer's words and its field's logic (the controller plan, M1.3): the Modes' templates,
// the receipt row's words, the groups, and what only the open field does (Mode, To, Send). Only the
// lazy chunks import it (ui/Composer.tsx, ui/Start.tsx, ui/ReviewCard.tsx), so none of it is in the
// main bundle (K7; scripts/k7.mjs); state/compose.ts keeps the composer's signals and what the main
// bundle calls (summon, Ask for changes, a Start chip, the receipts). Evaluating this module gives
// the composer its field's logic (`giveComposeLogic`): every composer has it from then on.
import { composeMsg, MAX_RECIPIENTS, type ReceiptReason } from '../compose';
import { claudeTabs, newId, giveComposeLogic, type ComposeCore, type ComposeLogic, type Group, type Mode, type Receipt, type Sources } from './compose';
import type { SessionState } from './status';

export const MODES: readonly Mode[] = ['ask', 'plan', 'delegate', 'review', 'relay'];
export const MODE_LABEL: Record<Mode, string> = { ask: 'Ask', plan: 'Plan first', delegate: 'Delegate', review: 'Review', relay: 'Relay' };

/**
 * The session name Relay's template leaves for the user (a placeholder: Send is refused until it is
 * replaced).
 */
export const RELAY_NAME = '‹session name›';

/** Each Mode's words, before and after the user's (MC4; the user's to change). */
export const TEMPLATES: Record<Mode, { before: string; after: string }> = {
  ask: { before: '', after: '' },
  plan: { before: 'Plan this first and wait for my go-ahead before editing: ', after: '' },
  delegate: { before: 'Split this into tasks and use subagents; keep `docs/BUILD-PLAN.md` current: ', after: '' },
  review: { before: 'Review ', after: " for correctness, security and tests; don't edit." },
  // M3.4: for a session Kaava didn't start. The one tab it goes to passes it on with Claude's own
  // cross-session messaging; Kaava never posts to that session's inbox itself.
  relay: { before: `Use cross-session messaging to tell @${RELAY_NAME}: `, after: '' },
};

/** Relay's note under the field. */
export const RELAY_NOTE = "For a session Kaava didn't start: this tab passes it on with Claude's cross-session messaging (Claude Code 2.1.234 or later). Kaava only types to this tab.";

/** `text` with Mode `from`'s template swapped for `to`'s (see state/compose.ts's notes). */
export function applyMode(text: string, from: Mode, to: Mode): string {
  const f = TEMPLATES[from];
  const t = TEMPLATES[to];
  const intact = text.startsWith(f.before) && text.endsWith(f.after) && text.length >= f.before.length + f.after.length;
  const words = intact ? text.slice(f.before.length, text.length - f.after.length) : text;
  return t.before + words + t.after;
}

/**
 * A Start chip's placeholder left in the text (`‹what to build›`, state/playbooks.ts): Send is
 * refused until the user's words replace it.
 */
export const PLACEHOLDER = /‹[^‹›\n]{1,40}›/;

export const GROUP_LABEL: Record<Group, string> = { all: 'All Claude tabs', idle: 'All idle', working: 'All working' };

/**
 * A message held for a new folder's tab at Claude Code's trust dialog: the user answers it in the
 * tab (Kaava never does), and the message is typed at the prompt after it.
 */
export const TRUST_WAIT = 'Waiting: trust this folder in the Claude tab first · sends once Claude is at its prompt';
/** The same message when Claude exited at that question (the folder not trusted). */
export const CANCELLED_UNTRUSTED = 'Cancelled: Claude ended at its trust question (the folder was not trusted) · nothing was sent';

/** The receipt row's words for a state and reason ("Held: working · sends when idle"). */
export function receiptWords(r: Receipt): string {
  const why: Record<ReceiptReason, string> = {
    not_claude: 'not a Claude tab', ended: 'ended', no_session: 'gone', not_linked: 'not linked to a conversation',
    starting: 'still starting', no_bracketed_paste: "can't take a paste", needs_you: 'needs you first', working: 'working',
    settling: 'changing state', draft: 'you have a draft there', typing: 'you were typing there', command_to_many: 'a command goes to one tab only',
    already_holding: 'another message waits for it', watch_only: 'Watch only', client_gone: 'the window closed',
    on_hold: 'on hold · Release on its tab', not_working: 'not working',
    trust_folder: 'Claude asks whether to trust this folder',
  };
  const reason = r.reason ? why[r.reason] : '';
  switch (r.state) {
    case 'sent': return 'Sent';
    case 'delivered': return 'Delivered';
    case 'started': return 'Started';
    case 'not_seen': return 'Sent · not seen in the transcript';
    case 'cancelled': return r.reason === 'trust_folder' ? CANCELLED_UNTRUSTED : 'Cancelled';
    case 'held':
      if (r.reason === 'trust_folder') return TRUST_WAIT;
      return r.reason === 'working' ? 'Held: working · sends when idle' : `Held: ${reason} · sends when it can`;
    case 'skipped': return `Skipped: ${reason}`;
  }
}

/** The tabs of group `g`, by the status model's states. */
export function groupTabs(src: Sources, g: Group): number[] {
  const want: Partial<Record<Group, SessionState>> = { idle: 'idle', working: 'working' };
  return claudeTabs(src)
    .filter((f) => g === 'all' || src.states.value.get(f.id)?.state === want[g])
    .map((f) => f.id);
}

const logic: ComposeLogic = {
  blocked({ c }: ComposeCore) {
    if (!c.ready.value) return 'The supervisor can’t take messages';
    if (c.awaitingTab.value) return 'The new Claude tab is starting…';
    if (c.to.value.length === 0) return 'Pick who it goes to';
    if (c.mode.value === 'relay' && c.to.value.length > 1) return 'A relay goes through one tab';
    if (applyMode(c.text.value, c.mode.value, 'ask').trim().length === 0) return 'Nothing to send yet';
    const left = PLACEHOLDER.exec(c.text.value);
    if (left) return `Replace ${left[0]} with your words first`;
    return null;
  },
  setMode({ c }, m) {
    c.text.value = applyMode(c.text.peek(), c.mode.peek(), m);
    c.mode.value = m;
    // Relay: the session name selected, so typing replaces it.
    const at = m === 'relay' ? c.text.peek().indexOf(RELAY_NAME) : -1;
    if (at >= 0) c.caret.value = [at, at + RELAY_NAME.length];
  },
  add({ c, src }, session) {
    if (c.to.peek().includes(session) || c.to.peek().length >= MAX_RECIPIENTS) return;
    if (!claudeTabs(src).some((f) => f.id === session)) return; // only Claude tabs, never a shell
    c.to.value = [...c.to.peek(), session];
    c.group.value = null;
    c.confirming.value = false;
  },
  remove({ c }, session) {
    c.to.value = c.to.peek().filter((s) => s !== session);
    c.group.value = null;
    c.confirming.value = false;
  },
  groupOf: ({ src }, g) => groupTabs(src, g),
  pick({ c, src }, g) {
    c.to.value = groupTabs(src, g);
    c.group.value = g;
    c.confirming.value = false;
  },
  submit({ c, src, send }) {
    if (c.blocked.peek() !== null || !send) return false;
    const recipients = c.to.peek();
    if (recipients.length > 1 && c.group.peek() === null && !c.confirming.peek()) {
      c.confirming.value = true;
      return false;
    }
    c.confirming.value = false;
    // A run step's own id (state/compose.ts `next`), once: the next message is a new one.
    const id = c.next ?? newId();
    c.next = null;
    const receipts = new Map<number, Receipt>();
    const typed: number[] = [];
    for (const r of recipients) {
      if (src.watchOnly(r)) receipts.set(r, { state: 'skipped', reason: 'watch_only' });
      else typed.push(r);
    }
    c.sent.value = { id, receipts, text: c.text.peek() };
    if (typed.length > 0) send(composeMsg.compose(id, typed, c.text.peek(), true));
    c.text.value = applyMode('', 'ask', c.mode.peek());
    return true;
  },
};

giveComposeLogic(logic);
