// The phone's screens (the phone companion plan, §2.5): the workspace (Needs you, Failed, Done,
// Working, then the rest, with the PC's words), a session's screen (its state, its collisions, its
// review and its Peek, read-only), and the channel's state said out loud ("PC asleep since 14:02",
// "as of 14:02"). Actions are Task 9's: nothing here acts on the PC.
//
// Accessible by default: every state is a word, never a colour or a glyph alone (the glyphs are
// aria-hidden); tap targets are at least 44 px; the channel's state is a live region; no motion.
import type { ComponentChildren } from 'preact';
import { useLayoutEffect, useRef } from 'preact/hooks';
import { linkWords, type PhoneSession, type WorkspaceView } from '../model';
import type { Phone } from '../phone';
import type { Summary } from '../summary';
import { chipColour } from '../shared';
import { useChunk } from './lazy';

const reviewChunk = { mod: null as typeof import('./ReviewPanel') | null };
const peekChunk = { mod: null as typeof import('./PeekPanel') | null };

export function App({ phone, summary }: { phone: Phone; summary?: Summary | null }) {
  const v = phone.view.value;
  const open = phone.open.value;
  const session = open === null ? undefined : v.sessions.get(open);
  return (
    <div class={`app${v.link.kind === 'live' ? '' : ' stale'}`}>
      <Header v={v} />
      <LinkBanner v={v} clock={phone.clock} summary={summary ?? null} />
      <main id="main">
        {session ? <SessionScreen phone={phone} s={session} v={v} /> : <Workspace phone={phone} v={v} summary={summary ?? null} />}
      </main>
    </div>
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
  if (v.sessions.size === 0) return <p class="empty">{v.link.kind === 'live' ? 'No tabs open on the PC.' : 'Nothing to show yet.'}</p>;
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
      <Section id="g-projects" title="Projects">
        <ul class="plain projects">
          {v.projects.map((p) => (
            <li key={p.key} aria-label={p.label}>
              <span class="pname">{p.name}</span> <span class="pcounts">{p.counts}</span>
            </li>
          ))}
        </ul>
      </Section>
      {v.quota ? <Quota q={v.quota} /> : null}
    </>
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
  useLayoutEffect(() => heading.current?.focus(), [s.id]);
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
      </p>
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
