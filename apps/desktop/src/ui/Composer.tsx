// The composer (the controller plan, M1.3; DESIGN §3's team message field), in its own chunk: the
// main bundle holds only its state (state/compose.ts), the strip's "Message team" and the key;
// this module and composer.css load the first time it is summoned (ui/mount.tsx).
//
// - Summoned only: Message team, Ctrl+Shift+Enter (appkeys.ts), or Start (M1.4). While open it owns
//   input (the gold frame; the strip says "Typing goes to the team · Esc returns here"); Enter
//   sends and closes; Shift+Enter is a new line; Esc gives the keyboard back to the terminal.
// - It sits under the stage, never over a terminal (DESIGN §3): a terminal that needs input stays
//   in view.
// - To: chips in terminal-chip colours; + opens the picker (the project's Claude tabs with their
//   state words, then the groups). Mode: a visible template the user can edit (MC4). Nothing is
//   sent but on the user's Enter or ➤.
// - The receipt row: each recipient's chip, name and receipt; a held one can be cancelled or sent
//   now. It stays, the field closed, until the field is summoned again or it is dismissed. One
//   held at Claude Code's trust dialog (a new folder's tab) says so and offers **Show that tab**
//   (the dialog is the user's to answer; Kaava never does), not Send now, which couldn't send it.
import type { JSX } from 'preact';
import { useEffect, useLayoutEffect, useRef, useState } from 'preact/hooks';
import { chipColour } from '../state/chips';
import { claudeTabs, type Group, type Mode } from '../state/compose';
import { GROUP_LABEL, MODE_LABEL, MODES, RELAY_NOTE, receiptWords } from '../state/composeLogic';
import { teamsLink } from '../agentTeams';
import { teamsOf, useTeams, viaText } from '../state/agentTeams';
import { actsAlone, MODE_TITLE, modeWord } from '../state/permissionMode';
import type { Actions, Rect, Store } from '../state/store';
import { Icon } from './icons';
import { Popover, rectOf, type CloseReason } from './Popover';
import { adoptCss } from './adopt-css';
import css from './composer.css?inline';

interface Props {
  store: Store;
  actions: Actions;
}

/** A session's chip number and title, from the store. */
function who(store: Store, id: number): { chip: number; title: string } {
  const f = store.sessions.value.find((s) => s.id === id);
  // A tab gone since (a Resume took its place): never a stale "Session N" (E2E run 3).
  return { chip: f?.chip ?? 0, title: f?.title ?? 'A closed tab' };
}

function Chip({ n }: { n: number }): JSX.Element {
  return (
    <span class={`chip c${chipColour(Math.max(1, n))}`} aria-hidden="true">
      {n}
    </span>
  );
}

