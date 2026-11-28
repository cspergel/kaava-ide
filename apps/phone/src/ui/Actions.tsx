// The phone's actions (its own chunk; the phone companion plan, §2.6 and Task 9): on a session's
// screen the buttons the bridge's role can take there (actions.ts `offered`), the composer with its
// draft, the last message's receipt, and Approve under the review; and each one's confirm sheet,
// which says exactly what will happen before its own button, the second tap.
//
// Nothing here acts on the first tap. While the PC can't be reached, or before its fresh state came
// after a reconnect, every button is disabled and says why. The words are the PC's own: the review
// card's model (state/review.ts), the composer's receipts (state/composeLogic.ts).
import type { WorkspaceView, PhoneSession } from '../model';
import type { ActionSheet as Sheet, Phone } from '../phone';
import { messageRefusal, offered } from '../actions';
import { receiptWords } from '../../../desktop/src/state/composeLogic';
import { parseReview, reviewView } from '../../../desktop/src/state/review';

/** Why nothing can act now, or null: it can. */
function notNow(v: WorkspaceView, s: PhoneSession): string | null {
  if (v.link.kind !== 'live') return 'Actions come back once the PC is connected.';
  if (s.rev === undefined) return 'Waiting for the PC’s fresh state…';
  return null;
}

export function SessionActions({ phone, s, v }: { phone: Phone; s: PhoneSession; v: WorkspaceView }) {
  const o = offered(s, v.features);
  const off = notNow(v, s);
  const draft = phone.drafts.value.get(s.id) ?? '';
  const refusal = o.message?.ok ? (draft === '' ? null : messageRefusal(draft)) : null;
  if (!o.interrupt && !o.hold && !o.message && !s.message) return null;
  return (
    <section class="actions" aria-labelledby="s-actions">
      <h3 id="s-actions">Actions</h3>
      {off ? <p class="note">{off}</p> : null}
      <div class="act-row">
        {o.interrupt ? (
          <button type="button" class="act" disabled={off !== null} onClick={() => phone.askInterrupt(s.id)}>
            Interrupt…
          </button>
        ) : null}
        {o.hold === 'on' ? (
          <button type="button" class="act" disabled={off !== null} onClick={() => phone.askHold(s.id, true)}>
            Hold…
          </button>
        ) : o.hold === 'off' ? (
          <button type="button" class="act" disabled={off !== null} onClick={() => phone.askHold(s.id, false)}>
            Release…
          </button>
        ) : null}
      </div>
      {o.message ? (
        <div class="composer">
          <label for={`msg-${s.id}`}>Message {s.tab}</label>
          <textarea id={`msg-${s.id}`} rows={3} value={draft} onInput={(e) => phone.setDraft(s.id, e.currentTarget.value)} />
          <p class="note" data-why>
            {!o.message.ok ? o.message.why : refusal ?? 'To this tab only. Kaava waits for its turn to end; commands stay on the PC.'}
          </p>
          <button type="button" class="act" disabled={off !== null || !o.message.ok || draft === '' || refusal !== null} onClick={() => phone.askMessage(s.id)}>
            Message…
          </button>
        </div>
      ) : null}
      {s.message ? (
        <p class="receipt" data-receipt={s.message.state}>
          Your last message: {receiptWords(s.message)}
          {s.message.state === 'held' && v.features.includes('compose') ? (
            <>
              {' '}
              <button type="button" class="act" disabled={off !== null} onClick={() => phone.askCancel(s.id)}>
                Cancel it…
              </button>
            </>
          ) : null}
        </p>
      ) : null}
    </section>
  );
}

/** Approve, under the review the phone shows (only once it came, and not while it stands). */
export function ApproveButton({ phone, s, v }: { phone: Phone; s: PhoneSession; v: WorkspaceView }) {
  const r = phone.review.value;
  if (!r || r.session !== s.id || !parseReview(r.raw)) return null;
  if (s.reviewed) return <p class="note">Reviewed: nothing came since your Approve.</p>;
  const off = notNow(v, s);
  return (
    <button type="button" class="act go" disabled={v.link.kind !== 'live'} title={off ?? undefined} onClick={() => phone.askApprove(s.id)}>
      Approve…
    </button>
  );
}

