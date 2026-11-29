// The Chief of Staff on the Build Map (docs/plans/2026-11-28-chief-of-staff-teams.md, §2.4-§2.10),
// its own lazy chunk (`CosBoard`), loaded by ui/BuildMap.tsx only for a plan with a Chief of Staff
// block (`cos`) while the supervisor lists FEATURE_COS, so the Build Map's own chunk stays as it was
// but for a few lines. In the header: the leeway chip, **Phases · Graph** (a v2 plan with its
// frontier opens in Graph), and **Log**. In the body: the Log panel (its chunk, `CosLog`), the
// Graph view (its chunk, `BuildMapGraph`) in the phases board's place, and the footer's cards
// (ui/Offers.tsx). Each view watches the folder while it shows; nothing ticks.
import type { ComponentChildren, JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { Plan } from '../state/buildmap';
import type { Actions } from '../state/store';
import { CosFoot, LeewayChip, type CosProps } from './Offers';

/** The Build Map's Chief of Staff switches, kept by the Build Map across renders. */
export interface Ui {
  /** Phases · Graph: null until the user picks (a v2 plan: Graph). */
  graph: boolean | null;
  log: boolean;
  /** The change parts (ui/CosChanges.tsx): the Change or add… sheet, or the history, open. */
  change?: 'sheet' | 'history' | null;
}

export interface BoardProps extends CosProps {
  actions: Actions;
  /** The raw plan and its frontier, as the supervisor sent them. */
  raw: Record<string, unknown>;
  frontier: unknown;
  /** The timeline is scrubbed back: the phases board of then, no graph, no cards. */
  past: boolean;
  ui: Ui;
  setUi: (u: Ui) => void;
}

const chunks: { g?: typeof import('./BuildMapGraph'); l?: typeof import('./CosLog') } = {};
function useChunk<K extends keyof typeof chunks>(k: K, load: () => Promise<NonNullable<(typeof chunks)[K]>>, on: boolean): (typeof chunks)[K] {
  const [, loaded] = useState(0);
  useEffect(() => {
    if (on && !chunks[k]) void load().then((m) => ((chunks[k] = m), loaded(1)));
  }, [on]);
  return on ? chunks[k] : undefined;
}

const isV2 = (p: BoardProps): boolean => p.raw.v2 === true && p.frontier !== undefined;

export function CosHead(p: BoardProps): JSX.Element {
  const { ui, setUi } = p;
  const graph = ui.graph !== false;
  return (
    <>
      <LeewayChip {...p} />
      {isV2(p) && !p.past && (
        <button type="button" class="btn btn-ghost" data-view={graph ? 'graph' : 'phases'} aria-label={graph ? 'Show the phases' : 'Show the graph'} onClick={() => setUi({ ...ui, graph: !graph })}>
          {graph ? 'Phases · ‹Graph›' : '‹Phases› · Graph'}
        </button>
      )}
      <button type="button" class="btn btn-ghost" aria-pressed={ui.log} onClick={() => setUi({ ...ui, log: !ui.log })}>
        Log
      </button>
    </>
  );
}

export function CosBody(p: BoardProps & { plan: Plan; children: ComponentChildren }): JSX.Element {
  const { ui, setUi } = p;
  const G = useChunk('g', () => import('./BuildMapGraph'), isV2(p) && ui.graph !== false && !p.past);
  const L = useChunk('l', () => import('./CosLog'), ui.log);
  return (
    <>
      {L && <L.CosLog {...p} integration={p.cosPlan.integration} onClose={() => setUi({ ...ui, log: false })} />}
      {G ? <G.GraphView {...p} /> : p.children}
      {!p.past && <CosFoot {...p} />}
    </>
  );
}
