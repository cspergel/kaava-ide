// Strategy Studio (the controller plan, M2.5), its own lazy chunk with its CSS. A compact sheet for
// one project ("Decided 2026-11-27": Mission Control is the entry point; the Studio is a compact
// sheet), opened from its Mission Control row (Presets…), or from Start (Edit presets…, or a preset
// to run). Three ways in ("Decided 2026-11-27 (the user): Studio = Describe / Presets / Visual
// builder (tree) with model and effort pickers"), and the JSON as an advanced view:
//
// - **Describe:** the user's words go into the composer as a request for a playbook, to a Claude
//   tab they pick or a new one; **their Enter sends it** (Kaava never calls a model itself). When
//   that tab's turn ends, the newest `kaava-playbook` block of its reply is read from its
//   transcript (read-only, `playbook_reply`), checked by the supervisor's parser and loaded into the
//   builder for review; a block that doesn't parse shows its line and column, with "Ask Claude to
//   fix it". Nothing runs until the user saves and starts it.
// - **Presets:** the project's saved ones, the built-ins, and Start's chips and planning presets
//   (state/playbooks.ts `startRows`, for what the project's survey found); a click loads one into
//   the builder.
// - **Builder:** the steps as a tree. A step waits on its parents (`when`): the steps with one
//   parent run in parallel, a step after several is a join (ready once all finished). Drag a step
//   onto another to put it after it (Shift: beside its other parents), onto Start to run at once;
//   from the keyboard, its Ready menu does the same, and Alt+↑/↓ moves it in the list. Each step
//   has its recipient, Mode, model, effort, ready-when and text with `{goal}`.
// - **Model and effort:** a new tab starts with them in its environment (as a launch profile sets
//   variables); to a running tab they are hints. Kaava never types `/model` or `/effort`.
// - **Dry run** shows exactly what each step would send and to whom, its refusals and the
//   shared-copy warning; **Save** keeps the preset for this project; **Run plan** starts the run
//   from a fresh dry run (typing nothing) and puts step 1 in the composer.
import type { JSX } from 'preact';
import { useEffect, useRef, useState } from 'preact/hooks';
import { runsLink, type PlannedStep, type PlaybookStep, type Recipient, type StudioOpen } from '../runs';
import { actsAlone, modeWord } from '../state/permissionMode';
import { addStep, depths, dropOn, EFFORTS, describeRequest, fixRequest, fromInfo, fromJson, MAX_STEPS, MODES, moveStep, removeStep, setStep, toChoices, toJson, whenChoices, type Draft } from '../state/playbookSteps';
import { CARET, startRows, type Playbook } from '../state/playbooks';
import { askReply, bind, deletePreset, dryRun, MODE_WORD, openCos, openPreset, openTeam, presetsFor, refusalWords, savePreset, startRun, tabWord, whenWords } from '../state/runs';
import type { Actions, Store } from '../state/store';
import { adoptCss } from './adopt-css';
import { Icon } from './icons';
import { clockTime } from './names';
import css from './studio.css?inline';

bind(runsLink);

interface Props {
  store: Store;
  actions: Actions;
}

/** How often the sheet rendered (tests' counter). */
export const studioCounters = { sheet: 0 };

type View = 'describe' | 'presets' | 'builder' | 'json';
const VIEWS: Array<[View, string]> = [['describe', 'Describe'], ['presets', 'Presets'], ['builder', 'Builder'], ['json', 'JSON']];
const MODELS: Array<[string, string]> = [['', "Claude's default"], ['opus', 'Opus'], ['sonnet', 'Sonnet']];
const NEW_TAB = 0;

export function Studio(props: Props): JSX.Element | null {
  adoptCss('studio', css);
  const open = runsLink.studio.value;
  return open ? <Sheet {...props} open={open} key={`${open.project}#${open.id ?? ''}#${open.preview ? 'p' : ''}`} /> : null;
}