/** "Covers its work up to 14:05 · 5 files · Tests 877 passed · 1 risk": the review the sheet approves. */
function approveFacts(raw: Record<string, unknown>, tab: string, phone: Phone): string {
  const r = parseReview(raw);
  if (!r) return 'This review could not be read.';
  const rv = reviewView(r, { name: tab, chipOf: (id) => phone.model.chipOf(id), clock: phone.clock });
  const parts = [`Covers its work up to ${phone.clock(r.window.to_at)}`];
  if (rv.changes.summary) parts.push(rv.changes.summary);
  if (rv.checks?.[0]) parts.push(rv.checks[0].text);
  parts.push(rv.risks.length === 0 ? 'no risks found' : `${rv.risks.length} ${rv.risks.length === 1 ? 'risk' : 'risks'}`);
  return parts.join(' · ');
}

function words(sheet: Sheet, phone: Phone): { title: string; lines: string[]; go: string } {
  switch (sheet.kind) {
    case 'approve':
      return { title: `Approve ${sheet.tab}'s work?`, lines: [approveFacts(sheet.review, sheet.tab, phone), 'Kaava’s own mark: nothing is committed, merged or pushed.'], go: 'Approve' };
    case 'interrupt':
      return { title: `Interrupt ${sheet.tab}?`, lines: ['Esc stops its current turn.'], go: 'Interrupt' };
    case 'hold':
      return sheet.on
        ? { title: `Hold ${sheet.tab}?`, lines: ['Kaava won’t type more messages to it. Its current turn continues.'], go: 'Hold' }
        : { title: `Release ${sheet.tab}?`, lines: ['Kaava may type a message that waits for it.'], go: 'Release' };
    case 'message':
      return { title: `Message ${sheet.tab}`, lines: [`To ${sheet.tab} only.`, sheet.when], go: `Send to ${sheet.tab}` };
    case 'cancel':
      return { title: `Cancel the message to ${sheet.tab}?`, lines: ['It waits on the PC and hasn’t been typed.'], go: 'Cancel the message' };
  }
}

export function ActionSheet({ phone, sheet, v }: { phone: Phone; sheet: Sheet; v: WorkspaceView }) {
  const live = v.link.kind === 'live';
  const confirming = sheet.at.step === 'confirm';
  const stale = confirming && phone.sheetStale();
  const w = words(sheet, phone);
  const after = v.sessions.get(sheet.session)?.message;
  return (
    <div class="sheet" role="dialog" aria-modal="true" aria-labelledby="sheet-title" data-sheet={sheet.kind}>
      <h2 id="sheet-title">{w.title}</h2>
      {sheet.kind === 'message' ? <pre class="sheet-cmd" data-text>{sheet.text}</pre> : null}
      {w.lines.map((l) => (
        <p key={l} class="sheet-what">
          {l}
        </p>
      ))}
      {stale ? <p class="note sheet-stale">{sheet.tab} changed since you opened this: close it and look again.</p> : null}
      <p class="sheet-state" role="status" aria-live="polite">
        {sheet.at.step === 'sending' ? 'Sent to the PC…' : sheet.at.step === 'done' || sheet.at.step === 'refused' ? sheet.at.words : ''}
        {sheet.kind === 'message' && sheet.at.step === 'done' && after ? ` ${receiptWords(after)}.` : ''}
      </p>
      <div class="sheet-buttons">
        {confirming ? (
          <button type="button" class="act go" disabled={!live || stale} onClick={() => phone.confirm()}>
            {w.go}
          </button>
        ) : null}
        <button type="button" class="act" onClick={() => phone.closeSheet()}>
          {confirming ? 'Cancel' : 'Close'}
        </button>
      </div>
    </div>
  );
}
