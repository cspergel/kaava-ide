// How a build runs, on the Go screens (the two doors: New project's sheet, and an existing
// project's) and in the Chief of Staff panel's "Change how it runs…": the defaults in one line
// (state/runDefaults.ts: Smart, architect Opus, leeway Goal) with a small Customize… link, which
// opens the team, the architect and the leeway. No question is asked before Go.
import type { JSX } from 'preact';
import { useState } from 'preact/hooks';
import type { Leeway } from '../runs';
import { ARCHITECT, ASKS, defaultsLine, TEAMS, type Architect, type RunOpts, type TeamChoice } from '../state/runDefaults';
import { adoptCss } from './adopt-css';
import css from './walk.css?inline';

/** A choice: a radio and its words. */
export function Opt(p: { name: string; checked: boolean; on: () => void; label: string; line?: string }): JSX.Element {
  return (
    <label class="wk-opt">
      <input type="radio" name={p.name} checked={p.checked} onChange={p.on} />
      <span>
        <b>{p.label}</b>
        {p.line && <span class="st-note">{p.line}</span>}
      </span>
    </label>
  );
}

/** The defaults' line and Customize… (`open`: the options shown from the start, as after it). */
export function RunOptions({ value: o, set, open = false }: { value: RunOpts; set: (o: RunOpts) => void; open?: boolean }): JSX.Element {
  adoptCss('walk', css);
  const [shown, show] = useState(open);
  return (
    <div class="walk wk-run" aria-label="How it runs">
      <p class="st-row">
        <span data-defaults="">{defaultsLine(o)}</span>
        {!shown && (
          <button type="button" class="btn btn-ghost" data-customize="" onClick={() => show(true)}>
            Customize…
          </button>
        )}
      </p>
      {shown && (
        <>
          <fieldset aria-label="Team">
            {(Object.keys(TEAMS) as TeamChoice[]).map((t) => (
              <Opt key={t} name="wk-team" checked={o.team === t} on={() => set({ ...o, team: t })} label={TEAMS[t].label} line={TEAMS[t].line} />
            ))}
          </fieldset>
          {o.team !== 'solo' && (
            <p class="st-row">
              <label>
                {'Architect '}
                <select aria-label="Architect" value={o.architect} onChange={(e) => set({ ...o, architect: e.currentTarget.value as Architect })}>
                  {(Object.keys(ARCHITECT) as Architect[]).map((a) => (
                    <option key={a} value={a}>
                      {ARCHITECT[a]}
                    </option>
                  ))}
                </select>
              </label>
              <span class="st-note">for cross-cutting design only</span>
            </p>
          )}
          <fieldset aria-label="Leeway">
            {(Object.keys(ASKS) as Leeway[]).map((l) => (
              <Opt key={l} name="wk-leeway" checked={o.leeway === l} on={() => set({ ...o, leeway: l })} label={ASKS[l].label} line={ASKS[l].line} />
            ))}
          </fieldset>
        </>
      )}
    </div>
  );
}