/** The + picker: the project's Claude tabs with their state words, then the groups. */
export function ToPicker({ store, anchor, onClose }: { store: Store; anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const c = store.composer;
  const tabs = claudeTabs(store);
  const pick = (act: () => void): void => {
    act();
    onClose('done');
  };
  return (
    <Popover anchor={anchor} up role="menu" label="Send to" class="menu" trigger="to" onClose={onClose}>
      {tabs.length === 0 && <div class="menu-row">No Claude tab in this project</div>}
      {tabs.map((f) => (
        <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={c.to.value.includes(f.id)} key={f.id} onClick={() => pick(() => (c.to.value.includes(f.id) ? c.remove(f.id) : c.add(f.id)))}>
          <Chip n={f.chip} />
          <span class="lbl">{f.title}</span>
          <span class="hint">{store.status.value.sessions.get(f.id)?.word ?? ''}</span>
        </button>
      ))}
      {teamsLink.on && <Teammates store={store} tabs={tabs.map((f) => f.id)} pick={pick} />}
      {tabs.length > 0 && <div class="menu-sep" />}
      {(['all', 'idle', 'working'] as Group[]).map((g) => {
        const n = c.groupOf(g).length;
        return (
          <button type="button" role="menuitem" class="menu-row" key={g} disabled={n === 0} onClick={() => pick(() => c.pick(g))}>
            <span class="lbl">
              {GROUP_LABEL[g]} ({n})
            </span>
          </button>
        );
      })}
    </Popover>
  );
}

/**
 * An agent team's teammates (M3.1, MC6), when the user runs agent teams: each "via" its lead's tab,
 * never a recipient. A pick puts the lead in To and "Message @<name>: " before the words; the
 * user's Enter sends it to the lead. Watched only while the picker is open.
 */
function Teammates({ store, tabs, pick }: { store: Store; tabs: number[]; pick: (act: () => void) => void }): JSX.Element | null {
  const c = store.composer;
  const teams = teamsOf(useTeams(store), tabs);
  const rows = teams.flatMap((t) => t.members.map((m) => ({ lead: t.session_id!, name: m.name, team: t.name })));
  if (rows.length === 0) return null;
  const via = (lead: number, name: string): void => {
    if (c.mode.peek() === 'relay') c.setMode('ask');
    c.to.value = [lead];
    c.group.value = null;
    c.confirming.value = false;
    c.text.value = viaText(c.text.peek(), name);
  };
  return (
    <>
      <div class="menu-sep" />
      {rows.map((r) => (
        <button type="button" role="menuitem" class="menu-row" key={`${r.team}/${r.name}`} data-teammate={r.name} title={`A teammate of ${r.team}: the message goes to its lead, which passes it on`} onClick={() => pick(() => via(r.lead, r.name))}>
          <span class="lbl">@{r.name}</span>
          <span class="hint">via {who(store, r.lead).title}</span>
        </button>
      ))}
    </>
  );
}

type StartComponent = typeof import('./Start').Start;
let start: StartComponent | null = null;

/** Start's popover, from its own chunk (M1.4), loaded the first time it opens. */
function LazyStart(props: Parameters<StartComponent>[0]): JSX.Element | null {
  const [S, setS] = useState<StartComponent | null>(() => start);
  useEffect(() => {
    if (S) return;
    let live = true;
    void import('./Start').then((m) => {
      start = m.Start;
      if (live) setS(() => m.Start);
    });
    return () => {
      live = false;
    };
  }, []);
  return S ? <S {...props} /> : null;
}

export function Composer({ store, actions }: Props): JSX.Element | null {
  const c = store.composer;
  const area = useRef<HTMLTextAreaElement>(null);
  const startBtn = useRef<HTMLButtonElement>(null);
  const [picker, setPicker] = useState<Rect | null>(null);
  adoptCss('composer', css);
  const open = c.open.value;
  const to = c.to.value;
  // The keyboard to the field each time it is summoned, and when the new tab it waited for
  // appears (its tab took the keyboard as it opened).
  useLayoutEffect(() => {
    if (open) area.current?.focus();
  }, [open, to]);
  // Start hangs from its button, once the button is on the page (Ctrl+Shift+S opens both at once).
  const startOpen = c.startOpen.value;
  const [startAt, setStartAt] = useState<Rect | null>(null);
  useLayoutEffect(() => setStartAt(startOpen && open && startBtn.current ? rectOf(startBtn.current) : null), [startOpen, open]);
  // A Start chip's text: its placeholder selected, so typing replaces it.
  const caret = c.caret.value;
  useLayoutEffect(() => {
    const a = area.current;
    if (caret === null || !a) return;
    a.focus();
    a.setSelectionRange(caret[0], caret[1]);
    c.caret.value = null;
  }, [caret]);
  const back = (): void => {
    c.close();
    actions.focusTerminal();
  };
  const send = (): void => {
    if (c.submit()) back();
  };
  const keys = (e: KeyboardEvent): void => {
    if (e.key === 'Escape') {
      e.preventDefault();
      if (c.confirming.peek()) c.confirming.value = false;
      else back();
    } else if (e.key === 'Enter' && !e.shiftKey && !e.ctrlKey && !e.altKey && !e.isComposing) {
      e.preventDefault();
      send();
    }
  };
  const sent = c.sent.value;
  const blocked = c.blocked.value;
  const n = c.to.value.length;
  return (
    <div class="composer">
      {open && (
        <div class="cmp-field" role="group" aria-label="Message team">
          <div class="cmp-head">
            <button type="button" class="btn btn-ghost" ref={startBtn} data-opens="start" aria-haspopup="menu" aria-expanded={startOpen} onClick={() => (c.startOpen.value = !c.startOpen.peek())}>
              Start ▾
            </button>
            <span class="cmp-sep" />
            <span class="cmp-lbl">To:</span>
            {c.to.value.map((id) => {
              const w = who(store, id);
              // Claude's permission mode (M2.9): shown, never switched.
              const pm = modeWord(store.spy.value.get(id)?.mode);
              return (
                <span class="cmp-to" key={id}>
                  <Chip n={w.chip} />
                  {w.title}
                  {pm && (
                    <span class="cmp-pm" title={MODE_TITLE}>
                      · {pm}
                    </span>
                  )}
                  <button type="button" class="icon-btn" aria-label={`Remove ${w.title}`} onClick={() => c.remove(id)}>
                    <Icon name="x" />
                  </button>
                </span>
              );
            })}
            <button type="button" class="icon-btn" data-opens="to" aria-label="Add a recipient" aria-haspopup="menu" aria-expanded={picker !== null} onClick={(e) => setPicker(picker ? null : rectOf(e.currentTarget))}>
              <Icon name="plus" />
            </button>
            <span class="cmp-sep" />
            <label class="cmp-lbl" for="cmp-mode">
              Mode:
            </label>
            <select id="cmp-mode" value={c.mode.value} onChange={(e) => c.setMode((e.currentTarget as HTMLSelectElement).value as Mode)}>
              {MODES.map((m) => (
                <option value={m} key={m}>
                  {MODE_LABEL[m]}
                </option>
              ))}
            </select>
            <span class="grow" />
            <button type="button" class="btn btn-quiet" aria-label="Send" disabled={blocked !== null} title={blocked ?? 'Send (Enter)'} onClick={send}>
              Send
            </button>
            <button type="button" class="icon-btn" aria-label="Close the composer" onClick={back}>
              <Icon name="x" />
            </button>
          </div>
          <textarea
            ref={area}
            aria-label="Message"
            rows={2}
            value={c.text.value}
            onInput={(e) => {
              c.text.value = (e.currentTarget as HTMLTextAreaElement).value;
              c.confirming.value = false;
            }}
            onKeyDown={keys}
          />
          {c.confirming.value ? (
            <p class="cmp-note ask" role="alert">
              Send to {n} tabs? Enter sends · Esc goes back
            </p>
          ) : (
            blocked !== null && c.text.value.trim() !== '' && <p class="cmp-note">{blocked}</p>
          )}
          {c.mode.value === 'relay' && (
            <p class="cmp-note" data-relay>
              {RELAY_NOTE}
            </p>
          )}
          {c.mode.value === 'plan' &&
            c.to.value
              .filter((id) => actsAlone(store.spy.value.get(id)?.mode))
              .map((id) => (
                <p class="cmp-note" data-pm key={`pm${id}`} title={MODE_TITLE}>
                  {who(store, id).title} is in {modeWord(store.spy.value.get(id)?.mode)}; Plan first only asks it to plan first.
                </p>
              ))}
          {startAt && (
            <LazyStart
              store={store}
              actions={actions}
              anchor={startAt}
              onClose={(r) => {
                c.startOpen.value = false;
                if (r !== 'outside') area.current?.focus();
              }}
            />
          )}
          {picker && (
            <ToPicker
              store={store}
              anchor={picker}
              onClose={(r) => {
                setPicker(null);
                if (r !== 'outside') area.current?.focus();
              }}
            />
          )}
        </div>
      )}
      {sent && sent.receipts.size > 0 && (
        <ul class="cmp-receipts" aria-label="Receipts" aria-live="polite">
          {[...sent.receipts].map(([id, r]) => {
            const w = who(store, id);
            return (
              <li key={id}>
                <Chip n={w.chip} />
                <span>{w.title}</span>
                <span class={`w-${r.state}`}>{receiptWords(r)}</span>
                {r.state === 'held' && (
                  <>
                    <button type="button" class="btn btn-ghost" onClick={() => c.cancelHeld(id)}>
                      Cancel
                    </button>
                    {r.reason === 'trust_folder' ? (
                      <button type="button" class="btn" onClick={() => actions.activate(id)}>
                        Show that tab
                      </button>
                    ) : (
                      <button type="button" class="btn" onClick={() => c.sendNow(id)}>
                        Send now
                      </button>
                    )}
                  </>
                )}
              </li>
            );
          })}
          <li class="end">
            <button type="button" class="icon-btn" aria-label="Dismiss the receipts" onClick={() => (c.sent.value = null)}>
              <Icon name="x" />
            </button>
          </li>
        </ul>
      )}
    </div>
  );
}