function close(p: Props): void {
  runsLink.studio.value = null;
  if (!p.store.plans.open.peek()) p.actions.focusTerminal();
}

const opt = ([v, label]: [string, string]): JSX.Element => (
  <option value={v} key={v}>
    {label}
  </option>
);

/** "Opus · high", the model first when the step names one. */
const suits = (s: { model?: string; effort: string }): string => `${s.model ? `${s.model[0].toUpperCase()}${s.model.slice(1)} · ` : ''}${s.effort}`;

/** A Start row (state/playbooks.ts) as a one-step draft: where its words go (`▌`), if anywhere, is `{goal}`. */
const chipDraft = (p: Playbook, folder: string): Draft => ({
  name: p.label,
  project: folder,
  steps: [{ id: 's1', to: 'lead', mode: p.mode, effort: p.effort, model: 'opus', when: 'now', text: p.text.replace(CARET, '{goal}') }],
});

/** The goal a dry run puts in for `{goal}` when none is typed: Start's placeholder rule, selected on Send ▸ and refused by Send until replaced. */
const NO_GOAL = '‹the goal›';

function Sheet(props: Props & { open: StudioOpen }): JSX.Element {
  studioCounters.sheet++;
  const { store, actions, open } = props;
  const folder = open.folder;
  const list = presetsFor(runsLink.playbooks.value, folder);
  const chosen = list.find((p) => p.id === open.id);
  // The project's live Claude tabs, by chip: who Describe asks, and what a `pick` step may go to.
  const tabs = store.sessions.value.filter((f) => f.program === 'claude' && f.alive && !f.before && f.project === open.project).sort((a, b) => a.chip - b.chip);
  const [draft, setDraft] = useState<Draft>(() => (chosen ? fromInfo(chosen, folder) : addStep({ name: 'My preset', project: folder, steps: [] })));
  // A built-in is read-only until duplicated; Save writes over the saved preset shown (none: a new one).
  const [locked, setLocked] = useState(chosen?.builtin === true);
  const id = chosen && !chosen.builtin ? chosen.id : undefined;
  const [view, setView] = useState<View>(chosen ? 'builder' : 'describe');
  const [text, setText] = useState<string | null>(null);
  const [textErr, setTextErr] = useState<string | null>(null);
  const [goal, setGoal] = useState('');
  const [picks, setPicks] = useState<Record<string, number>>({});
  const [isolate, setIsolate] = useState(false);
  const [asked, setAsked] = useState<string | null>(null);
  const [del, setDel] = useState(false);
  const [note, setNote] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [words, setWords] = useState('');
  const [askTo, setAskTo] = useState(tabs[0]?.id ?? NEW_TAB);
  const [waiting, setWaiting] = useState<{ session: number; after: number } | null>(null);
  const root = useRef<HTMLElement>(null);
  const was = useRef<string | undefined>(undefined);
  const reply = runsLink.reply.value;
  const json = text ?? toJson(draft);
  const ids = draft.steps.map((s) => s.id);
  const pickList = Object.entries(picks).map(([step, session_id]) => ({ step, session_id }));
  const key = `${json}\n${goal}\n${JSON.stringify(pickList)}`;
  const check = (): void => {
    setAsked(key);
    dryRun(folder, { text: json }, goal.trim() ? goal : NO_GOAL, pickList);
  };
  // The dry run shown is this draft's, for this goal and these picks: Run plan starts only that.
  const plan = reply?.type === 'run_plan' && asked === key ? reply : null;
  // Describe's tab: the one picked, or the new one once it appeared (the composer's To).
  const target = waiting ? waiting.session || (store.composer.awaitingTab.value ? NEW_TAB : (store.composer.to.value[0] ?? NEW_TAB)) : NEW_TAB;
  const state = target ? store.status.value.sessions.get(target)?.state : undefined;
  useEffect(() => {
    root.current?.focus();
    if (open.preview) check();
  }, []);
  // Its turn ended after the request: its reply is read (an event, never a timer).
  useEffect(() => {
    if (waiting && target && was.current === 'working' && state !== 'working') askReply(target, waiting.after);
    was.current = state;
  }, [state, target]);
  useEffect(() => {
    if (reply?.type === 'saved' && !id) {
      // A new preset saved: the sheet shows it from now on (later Saves write over it).
      const mine = runsLink.playbooks.peek().filter((p) => !p.builtin && p.name === draft.name);
      const newest = mine.reduce<(typeof mine)[number] | undefined>((a, p) => (!a || p.updated > a.updated ? p : a), undefined);
      if (newest) runsLink.studio.value = { ...open, id: newest.id, preview: false };
    }
    if (reply?.type !== 'playbook_reply' || !waiting || reply.session_id !== target) return;
    if (!reply.text) return setNote(`No kaava-playbook block in ${tabWord(store, target)}'s reply yet.`);
    if (reply.message) return setNote(null);
    const r = fromJson(reply.text);
    if ('error' in r) return setNote(r.error);
    load({ ...r.draft, project: folder });
    setWaiting(null);
    setNote(`${tabWord(store, target)}'s draft is loaded: check it, then Save. Nothing runs until you start it.`);
  }, [reply]);
  const edit = (d: Draft): void => {
    setDraft(d);
    setText(null);
  };
  const load = (d: Draft): void => {
    edit(d);
    setLocked(false);
    setView('builder');
  };
  /** Puts `words` in the composer for tab `to` (none: a new Claude tab, started on this click); the user's Enter sends it. */
  const ask = (words: string, to: number): void => {
    const c = store.composer;
    c.play({ mode: 'ask', text: words, caret: [0, 0], to: to ? [to] : [] });
    c.summon();
    if (!to) c.newTab(() => actions.spawn('claude'));
    setWaiting({ session: to, after: Date.now() });
    setNote('Press Enter in the composer to send it; the draft loads here when Claude has answered.');
  };
  const toView = (v: View): void => {
    if (view === 'json' && text !== null) {
      const r = fromJson(text);
      if ('error' in r) return setTextErr(r.error);
      edit({ ...r.draft, project: folder });
    }
    setTextErr(null);
    setView(v);
  };
  const save = (): void => {
    const r = fromJson(json);
    savePreset(id, 'draft' in r ? toJson({ ...r.draft, project: folder }) : json);
  };
  const presets: Array<[string, string, () => void]> = [
    ...list.map((p): [string, string, () => void] => [p.id, `${p.name}${p.builtin ? ' (built-in)' : p.team ? ' (team)' : ''} · ${p.steps.length} step${p.steps.length === 1 ? '' : 's'}`, () => openPreset(open.project, folder, p, false)]),
    ...startRows(store.plans.surveys.value.get(open.project)).rows.map((p): [string, string, () => void] => [`chip:${p.id}`, `${p.label} · 1 step`, () => load(chipDraft(p, folder))]),
    ['team:opus', 'Opus lead + Opus team · Team Builder', () => openTeam(open.project, folder, 'opus')],
    ['cos', 'Chief of Staff… · interview, spec, tickets, team', () => openCos(open.project, folder)],
  ];
  const who = (r: Recipient): string => {
    if (r.new) return r.new.isolated ? `a new isolated session (${r.new.isolated.name})` : 'a new Claude tab';
    const mode = modeWord(r.permission_mode);
    return `${tabWord(store, r.session_id ?? -1)}${mode ? ` (${mode})` : ''}`;
  };
  const planned = (s: PlannedStep, i: number): JSX.Element => {
    const fresh = s.to.some((r) => r.new);
    return (
      <li class="st-step" key={s.id}>
        <p class="st-row">
          <span class="st-n">{i + 1}</span>
          {`To ${s.to.map(who).join(', ') || 'no one'} · ${MODE_WORD[s.mode]} · ${fresh ? 'starts with' : 'suits'} ${suits(s)} · ${whenWords(s.when, ids)}`}
        </p>
        <p class="st-text">{s.text}</p>
        {s.refused && <p class="st-warn">{`Refused: ${refusalWords(s.refused)}`}</p>}
        {s.mode === 'plan' && s.to.some((r) => actsAlone(r.permission_mode)) && <p class="st-warn">Its tab may act without asking: Plan first only asks it to plan first.</p>}
        {draft.steps[i]?.to === 'pick' && (
          <select aria-label={`The tab step ${i + 1} goes to`} value={picks[s.id] ?? ''} onChange={(e) => setPicks({ ...picks, [s.id]: Number(e.currentTarget.value) })}>
            <option value="">Pick a tab…</option>
            {tabs.map((t) => opt([String(t.id), tabWord(store, t.id)]))}
          </select>
        )}
      </li>
    );
  };
  const depth = depths(draft.steps);
  const node = (s: PlaybookStep, i: number): JSX.Element => {
    const set = (patch: Partial<PlaybookStep>): void => edit(setStep(draft, i, patch));
    const sel = (label: string, value: string, choices: Array<[string, string]>, on: (v: string) => void, title?: string): JSX.Element => (
      <select aria-label={`Step ${i + 1}: ${label}`} title={title} disabled={locked} value={value} onChange={(e) => on(e.currentTarget.value)}>
        {choices.map(opt)}
      </select>
    );
    const models = MODELS.some(([m]) => m === (s.model ?? '')) ? MODELS : [...MODELS, [s.model!, s.model!] as [string, string]];
    return (
      <li
        class={`st-step${dragging === s.id ? ' dragging' : ''}`}
        key={s.id}
        style={{ marginLeft: `${depth[i] * 14}px` }}
        draggable={!locked}
        onDragStart={() => setDragging(s.id)}
        onDragEnd={() => setDragging(null)}
        onDragOver={(e) => e.preventDefault()}
        onDrop={(e) => {
          e.preventDefault();
          e.stopPropagation();
          if (dragging) edit(dropOn(draft, dragging, s.id, e.shiftKey));
          setDragging(null);
        }}
        onKeyDown={(e) => {
          if (!e.altKey || (e.key !== 'ArrowUp' && e.key !== 'ArrowDown') || locked) return;
          e.preventDefault();
          const d = moveStep(draft, i, e.key === 'ArrowUp' ? -1 : 1);
          if (d) edit(d);
        }}
      >
        <div class="st-row">
          <span class="st-n" title="Drag onto a step to put it after that one (Shift: beside its other parents)">{i + 1}</span>
          {sel('goes to', s.to, toChoices(draft, i), (to) => set({ to, ...(to.startsWith('new') ? {} : { count: undefined }) }))}
          {s.to.startsWith('new') && sel('new tabs', String(s.count ?? 1), ['1', '2', '3', '4'].map((n) => [n, `× ${n}`]), (n) => set({ count: Number(n) }))}
          {sel('Mode', s.mode, MODES.map((m) => [m, MODE_WORD[m]]), (mode) => set({ mode: mode as PlaybookStep['mode'] }))}
          {sel('model', s.model ?? '', models, (m) => set({ model: m || undefined }), 'A new tab starts with it (ANTHROPIC_MODEL); to a running tab, a hint')}
          {sel('effort', s.effort, EFFORTS.map((x) => [x, x]), (effort) => set({ effort: effort as PlaybookStep['effort'] }), 'A new tab starts with it (CLAUDE_CODE_EFFORT_LEVEL, which /effort in that tab then cannot change); to a running tab, a hint. Kaava never types /effort or /model.')}
          {sel('ready', s.when, whenChoices(draft, i), (when) => set({ when }), 'Also moves it in the tree')}
          {!locked && (
            <button type="button" class="icon-btn" aria-label={`Remove step ${i + 1}`} disabled={draft.steps.length === 1} onClick={() => edit(removeStep(draft, i))}>
              <Icon name="x" />
            </button>
          )}
        </div>
        <textarea aria-label={`Step ${i + 1}: text`} rows={2} readOnly={locked} value={s.text} onInput={(e) => set({ text: e.currentTarget.value })} />
      </li>
    );
  };
  const refusedReply = reply?.type === 'playbook_reply' && waiting && reply.session_id === target && reply.text && reply.message ? reply : null;
  return (
    <section
      class="studio"
      role="dialog"
      aria-label={`Strategy Studio · ${store.projects.value.find((p) => p.key === open.project)?.name ?? folder}`}
      tabIndex={-1}
      ref={root}
      onKeyDown={(e) => {
        if (e.key !== 'Escape') return;
        e.preventDefault();
        e.stopPropagation();
        close(props);
      }}
    >
      <header class="st-head">
        <h2>Strategy Studio</h2>
        <span class="st-note">{chosen ? chosen.name : draft.name}</span>
        <button type="button" class="btn" title="Team Builder: a lead, team leads and their subagents" onClick={() => openTeam(open.project, folder)}>
          Team…
        </button>
        <button type="button" class="icon-btn" aria-label="Close Strategy Studio" onClick={() => close(props)}>
          <Icon name="x" />
        </button>
      </header>
      <div class="st-tabs" role="tablist">
        {VIEWS.map(([v, label]) => (
          <button type="button" role="tab" class="btn" aria-selected={view === v} key={v} onClick={() => toView(v)}>
            {label}
          </button>
        ))}
      </div>
      {view === 'describe' && (
        <>
          <textarea aria-label="Describe the strategy" rows={4} maxLength={2000} placeholder="What should the agents do, in what order? e.g. plan with the lead, then two reviewers in parallel, then merge." value={words} onInput={(e) => setWords(e.currentTarget.value)} />
          <p class="st-row">
            <span class="st-note">{`${words.length}/2000 · ask`}</span>
            <select aria-label="Ask" value={askTo} onChange={(e) => setAskTo(Number(e.currentTarget.value))}>
              {[...tabs.map((t): [string, string] => [String(t.id), tabWord(store, t.id)]), [String(NEW_TAB), 'a new Claude tab'] as [string, string]].map(opt)}
            </select>
            <button type="button" class="btn btn-quiet" disabled={words.trim().length === 0} onClick={() => ask(describeRequest(words), askTo)}>
              Ask Claude to draft it
            </button>
            {waiting && target !== NEW_TAB && (
              <button type="button" class="btn" onClick={() => askReply(target, waiting.after)}>
                Read the reply
              </button>
            )}
          </p>
          <p class="st-row">
            {presets.slice(0, 3).map(([k, label, go]) => (
              <button type="button" class="btn" key={k} onClick={go}>
                {label.split(' · ')[0]}
              </button>
            ))}
          </p>
        </>
      )}
      {refusedReply && (
        <p class="st-err" role="alert">
          {`${tabWord(store, target)}'s draft doesn't parse: ${refusedReply.line ? `line ${refusedReply.line}${refusedReply.column ? `, column ${refusedReply.column}` : ''}: ` : ''}${refusedReply.message}`}
          <button type="button" class="btn" onClick={() => ask(fixRequest(refusedReply.line ? `line ${refusedReply.line}, column ${refusedReply.column ?? 1}: ` : '', refusedReply.message!), target)}>
            Ask Claude to fix it
          </button>
        </p>
      )}
      {view === 'presets' && (
        <ol aria-label="Presets">
          {presets.map(([k, label, go]) => (
            <li key={k}>
              <button type="button" class="btn st-preset" onClick={go}>
                {label}
              </button>
            </li>
          ))}
        </ol>
      )}
      {view === 'builder' && (
        <>
          <ol aria-label="Steps">
            <li
              class="st-start"
              onDragOver={(e) => e.preventDefault()}
              onDrop={(e) => {
                e.preventDefault();
                if (dragging) edit(dropOn(draft, dragging, null));
                setDragging(null);
              }}
            >
              Start: steps here run at once
            </li>
            {draft.steps.map(node)}
          </ol>
          {!locked && draft.steps.length < MAX_STEPS && (
            <p class="st-row">
              <button type="button" class="btn" onClick={() => edit(addStep(draft))}>
                + step
              </button>
              <span class="st-note">{'{goal} is put in from the goal below'}</span>
            </p>
          )}
        </>
      )}
      {view === 'json' && <textarea class="st-json" aria-label="The preset as JSON" readOnly={locked} value={json} onInput={(e) => setText(e.currentTarget.value)} />}
      {textErr && (
        <p class="st-err" role="alert">
          {textErr}
        </p>
      )}
      {note && (
        <p class="st-note" role="status">
          {note}
        </p>
      )}
      <p class="st-row">
        <input class="grow" aria-label="Preset name" readOnly={locked} value={draft.name} onInput={(e) => edit({ ...draft, name: e.currentTarget.value })} />
        <input class="grow" aria-label="Goal" placeholder="Goal: what {goal} stands for" value={goal} onInput={(e) => setGoal(e.currentTarget.value)} onKeyDown={(e) => e.key === 'Enter' && check()} />
        <button type="button" class="btn" onClick={check}>
          Dry run
        </button>
      </p>
      {plan && (
        <>
          <ol aria-label="Dry run">{plan.steps.map(planned)}</ol>
          {plan.shared_copy?.map((c) => (
            <p class="st-warn" key={c.steps.join()}>
              {`Steps ${c.steps.map((s) => ids.indexOf(s) + 1).join(' and ')} would both work in the shared copy at once. `}
              <label>
                <input type="checkbox" checked={isolate} onChange={(e) => setIsolate(e.currentTarget.checked)} /> Give each its own copy
              </label>
            </p>
          ))}
          {plan.new_tabs > 0 && <p class="st-note">{`Starts ${plan.new_tabs} new tab${plan.new_tabs === 1 ? '' : 's'}; an isolated session is a full checkout.`}</p>}
        </>
      )}
      {reply?.type === 'playbook_refused' && <p class="st-err" role="alert">{`${reply.line ? `Line ${reply.line}: ` : ''}${reply.message}`}</p>}
      {reply?.type === 'run_refused' && <p class="st-err" role="alert">{refusalWords({ reason: reply.reason, detail: reply.detail }).replace(/^./, (c) => c.toUpperCase())}</p>}
      <footer class="st-foot">
        <span class="st-note">{reply?.type === 'saved' ? `Saved ${clockTime(reply.at)}` : reply?.type === 'pending' ? 'Asking…' : 'Kaava never types /effort or /model'}</span>
        {locked && (
          <button type="button" class="btn" onClick={() => (setLocked(false), edit({ ...draft, name: `${draft.name} (copy)` }))}>
            Duplicate
          </button>
        )}
        {id && (
          <button type="button" class="btn" onClick={() => (del ? (deletePreset(id), close(props)) : setDel(true))}>
            {del ? `Delete ${draft.name}?` : 'Delete'}
          </button>
        )}
        {!locked && (
          <button type="button" class="btn" onClick={save}>
            Save
          </button>
        )}
        <button type="button" class="btn btn-quiet" disabled={!plan} title={plan ? 'Starts the run and puts step 1 in the composer' : 'Dry run first'} onClick={() => plan && startRun(store, plan, isolate ? (plan.shared_copy ?? []).flatMap((c) => c.steps) : [])}>
          Run plan
        </button>
      </footer>
    </section>
  );
}
