// The Chief of Staff's dock (the user's ask, 2026-11-30: "its own little spot on the right in the
// workspace"), its own lazy chunk (`CosDock`), beside the terminal, only while the current project's
// plan has a Chief of Staff goal (ui/mount.tsx `CosDockHost`). A status panel, reusing what the
// Build Map's Chief of Staff part already reads and does (state/cosView.ts, ui/Offers.tsx,
// ui/cosFill.ts, ui/Questions.tsx); nothing of its own decides, and only the user's answer clicks
// send (ui/cosAnswer.ts):
//
// - **Header:** the goal, its tickets done of the live ones (a cancelled one counts in neither, as
//   the Build Map's phases do), the lead tab's permission mode and the leeway.
// - **Needs you:** the lead's questions round, answered here (the sheet's own questions panel,
//   `Questions`, under the sheet's round key: Answer and Confirm send, once, anywhere; the user's
//   decision, 2026-11-30), the look questions (on the Build Map), and the Acknowledge and offer
//   cards, the Build Map's own (`CosFoot`), with their own actions. A Confirm whose text this
//   window doesn't know (the goal begun before a reload) opens the sheet. A blocker question (one a
//   block, its round counting up) answers through `answerLead`, its state truthful with Retry. The
//   lead off its run (idle, no plan for the run, no blocker open) counts as one need; Restart the
//   run… (after a confirm) sends the run's brief again (Go kept it: `keepBrief`).
// - Also the Watch view's panel (after Go) (ui/WalkWatch.tsx, `walkLink.cosPanel`).
// - **Leads:** each lead's newest report line, newest first. **Next:** the first Ready tickets (the
//   supervisor's frontier).
// - **Footer:** Tell the Chief of Staff… (fills the lead's composer; the user sends), Map, and
//   Change how it runs… (the two doors' customization after the start: team, architect, leeway;
//   Apply sets Kaava's leeway, `set_cos_folder`, and fills the lead's composer with a short change,
//   state/runDefaults.ts `changeText`: it takes effect at the lead's next turn, once the user sends).
// - **Collapsed** to a thin strip with the Needs-you count, per project (kept in this browser).
//   Collapsed, it reads the received state for the count and renders nothing else. No timer. Its
//   opening and closing refit the terminals once (`actions.refit`).
import type { JSX } from 'preact';
import { useLayoutEffect, useRef, useState } from 'preact/hooks';
import type { RunsLink } from '../runs';
import { DEFAULT_ROOT, rootOfGoal } from '../state/cosPrompts';
import { changeText, DEFAULTS, type RunOpts } from '../state/runDefaults';
import { acks, cosOf, goalOf, isAnswered, leadWords, LEEWAY_WORD, type CosGoal, type WaitTask } from '../state/cosView';
import { modeWord } from '../state/permissionMode';
import type { ProjectKey } from '../state/projects';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { answerLead, answerOf, briefOf, canAnswer, confirmOf, leadRun, restartRun, retryAnswer, roundKey } from './cosAnswer';
import { cosStyles } from './cos-css';
import css from './cosdock.css?inline';
import { fill, leadTab, useCosWatch } from './cosFill';
import { clockTime } from './names';
import { CosFoot } from './Offers';
import { Questions } from './Questions';
import { RunOptions } from './RunOptions';
import studioCss from './studio.css?inline';

export interface DockProps {
  store: Store;
  actions: Actions;
  project: ProjectKey;
  runs?: RunsLink;
}

/** Which projects' docks are collapsed (a convenience: none kept, and each opens). */
const KEY = 'kaava.cosDock';
const kept = (): Record<string, boolean> => {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(KEY) ?? '{}');
    return typeof v === 'object' && v !== null ? (v as Record<string, boolean>) : {};
  } catch {
    return {};
  }
};

interface RawTask {
  id?: unknown;
  name?: unknown;
  state?: unknown;
  after?: unknown;
}

