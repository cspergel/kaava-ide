// The usage popover (the quota forecaster's §2.2, QF7), from the status bar's segment or the
// toast's Show agents: each window's level with where it came from, the pace and the forecast as
// clock times, the last 15 minutes by agent (est.), and "Other Claude Code activity on this PC".
// While a warning is up, each agent row offers a suggestion, never an action of Kaava's own:
// Lower effort… (the composer to that tab with `/effort low` in the field, shown and editable),
// and, when the supervisor lists the radar's FEATURE_INTERRUPT, Interrupt (confirmed) and Hold.
// Nothing here keeps time: opening it asked for the usage as of now (`watch_usage` again).
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { Actions, Rect, Store } from '../state/store';
import { EST, FROM_CC } from '../state/usage';
import { byShare, ceilingLine, levelLine, otherWords, paceLine, share } from './usage-words';
import type { SessionUsage, UsageWindow } from '../usage';
import { usageMsg } from '../usage-check';
import { sessionName } from './names';
import { Popover, rectOf, type CloseReason } from './Popover';

interface Props {
  store: Store;
  actions: Actions;
  anchor: Rect | null;
  onClose: (reason: CloseReason) => void;
}

function WindowRow({ name, w, user }: { name: string; w: UsageWindow; user: boolean }): JSX.Element {
  const l = levelLine(w, user);
  return (
    <>
      <dt>{name}</dt>
      <dd>
        {l.text} <span class="u-src">{l.source}</span>
      </dd>
    </>
  );
}

function AgentRow({ store, actions, s, warn }: { store: Store; actions: Actions; s: SessionUsage; warn: boolean }): JSX.Element {
  const [confirm, setConfirm] = useState(false);
  const view = store.status.value.sessions.get(s.session_id);
  const facts = store.sessions.value.find((f) => f.id === s.session_id);
  const working = view?.state === 'working';
  const interrupt = warn && working && store.usage.interrupt.value;
  const effort = warn && facts?.program === 'claude' && facts.alive && actions.lowerEffort !== undefined;
  return (
    <li class="u-agent" data-usage-agent={s.session_id}>
      <span class="u-name">{sessionName(store, s.session_id)}</span>
      <span class="u-share">
        {share(s.share_15m)} {EST}
      </span>
      <span class="u-word">{view?.word ?? ''}</span>
      {(interrupt || effort) && (
        <span class="u-acts">
          {interrupt &&
            (confirm ? (
              <button type="button" class="btn" data-usage-act="interrupt-yes" onClick={() => (setConfirm(false), actions.usageSend?.(usageMsg.interrupt(s.session_id)))}>
                Interrupt it? Yes
              </button>
            ) : (
              <button type="button" class="btn btn-quiet" data-usage-act="interrupt" onClick={() => setConfirm(true)}>
                Interrupt
              </button>
            ))}
          {interrupt && (
            <button type="button" class="btn btn-quiet" data-usage-act="hold" title="Kaava won't send it more messages; its current turn continues" onClick={() => actions.usageSend?.(usageMsg.hold(s.session_id))}>
              Hold
            </button>
          )}
          {effort && (
            <button type="button" class="btn btn-quiet" data-usage-act="effort" title="Opens the composer with /effort low for you to send or change" onClick={() => actions.lowerEffort?.(s.session_id)}>
              Lower effort…
            </button>
          )}
        </span>
      )}
    </li>
  );
}

export function UsageDetail({ store, actions, anchor, onClose }: Props): JSX.Element | null {
  const u = store.usage.state.value;
  if (!u) return null;
  const w = u.five_hour;
  const warn = w.warn !== 'none';
  const ceiling = ceilingLine(w);
  const unit = u.share_unit === 'tokens' ? 'in tokens' : 'at API prices';
  const sheet = (e: Event): void => {
    store.overlay.value = { kind: 'usageSheet', anchor: anchor ?? rectOf(e.currentTarget as Element) };
    actions.usageSend?.(usageMsg.snippet());
  };
  return (
    <Popover anchor={anchor} up align="end" role="dialog" label="Usage · this PC" class="usage-pop" trigger="usage" onClose={onClose}>
      <div class="u-title">Usage · this PC</div>
      <dl class="u-win">
        <WindowRow name="5-hour window" w={w} user />
        {ceiling && (
          <>
            <dt>Limit</dt>
            <dd>{ceiling}</dd>
          </>
        )}
        {u.seven_day && <WindowRow name="Weekly" w={u.seven_day} user={false} />}
        <dt>Pace</dt>
        <dd class={warn ? 'attention' : undefined}>{paceLine(w)}</dd>
      </dl>
      <div class="u-sec">Last 15 min, by agent ({EST}, shares {unit})</div>
      <ul class="u-agents">
        {byShare(u).map((s) => (
          <AgentRow key={s.session_id} store={store} actions={actions} s={s} warn={warn} />
        ))}
        <li class="u-agent u-other" data-usage-other>
          <span class="u-name">Other Claude Code activity on this PC</span>
          <span class="u-share">
            {share(u.other.share_15m)} {EST}
          </span>
          <span class="u-word">{otherWords(u)}</span>
        </li>
      </ul>
      <p class="u-foot">
        Counts only what this PC’s Claude Code wrote; claude.ai and other devices share your limit.{' '}
        {u.exact.on ? `Exact limits: on (${FROM_CC}).` : 'Exact limits: off.'}{' '}
        <button type="button" class="btn btn-quiet" data-usage-act="sheet" onClick={sheet}>
          {u.exact.on ? 'Exact limits…' : 'Turn on…'}
        </button>
      </p>
    </Popover>
  );
}
