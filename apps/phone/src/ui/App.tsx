// The phone's screens (the phone companion plan, §2.5): the workspace (Needs you, Failed, Done,
// Working, then the rest, with the PC's words), a session's screen (its state, its collisions, its
// review and its Peek, read-only), and the channel's state said out loud ("PC asleep since 14:02",
// "as of 14:02"). Start from phone's two buttons (New session on a project row, Resume on an ended
// session), shown only while the PC says it is on, each opening its confirm sheet (a lazy chunk,
// StartSheet.tsx), and Open in Claude, the session's own Remote Control link.
//
// Task 9's actions live in their own chunk (Actions.tsx: the buttons, the composer, the message's
// receipt and their confirm sheets), loaded when a session's screen opens; Approve sits under the
// review it approves. The Build Map's summary is a chunk too (BuildPlans.tsx), loaded once a plan
// came.
//
// Accessible by default: every state is a word, never a colour or a glyph alone (the glyphs are
// aria-hidden); tap targets are at least 44 px; the channel's state is a live region; no motion.
import type { ComponentChildren, Ref } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { Link } from '../channel/run';
import { linkWords, type PhoneSession, type WorkspaceView } from '../model';
import type { Phone } from '../phone';
import type { Summary } from '../summary';
import { chipColour } from '../shared';
import { useChunk } from './lazy';

const reviewChunk = { mod: null as typeof import('./ReviewPanel') | null };
const peekChunk = { mod: null as typeof import('./PeekPanel') | null };
const sheetChunk = { mod: null as typeof import('./StartSheet') | null };
const pairChunk = { mod: null as typeof import('./PairScreen') | null };
const actionsChunk = { mod: null as typeof import('./Actions') | null };
const plansChunk = { mod: null as typeof import('./BuildPlans') | null };
const alertsChunk = { mod: null as typeof import('./Alerts') | null };

export function App({ phone, summary, link, camera = false, pushEnv }: { phone: Phone; summary?: Summary | null; link?: Link; camera?: boolean; pushEnv?: import('./Alerts').PushEnv }) {
  const v = phone.view.value;
  const open = phone.open.value;
  const session = open === null ? undefined : v.sessions.get(open);
  const pairing = link ? link.state.value : null;
  const unpaired = pairing !== null && (pairing.kind === 'unpaired' || pairing.kind === 'pairing');
  return (
    <div class={`app${v.link.kind === 'live' ? '' : ' stale'}`}>
      <Header v={v} />
      {unpaired ? null : <LinkBanner v={v} clock={phone.clock} summary={summary ?? null} />}
      <main id="main">
        {unpaired && link ? <PairSlot link={link} camera={camera} /> : null}
        {session ? <SessionScreen phone={phone} s={session} v={v} /> : <Workspace phone={phone} v={v} summary={summary ?? null} />}
        {!session && !unpaired && v.features.includes('phone_push') ? <AlertsSlot phone={phone} env={pushEnv} /> : null}
        {link && pairing?.kind === 'paired' && !session ? <Unpair link={link} /> : null}
      </main>
      {phone.sheet.value ? <SheetSlot phone={phone} v={v} /> : null}
    </div>
  );
}

/** Alerts (Task 10), from their chunk, once the PC says it can push. */
function AlertsSlot({ phone, env }: { phone: Phone; env?: import('./Alerts').PushEnv }) {
  const chunk = useChunk(() => import('./Alerts'), true, alertsChunk);
  if (!chunk.mod) return null;
  return <chunk.mod.Alerts phone={phone} env={env} />;
}

/** The pairing screen, from its chunk (Task 6). */
function PairSlot({ link, camera }: { link: Link; camera: boolean }) {
  const chunk = useChunk(() => import('./PairScreen'), true, pairChunk);
  if (!chunk.mod) return <p class="note">{chunk.failed ? "Couldn't load the pairing screen." : 'Loading…'}</p>;
  return <chunk.mod.PairScreen link={link} camera={camera} />;
}