/** The plan's tickets done of the live ones, and the first `n` Ready (the frontier's, else not started with every `after` done). */
export function dockPlan(plan: Record<string, unknown> | undefined, frontier: unknown, n = 3): { done: number; total: number; next: { id: string; name: string }[] } {
  const tasks = (Array.isArray(plan?.tasks) ? plan.tasks : []) as RawTask[];
  const live = tasks.filter((t) => t.state !== 'cancelled');
  const done = new Set(live.filter((t) => t.state === 'done').map((t) => t.id));
  const fr = (frontier as { ready?: unknown } | undefined)?.ready;
  const ready = Array.isArray(fr)
    ? fr.filter((id): id is string => typeof id === 'string')
    : live.filter((t) => t.state === 'not_started' && typeof t.id === 'string' && (Array.isArray(t.after) ? t.after : []).every((a) => done.has(a))).map((t) => t.id as string);
  const name = (id: string): string => String(tasks.find((t) => t.id === id)?.name ?? '');
  return { done: done.size, total: live.length, next: ready.slice(0, n).map((id) => ({ id, name: name(id) })) };
}

/** Each lead's newest line, newest first; a lead with none says its state. */
export function leadLines(g: CosGoal | undefined): { lead: string; text: string }[] {
  return (g?.reports ?? [])
    .map((r) => {
      const l = r.recent[r.recent.length - 1];
      const text = l ? `${l.ticket ? `${l.ticket} ` : ''}${l.outcome ?? l.kind}` : leadWords(r, r.state, clockTime);
      return { lead: r.lead, text, at: l?.at ?? r.last_at ?? -1 };
    })
    .sort((a, b) => b.at - a.at)
    .map(({ lead, text }) => ({ lead, text }));
}

