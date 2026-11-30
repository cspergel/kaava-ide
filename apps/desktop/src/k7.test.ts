// K7, the bundle gate, on the built app (scripts/k7.mjs: `vite build` into a temporary folder, about
// 2 s, then gzip level 9): the main JS and CSS under their budgets, each lazy chunk under its plan's
// cap, and the code that runs only after a first use kept out of the main bundle (the bundle-trim
// lane, 2026-11-26). `pnpm k7` prints the same sizes.
import { beforeAll, describe, expect, it } from 'vitest';
import { BUDGETS, measure, overBudget, type Measure } from '../scripts/k7.mjs';

let m: Measure;
beforeAll(async () => {
  m = await measure();
}, 60_000);

describe('K7: the built bundle', () => {
  it('keeps the main JS, the main CSS and every lazy chunk under its budget', () => {
    expect(m.mainJs, `main JS ${m.mainJs} bytes gzip`).toBeLessThanOrEqual(BUDGETS.mainJs);
    expect(m.mainCss, `main CSS ${m.mainCss} bytes`).toBeLessThanOrEqual(BUDGETS.mainCss);
    expect(overBudget(m)).toEqual([]);
  });

  it('loads Preact with the main bundle, and nothing else before it', () => {
    expect(m.statics.index).toEqual(['jsxRuntime']);
  });

  // What runs only after a first use, each in a lazy chunk (the main bundle imports it dynamically).
  const lazy: Array<[string, string]> = [
    ['src/ui/RailCollision.tsx', "the radar's rail line"],
    ['src/ui/QueueCollisions.tsx', "the radar's queue group and pill count"],
    ['src/ui/collisionStrip.ts', "the radar's strips"],
    ['src/state/collisionViews.ts', "the radar's banner, line and queue models"],
    ['src/ui/Collision.tsx', 'the banner'],
    ['src/ui/IsolatePopover.tsx', 'Isolate'],
    ['src/state/composeLogic.ts', "the composer's words and Send"],
    ['src/ui/Composer.tsx', 'the composer'],
    ['src/ui/Timeline.tsx', 'the timeline'],
    ['src/state/timeline.ts', "the timeline's model"],
    ['src/ui/BuildMap.tsx', 'the Build Map'],
    ['src/state/buildmap.ts', "the Build Map's model"],
    ['src/ui/BuildMapTimeline.tsx', "the Build Map's timeline (the controller plan, M2.6)"],
    ['src/state/planTimeline.ts', "the Build Map timeline's model"],
    ['src/state/permissionMode.ts', "the shown permission mode's words (M2.9)"],
    ['src/state/usage.ts', 'the usage meter model'],
    ['src/ui/ReviewCard.tsx', 'the review card'],
    ['src/ui/alerts-css.ts', "the toast's and the queue's CSS"],
    ['src/ui/Profiles.tsx', 'Customize → Profiles (the adapters plan, Task B4)'],
    ['src/ui/ProjectModel.tsx', 'a project’s Model and effort (the adapters plan, "Decided 2026-11-27")'],
    ['src/state/runs.ts', "playbooks and runs: the messages, Send ▸ (the controller plan, M2.4)"],
    ['src/ui/RunStrip.tsx', 'the run strip (M2.4)'],
    ['src/ui/Studio.tsx', 'Strategy Studio (M2.5)'],
    ['src/state/playbookSteps.ts', "Studio's step model and tree (M2.5)"],
    ['src/ui/TeamBuilder.tsx', 'Team Builder (2026-11-27)'],
    ['src/state/teams.ts', "Team Builder's tree, check and prompts (2026-11-27)"],
    ['src/ui/AgentFiles.tsx', "Team Builder's per-agent models flow (2026-11-28)"],
    ['src/ui/CosStart.tsx', 'the Chief of Staff sheet (its plan, §2.1)'],
    ['src/ui/Questions.tsx', "the Chief of Staff's questions panel (§2.2)"],
    ['src/state/cosPrompts.ts', "the Chief of Staff's prompts (§4.1, §4.2)"],
    ['src/state/teamShape.ts', 'the team shaped from the graph (§2.3b)'],
    ['src/ui/TeamControls.tsx', "a running team's Interrupt… and Stop… (M3.2)"],
    ['src/state/teamControls.ts', "team controls' members and reach (M3.2)"],
    ['src/ui/TeamTasks.tsx', "an agent team's task list on the Build Map (M3.1)"],
    ['src/state/agentTeams.ts', "agent teams' reader and teammates via the lead (M3.1)"],
    ['src/ui/StartPresets.tsx', "Start's presets (M2.4)"],
    ['src/ui/PlanPresets.tsx', 'the planning presets (planning presets for an existing project)'],
    ['src/state/playbooks.ts', "the chips' and the presets' words"],
    ['src/ui/Quit.tsx', 'Quit Kaava… and its one-time note (the Phase 1 plan, "Decided 2026-11-27")'],
    // The Chief of Staff plan (lane CS-C, CS11): its views and their model.
    ['src/ui/CosBoard.tsx', "the Build Map's Chief of Staff part"],
    ['src/ui/Offers.tsx', 'the leeway chip, the Acknowledge and offer cards, the Effect line'],
    ['src/ui/BuildMapGraph.tsx', 'the Graph view'],
    ['src/ui/GraphDetail.tsx', "the Graph view's ticket detail (CM-B0)"],
    ['src/state/frontier.ts', "the Graph view's model"],
    ['src/ui/CosLog.tsx', 'the Log panel'],
    ['src/state/cosView.ts', "the Chief of Staff's message checked, and its words"],
    ['src/ui/cosFill.ts', "the Chief of Staff's composer fills"],
    ['src/ui/ReviewAxes.tsx', "the review card's two axes"],
    // Smart mode (the Chief of Staff plan, Part S): Team Builder's row, the Spend view, their model.
    ['src/ui/SmartLead.tsx', "Team Builder's Models: Fixed · Smart, budget and allowlist"],
    ['src/ui/CosSpend.tsx', "the Build Map's Spend view"],
    ['src/state/spend.ts', "Smart mode's spend, budgets and drill-down words"],
    // Change requests and mockups (the change-requests plan, CM12).
    ['src/ui/CosChange.tsx', 'the Change or add… sheet and the mockups zone'],
    ['src/ui/CosChanges.tsx', "the Build Map's change chip, cards and history"],
    ['src/state/changes.ts', 'the change-request prompt, chip and history words'],
    ['src/state/mockups.ts', 'the mockups, shots, look pairs and the inbox hub'],
    ['src/state/mockupText.ts', 'the words a staged mockup brings into a prompt'],
    ['src/ui/briefTweak.ts', "a brief tweak's Accept (moved out of the Build Map's cards)"],
    ['src/ui/MockupCompare.tsx', "the compare overlay, Capture… and the review card's Look row"],
    // New project (docs/plans/2026-11-29-new-project.md): the sheet and its model.
    ['src/ui/NewProject.tsx', 'the New project sheet'],
    ['src/state/newProject.ts', "New project's name check, files and message"],
    ['src/ui/Walkthrough.tsx', 'the two doors and Go'],
    ['src/ui/WalkWatch.tsx', 'the Watch view'],
    ['src/state/walkthrough.ts', "the doors' model: plans found, the team suggestion, the brief"],
    ['src/ui/RunOptions.tsx', 'the defaults line and Customize…'],
    ['src/state/runDefaults.ts', 'the run defaults and Change how it runs'],
    // The ACP tab (the ACP plan, Task X6; AA1: nothing of it loads for a Claude-only user).
    ['src/ui/acp/AcpUi.tsx', 'the ACP tab: conversation, tool and permission cards, composer, mode sheet'],
    ['src/ui/acp/model.ts', "the ACP tabs' model"],
    ['src/ui/acp/text.tsx', "agent text as text (AA10)"],
  ];
  it.each(lazy)('keeps %s (%s) out of the main bundle', (id) => {
    expect(m.modules.index).not.toContain(id);
    expect(Object.values(m.modules).some((mods) => mods.includes(id)), `${id} is built`).toBe(true);
  });

  it("keeps the signals, the protocol and the main module out of the Chief of Staff's chunks", () => {
    for (const name of ['CosBoard', 'BuildMapGraph', 'GraphDetail', 'CosChange', 'CosChanges', 'MockupCompare', 'mockups', 'CosLog', 'cosFill', 'CosSpend', 'SmartLead', 'spend']) {
      expect(m.modules[name], `${name} is built`).toBeDefined();
      expect(m.modules[name].filter((id) => /@preact[\\/]signals|src\/(protocol|main)\.ts|src\/state\/cos\.ts/.test(id)), name).toEqual([]);
    }
  });

  it("keeps the signals, the protocol and the main module out of the ACP tab's chunk", () => {
    expect(m.modules.AcpUi, 'AcpUi is built').toBeDefined();
    expect(m.modules.AcpUi.filter((id) => /@preact[\\/]signals|src\/(protocol|main)\.ts/.test(id))).toEqual([]);
  });

  it("keeps Tauri's window class out of the main bundle (src/appwindow.ts makes its six calls)", () => {
    expect(m.modules.index.filter((id) => /@tauri-apps[\\/]api[\\/](window|dpi|image)\.js$/.test(id))).toEqual([]);
    expect(m.modules.index).toContain('src/appwindow.ts');
  });

  it("keeps the toast's, the queue's and the radar line's CSS out of the main CSS (the queue's frame stays)", () => {
    for (const sel of ['.toast{', '.toast-ico{', '.q-item{', '.q-head{', '.rail-coll{']) expect(m.mainCssText, sel).not.toContain(sel);
    expect(m.mainCssText).toContain('.queue{');
    expect(m.chunks['alerts-css'].gzip).toBeGreaterThan(1000);
  });

  it("keeps the planning presets' CSS out of the main CSS (it comes with their chunk)", () => {
    expect(m.mainCssText).not.toContain('.plan-presets');
  });
});