/** Unpair on the phone: two taps; erases this phone's key and the PC's (the PC still lists it, to revoke). */
function Unpair({ link }: { link: Link }) {
  const [asking, setAsking] = useState(false);
  return (
    <p class="unpair">
      {asking ? (
        <>
          <span>Unpair? This phone forgets its key; Revoke it on the PC too.</span>{' '}
          <button type="button" class="act" onClick={() => void link.unpair()}>
            Unpair
          </button>{' '}
          <button type="button" class="act" onClick={() => setAsking(false)}>
            Keep
          </button>
        </>
      ) : (
        <button type="button" class="act quiet" onClick={() => setAsking(true)}>
          Unpair this phone…
        </button>
      )}
    </p>
  );
}

/** The confirm sheet, from its chunk: start from phone's, or an action's (Task 9). */
function SheetSlot({ phone, v }: { phone: Phone; v: WorkspaceView }) {
  const sheet = phone.sheet.value;
  const starting = sheet?.kind === 'start' || sheet?.kind === 'resume';
  const start = useChunk(() => import('./StartSheet'), starting, sheetChunk);
  const action = useChunk(() => import('./Actions'), !!sheet && !starting, actionsChunk);
  if (!sheet) return null;
  if (sheet.kind === 'start' || sheet.kind === 'resume') {
    if (!start.mod) return <p class="note sheet-wait">{'failed' in start && start.failed ? "Couldn't load the confirm sheet." : 'Loading…'}</p>;
    return <start.mod.StartSheet phone={phone} sheet={sheet} v={v} />;
  }
  if (!action.mod) return <p class="note sheet-wait">{'failed' in action && action.failed ? "Couldn't load the confirm sheet." : 'Loading…'}</p>;
  return <action.mod.ActionSheet phone={phone} sheet={sheet} v={v} />;
}

/** The session's actions (Task 9), from their chunk; nothing while it loads (none is needed to read). */
function ActionsSlot({ phone, s, v }: { phone: Phone; s: PhoneSession; v: WorkspaceView }) {
  const chunk = useChunk(() => import('./Actions'), true, actionsChunk);
  if (!chunk.mod) return 'failed' in chunk && chunk.failed ? <p class="note">Couldn't load the actions.</p> : null;
  return <chunk.mod.SessionActions phone={phone} s={s} v={v} />;
}

/** Approve, under the review it approves (Task 9), from the actions' chunk. */
function ApproveSlot({ phone, s, v }: { phone: Phone; s: PhoneSession; v: WorkspaceView }) {
  const chunk = useChunk(() => import('./Actions'), true, actionsChunk);
  if (!chunk.mod) return null;
  return <chunk.mod.ApproveButton phone={phone} s={s} v={v} />;
}

/** The Build Map's summary, from its chunk, once a plan came. */
function PlansSlot({ v, clock }: { v: WorkspaceView; clock: (at: number) => string }) {
  const chunk = useChunk(() => import('./BuildPlans'), true, plansChunk);
  if (!chunk.mod) return null;
  return <chunk.mod.BuildPlans plans={v.plans} sessions={v.sessions} clock={clock} />;
}

/** Start from phone's first tap: a new session in the PC's project (the sheet asks the second). */
function NewSession({ phone, v, binder, name }: { phone: Phone; v: WorkspaceView; binder: string; name: string }) {
  return (
    <button type="button" class="act new" disabled={v.link.kind !== 'live'} aria-label={`New session in ${name}`} onClick={() => phone.askStart(binder)}>
      New session
    </button>
  );
}

function Header({ v }: { v: WorkspaceView }) {
  const where = v.transport === 'tailscale' ? 'Tailscale' : v.transport === 'relay' ? 'Relay' : null;
  return (
    <header class="top">
      <h1 class="brand">Kaava{v.pcName ? <span class="pc"> · {v.pcName}</span> : null}</h1>
      {v.link.kind === 'live' && where ? (
        <span class="via">
          <span class="dot" aria-hidden="true" />
          {where}
        </span>
      ) : null}
    </header>
  );
}