export function CosDock(p: DockProps): JSX.Element {
  adoptCss('cosdock', css);
  // The questions panel's own styles (the sheets' shared CSS, one module in the build).
  adoptCss('studio', studioCss);
  cosStyles();
  const { store, actions, project, runs } = p;
  const folder = store.model.get(project)?.folder ?? null;
  const msg = store.plans.byProject.value.get(project);
  const plan = msg?.plan;
  const cosPlan = (plan?.cos ?? {}) as { folder?: string; integration?: string };
  useCosWatch(store, project, folder);
  const cos = cosOf(store.cos.byProject.value.get(project));
  const [shut, setShut] = useState(kept);
  // Change how it runs…: the options open (null: shut), from the current leeway.
  const [change, setChange] = useState<RunOpts | null>(null);
  const collapsed = shut[project] === true;
  // Collapsing or opening changes the terminal's width: refit once (not at mount: the host does).
  const first = useRef(true);
  useLayoutEffect(() => {
    if (!first.current) actions.refit?.();
    first.current = false;
  }, [collapsed]);
  const toggle = (): void => {
    const next = { ...kept(), [project]: !collapsed };
    if (collapsed) delete next[project];
    try {
      localStorage.setItem(KEY, JSON.stringify(next));
    } catch {
      /* kept for this window only */
    }
    setShut(next);
  };

  const lead = leadTab(store, project, cosPlan.integration);
  const goal = cos ? goalOf(cos, cosPlan.folder) : undefined;
  const level = cos?.settings.leeway ?? 'ask';
  const tasks = Array.isArray(plan?.tasks) ? (plan.tasks as WaitTask[]) : undefined;
  const out = store.composer.sent.value;
  const cards = cos ? acks(goal, level, tasks).cards.filter((c) => !isAnswered(c, out, lead)) : [];
  const looks = cards.filter((c) => c.kind === 'look_question');
  const q = runs?.questions.value;
  // The lead's newest round, under the sheet's key (the goal's start): answered once, anywhere.
  const reply = lead !== undefined && q?.session_id === lead ? q : null;
  const block = reply?.block;
  const run = leadRun(store, project, lead);
  const keyOf = (round: number, done: boolean): string => roundKey(lead ?? 0, run, round, done);
  const open = !!block && canAnswer(store, keyOf(block.round, !!block.done));
  const confirm = lead !== undefined ? confirmOf(lead, run) : undefined;
  // The lead off its run (the user's run, 2026-11-30: another prompt took it off its brief). Under the
  // two doors' brief (state/walkthrough.ts `runBrief`) the lead sends a questions block only for a
  // blocker, so a reply with none is normal: off means its turn ended at its prompt, this run has no
  // plan yet (no BUILD-PLAN with the Chief of Staff's `cos`), and no blocker question is open (none
  // in its last reply). A lead that is building (working), or idle after a step with its plan
  // written, is not flagged.
  const leadState = lead !== undefined ? store.status.value.sessions.get(lead)?.state : undefined;
  const off = lead !== undefined && leadState === 'idle' && !!reply && !block && !plan?.cos;
  const brief = lead !== undefined ? briefOf(lead, run) : undefined;
  const [restart, setRestart] = useState<'ask' | string | null>(null);
  const doRestart = (): void => {
    if (lead === undefined) return;
    const why = restartRun(store, project, lead);
    setRestart(why ?? 'Sent: the run starts again from its brief.');
    if (why !== null) return;
    // The Chief of Staff sheet's draft follows the new run (its rounds' keys are the dock's).
    const at = leadRun(store, project, lead);
    void import('./CosStart').then((m) => {
      const d = m.cosDrafts.get(project);
      if (d) m.cosDrafts.set(project, { ...d, started: at, after: at, confirmed: undefined });
    });
  };
  // A Confirm counts once its text is known here (else it is the sheet's, as before).
  const needs = cards.length + (cos?.offers.length ?? 0) + (open ? (!block.done ? block.questions.length : confirm !== undefined ? 1 : 0) : 0) + (off ? 1 : 0);
  const label = `Chief of Staff${needs ? `: ${needs} need${needs === 1 ? 's' : ''} you` : ''}`;

  if (collapsed) {
    return (
      <aside class="cdock" data-collapsed aria-label="Chief of Staff">
        <button type="button" class="cdock-strip" aria-expanded="false" aria-label={`Show the ${label}`} title={label} onClick={toggle}>
          <span class="cdock-vert">Chief of Staff</span>
          {needs > 0 && <span class="cdock-badge">{needs}</span>}
        </button>
      </aside>
    );
  }
  const { done, total, next } = dockPlan(plan, msg?.frontier);
  const mode = lead !== undefined ? modeWord(store.spy.value.get(lead)?.mode) : null;
  const name = goal?.slug ?? cosPlan.folder?.split(/[\\/]/).pop() ?? String(plan?.title ?? 'Goal');
  const leads = leadLines(goal);
  const openMap = (): void => store.plans.openMap(project);
  return (
    <aside class="cdock" data-open aria-label="Chief of Staff">
      <header class="cdock-head">
        <h2>{typeof plan?.title === 'string' ? plan.title : name}</h2>
        <button type="button" class="icon-btn" aria-expanded="true" aria-label="Collapse the Chief of Staff" onClick={toggle}>
          ›
        </button>
      </header>
      <p class="cdock-prog">
        <span class="cdock-bar" role="progressbar" aria-label="Tickets done" aria-valuemin={0} aria-valuemax={total} aria-valuenow={done}>
          <span style={{ width: `${total ? (done / total) * 100 : 0}%` }} />
        </span>
        <span data-count>{`${done}/${total}`}</span>
      </p>
      <p class="cdock-sub">{`${mode ? `${mode} · ` : ''}leeway: ${cos?.settings.leeway ? LEEWAY_WORD[cos.settings.leeway] : 'Ask'}`}</p>
      <section aria-label="Needs you" data-sec="needs">
        <h3>{`Needs you (${needs})`}</h3>
        {block && lead !== undefined && (block.done && confirm === undefined ? (
          <p class="cdock-q">
            <span>{`? ${block.summary ?? 'The interview is done: confirm the spec and the tickets.'}`}</span>
            <button type="button" class="btn btn-ghost" onClick={() => folder && runs && (runs.cos.value = { project, folder })}>
              Confirm…
            </button>
          </p>
        ) : (
          <div class="cdock-qs" data-round={block.round}>
            <Questions
              who={store.sessions.value.find((f) => f.id === lead)?.title.split(' · ')[0] ?? 'the lead'}
              reply={reply}
              answer={(text, round, done) => answerLead(store, { key: keyOf(round, done), text, lead })}
              sent={(round, done) => answerOf(store, keyOf(round, done))}
              confirm={confirm ?? ''}
              read={() => runs?.send?.({ type: 'questions_reply', session_id: lead, after: run })}
              retry={(round, done) => void retryAnswer(store, keyOf(round, done), lead)}
            />
          </div>
        ))}
        {lead !== undefined && reply && !block && (off || (brief !== undefined && leadState === 'idle')) && (
          <div class="cdock-qs" data-lead-state={off ? 'off' : 'idle'}>
            {off && (
              <p class="cdock-q">
                <span>{"? The lead's turn ended with no plan for this run yet and no question for you: it may have gone off the run."}</span>
                <button type="button" class="btn btn-ghost" onClick={() => runs?.send?.({ type: 'questions_reply', session_id: lead, after: run })}>
                  Read the reply
                </button>
              </p>
            )}
            {brief !== undefined && leadState === 'idle' && (
              <p class="cdock-q" data-restart>
                {restart === 'ask' ? (
                  <>
                    <span>Send this run's brief to the lead again? It starts the run over.</span>
                    <button type="button" class="btn" onClick={doRestart}>
                      Send the brief again
                    </button>
                    <button type="button" class="btn btn-ghost" onClick={() => setRestart(null)}>
                      Cancel
                    </button>
                  </>
                ) : (
                  <>
                    {restart && <span class="bm-sub">{restart}</span>}
                    <button type="button" class="btn btn-ghost" onClick={() => setRestart('ask')}>
                      Restart the run…
                    </button>
                  </>
                )}
              </p>
            )}
          </div>
        )}
        {looks.map((c) => (
          <p class="cdock-q" key={`${c.lead}#${c.id}`}>
            <span>{`? ${c.outcome || c.id}`}</span>
            <button type="button" class="btn btn-ghost" onClick={openMap}>
              Answer…
            </button>
          </p>
        ))}
        <CosFoot store={store} project={project} folder={folder} cosPlan={cosPlan} runs={runs} />
        {needs === 0 && <p class="cdock-none">Nothing waits for you.</p>}
      </section>
      <section aria-label="Leads" data-sec="leads">
        <h3>Leads</h3>
        <ul>
          {leads.map((l) => (
            <li key={l.lead}>
              <b>{l.lead}</b>: {l.text}
            </li>
          ))}
        </ul>
      </section>
      <section aria-label="Next" data-sec="next">
        <h3>Next</h3>
        <ul>
          {next.map((t) => (
            <li key={t.id}>{`${t.id} ${t.name}`}</li>
          ))}
        </ul>
      </section>
      {change && (
        <section aria-label="Change how it runs" data-sec="change">
          <h3>Change how it runs</h3>
          <RunOptions value={change} set={setChange} open />
          <p class="st-row">
            <button
              type="button"
              class="btn btn-quiet"
              onClick={() => {
                const was = { ...DEFAULTS, leeway: level };
                if (folder) runs?.send?.({ type: 'set_cos_folder', project: folder, folder: cosPlan.folder ? rootOfGoal(cosPlan.folder) : DEFAULT_ROOT, leeway: change.leeway });
                fill(store, changeText(was, change), lead);
                setChange(null);
              }}
            >
              Apply
            </button>
            <button type="button" class="btn" onClick={() => setChange(null)}>
              Cancel
            </button>
          </p>
        </section>
      )}
      <footer class="cdock-foot">
        <button type="button" class="btn btn-quiet" onClick={() => fill(store, '', lead)}>
          Tell the Chief of Staff…
        </button>
        <button type="button" class="btn" onClick={openMap}>
          Map
        </button>
        {!change && (
          <button type="button" class="btn" data-change-run="" onClick={() => setChange({ ...DEFAULTS, leeway: level })}>
            Change how it runs…
          </button>
        )}
      </footer>
    </aside>
  );
}