function LinkBanner({ v, clock, summary }: { v: WorkspaceView; clock: (at: number) => string; summary: Summary | null }) {
  const words = linkWords(v.link, clock);
  const asOf = v.lastAt ?? (v.sessions.size === 0 ? summary?.at ?? null : null);
  return (
    <div class="link" role="status" aria-live="polite">
      {words ? (
        <p class={`link-words ${v.link.kind}`}>
          {words}
          {v.link.kind !== 'connecting' && v.link.kind !== 'unpaired' && asOf !== null ? <span class="asof"> · as of {clock(asOf)}</span> : null}
          {v.link.kind === 'unpaired' && asOf !== null ? <span class="asof"> · last seen as of {clock(asOf)}</span> : null}
        </p>
      ) : null}
    </div>
  );
}

const GROUPS: ReadonlyArray<[key: keyof WorkspaceView['groups'], title: string]> = [
  ['needsYou', 'Needs you'],
  ['failed', 'Failed'],
  ['done', 'Done'],
  ['working', 'Working'],
  ['rest', 'Other tabs'],
];

function Workspace({ phone, v, summary }: { phone: Phone; v: WorkspaceView; summary: Summary | null }) {
  if (v.sessions.size === 0 && summary && v.link.kind !== 'live') return <SummaryView summary={summary} clock={phone.clock} />;
  if (v.sessions.size === 0)
    return (
      <>
        <p class="empty">{v.link.kind === 'live' ? 'No tabs open on the PC.' : 'Nothing to show yet.'}</p>
        {v.starts && v.starts.extra.length > 0 ? <Projects phone={phone} v={v} /> : null}
      </>
    );
  return (
    <>
      {GROUPS.map(([key, title]) => {
        const list = v.groups[key];
        if (list.length === 0) return null;
        return (
          <Section key={key} id={`g-${key}`} title={`${title} (${list.length})`}>
            <ul class="rows">
              {list.map((s) => (
                <li key={s.id}>
                  <Row s={s} clock={phone.clock} onOpen={() => phone.openSession(s.id)} />
                </li>
              ))}
            </ul>
          </Section>
        );
      })}
      {v.collisions.length > 0 ? (
        <Section id="g-collisions" title={`Collisions (${v.collisions.length})`}>
          <ul class="plain">
            {v.collisions.map((c) => (
              <li key={c.text}>{c.text}</li>
            ))}
          </ul>
        </Section>
      ) : null}
      {v.plans.length > 0 ? <PlansSlot v={v} clock={phone.clock} /> : null}
      <Projects phone={phone} v={v} />
      {v.quota ? <Quota q={v.quota} /> : null}
    </>
  );
}

/** The projects, with the PC's own counts; New session on each the PC offers (start from phone). */
function Projects({ phone, v }: { phone: Phone; v: WorkspaceView }) {
  return (
    <Section id="g-projects" title="Projects">
      <ul class="plain projects">
        {v.projects.map((p) => (
          <li key={p.key} aria-label={p.label}>
            <span class="pname">{p.name}</span> <span class="pcounts">{p.counts}</span>
            {v.starts && p.binder ? <NewSession phone={phone} v={v} binder={p.binder.id} name={p.name} /> : null}
          </li>
        ))}
        {(v.starts?.extra ?? []).map((b) => (
          <li key={b.id} aria-label={`${b.name}: no tabs`}>
            <span class="pname">{b.name}</span> <span class="pcounts">No tabs</span>
            <NewSession phone={phone} v={v} binder={b.id} name={b.name} />
          </li>
        ))}
      </ul>
    </Section>
  );
}

function Section({ id, title, children }: { id: string; title: string; children: ComponentChildren }) {
  return (
    <section class="group" aria-labelledby={id}>
      <h2 id={id}>{title}</h2>
      {children}
    </section>
  );
}

/** "since 14:02" for Needs you, Done and Failed; nothing else carries a time. */
const when = (s: PhoneSession, clock: (at: number) => string): string => (s.at !== undefined ? ` · ${clock(s.at)}` : '');

function Glyph({ s }: { s: Pick<PhoneSession, 'glyph' | 'state'> }) {
  return <span class={`g g-${s.glyph} st-${s.state}`} aria-hidden="true" />;
}

function Chip({ chip, tab }: { chip: number; tab: string }) {
  return <span class={`chip c${chipColour(chip)}`}>{tab}</span>;
}

function Row({ s, clock, onOpen }: { s: PhoneSession; clock: (at: number) => string; onOpen: () => void }) {
  const name = `${s.projectName} · ${s.tab}${s.title ? ` ${s.title}` : ''}`;
  return (
    <button type="button" class="row" onClick={onOpen} aria-label={`${name}: ${s.word}${when(s, clock)}`} data-state={s.state}>
      <Glyph s={s} />
      <span class="who">
        <span class="line1">
          <span class="proj">{s.projectName}</span> <Chip chip={s.chip} tab={s.tab} />
          {s.program === 'shell' ? <span class="tag">shell</span> : null}
        </span>
        {s.title ? <span class="title">{s.title}</span> : null}
      </span>
      <span class="word">
        {s.word}
        {when(s, clock)}
      </span>
    </button>
  );
}

function Quota({ q }: { q: NonNullable<WorkspaceView['quota']> }) {
  // Every number says where it came from (the forecaster plan): "est." is in its own words already.
  const source = q.source === 'claude_code' ? ' · from Claude Code' : '';
  return (
    <section class={`quota${q.attention ? ' attention' : ''}`} aria-labelledby="g-quota">
      <h2 id="g-quota">Quota</h2>
      <p aria-label={q.label}>
        {q.text}
        {source}
      </p>
    </section>
  );
}

function SummaryView({ summary, clock }: { summary: Summary; clock: (at: number) => string }) {
  return (
    <Section id="g-summary" title={`Last known, as of ${clock(summary.at)}`}>
      <ul class="plain">
        {summary.rows.map((r) => (
          <li key={`${r.project}-${r.tab}`}>
            {r.project} · {r.tab}: {r.word}
            {r.at !== undefined ? ` · ${clock(r.at)}` : ''}
          </li>
        ))}
      </ul>
    </Section>
  );
}

/** A Claude tab's review: when it is Done, Failed or ended (the review plan's card), and the PC offers reviews. */
const reviewable = (s: PhoneSession, v: WorkspaceView): boolean =>
  v.features.includes('review') && s.program === 'claude' && (s.state === 'done' || s.state === 'failed' || s.state === 'ended' || !s.alive);

function SessionScreen({ phone, s, v }: { phone: Phone; s: PhoneSession; v: WorkspaceView }) {
  // A new screen: its heading takes the focus, so a screen reader starts there.
  const heading = useRef<HTMLHeadingElement>(null);
  const claudeLink = useRef<HTMLAnchorElement>(null);
  // Opened from a Needs you's tap that didn't hand off: Open in Claude first, and focused (one more
  // tap, the platform's limit). Otherwise the heading.
  const claudeFirst = phone.claudeFirst.value === s.id;
  useLayoutEffect(() => (claudeFirst && claudeLink.current ? claudeLink.current : heading.current)?.focus(), [s.id, claudeFirst]);
  const banner = phone.model.bannerOf(s.id);
  const reviewing = phone.reviewing.value === s.id;
  const peeking = phone.peeking.value === s.id;
  const live = v.link.kind === 'live';
  const canPeek = live && s.alive && v.features.includes('peek');
  return (
    <article class="session" aria-labelledby="s-title">
      <button type="button" class="back" onClick={() => phone.back()}>
        ‹ Workspace
      </button>
      <h2 id="s-title" tabIndex={-1} ref={heading}>
        {s.projectName} · {s.tab}
        {s.title ? ` ${s.title}` : ''}
      </h2>
      <p class="state" data-state={s.state}>
        <Glyph s={s} /> {s.word}
        {when(s, phone.clock)}
        {s.reviewed ? <span class="tag">Reviewed</span> : null}
        {s.held ? <span class="tag">Held</span> : null}
        {s.fromPhone !== undefined ? <span class="tag">Started from phone ({s.fromPhone})</span> : null}
      </p>
      {claudeFirst ? <ClaudeFirst s={s} link={claudeLink} /> : null}
      {s.waiting ? <Waiting w={s.waiting} /> : null}
      {s.remote && !claudeFirst ? (
        <a class="act open" href={s.remote} target="_blank" rel="noopener noreferrer">
          Open in Claude
        </a>
      ) : null}
      {v.features.includes('bridge_role') && s.program === 'claude' ? <ActionsSlot phone={phone} s={s} v={v} /> : null}
      {v.starts && s.resume ? (
        <section class="resume" aria-labelledby="s-resume">
          <h3 id="s-resume">Resume</h3>
          <p class="note">Ended. The PC can resume its conversation in a new tab.</p>
          <button type="button" class="act" disabled={!live} onClick={() => phone.askResume(s.id)}>
            Resume…
          </button>
        </section>
      ) : null}
      {banner ? (
        <section class="banner" aria-labelledby="s-coll">
          <h3 id="s-coll">{banner.title}</h3>
          {banner.lines.map((l) => (
            <p key={l}>{l}</p>
          ))}
        </section>
      ) : null}
      {reviewable(s, v) ? (
        <section class="review" aria-labelledby="s-review">
          <h3 id="s-review">Review</h3>
          {reviewing ? (
            <>
              <ReviewSlot phone={phone} s={s} />
              {v.features.includes('bridge_role') ? <ApproveSlot phone={phone} s={s} v={v} /> : null}
              <button type="button" class="act" onClick={() => phone.hideReview()}>
                Hide the review
              </button>
            </>
          ) : (
            <button type="button" class="act" disabled={!live} onClick={() => phone.showReview(s.id)}>
              Show the review
            </button>
          )}
        </section>
      ) : null}
      {v.features.includes('peek') ? (
        <section class="peek" aria-labelledby="s-peek">
          <h3 id="s-peek">Peek</h3>
          {peeking ? (
            <>
              <PeekSlot phone={phone} s={s} />
              <button type="button" class="act" onClick={() => phone.stopPeek()}>
                Stop Peek
              </button>
            </>
          ) : (
            <button type="button" class="act" disabled={!canPeek} onClick={() => phone.startPeek(s.id)}>
              {s.alive ? 'Peek at its screen' : 'Ended: no screen to peek'}
            </button>
          )}
        </section>
      ) : null}
    </article>
  );
}

/** Phone approvals: what a waiting session waits on. The command is agent text, shown as text. */
function Waiting({ w }: { w: NonNullable<PhoneSession['waiting']> }) {
  return (
    <p class="waiting note" aria-label="Waiting">
      Waiting: {w.kind} · {w.tool}
      {w.command ? (
        <>
          {' · '}
          <code>{w.command}</code>
        </>
      ) : null}
    </p>
  );
}

/** Open in Claude first (a Needs you's tap): its dialog is waiting there. Kaava answers nothing. */
function ClaudeFirst({ s, link }: { s: PhoneSession; link: Ref<HTMLAnchorElement> }) {
  if (!s.remote)
    return (
      <p class="note" role="status">
        Remote Control isn't on for this session. Turn it on in Claude (<code>/remote-control</code>) on the PC.
      </p>
    );
  return (
    <a class="act open" href={s.remote} target="_blank" rel="noopener noreferrer" ref={link}>
      Open in Claude
    </a>
  );
}

function ReviewSlot({ phone, s }: { phone: Phone; s: PhoneSession }) {
  const chunk = useChunk(() => import('./ReviewPanel'), true, reviewChunk);
  const r = phone.review.value;
  if (!chunk.mod) return <p class="note">{chunk.failed ? "Couldn't load the review view." : 'Loading…'}</p>;
  if (!r || r.session !== s.id) return <p class="note">Asking the PC for the review…</p>;
  return <chunk.mod.ReviewPanel raw={r.raw} name={s.tab} chipOf={(id) => phone.model.chipOf(id)} clock={phone.clock} />;
}

function PeekSlot({ phone, s }: { phone: Phone; s: PhoneSession }) {
  const chunk = useChunk(() => import('./PeekPanel'), true, peekChunk);
  const f = phone.peek.value;
  if (!chunk.mod) return <p class="note">{chunk.failed ? "Couldn't load the Peek view." : 'Loading…'}</p>;
  if (!f || f.session !== s.id) return <p class="note">Waiting for its screen…</p>;
  return <chunk.mod.PeekPanel screen={f.screen} name={`${s.projectName} · ${s.tab}`} />;
}
