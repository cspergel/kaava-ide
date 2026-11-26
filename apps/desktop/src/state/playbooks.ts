// The Start chips (the controller plan, M1.4; §2.3): one-step playbooks, as data. Each is a prompt
// template, a default recipient (the project's lead tab: the Claude tab with the lowest chip, ①
// unless it was closed) and a default Mode. Choosing one fills the composer; nothing is sent until
// the user's Enter. Imported only by ui/Start.tsx, so this lives in the Start chunk.
//
// The user's model preference (2026-11-25): Opus at different effort levels, never Haiku. A chip
// names the effort it suits (`effort`), shown beside it; Kaava never types `/effort` or `/model`
// for the user (the composer types exactly what the user sends). The effort is a hint to type it.
import type { Mode } from './compose';

export interface Playbook {
  id: 'build' | 'fix' | 'refactor' | 'plan' | 'review';
  label: string;
  mode: Mode;
  /** The field's text: `▌` marks where the caret goes (the user's words), and is not kept. */
  text: string;
  /** The Opus effort level it suits (a hint shown beside it, never typed by Kaava). */
  effort: 'low' | 'medium' | 'high';
}

/** Where the caret goes in a playbook's text. */
export const CARET = '▌';

export const PLAYBOOKS: readonly Playbook[] = [
  {
    id: 'build',
    label: 'Build a feature',
    mode: 'delegate',
    effort: 'medium',
    text: 'Build: ▌. Write the plan into `docs/BUILD-PLAN.md` first (phases, tasks with ids, dependencies), keep it current as you go, use subagents for independent tasks, and run the tests before saying a task is done.',
  },
  { id: 'fix', label: 'Fix an issue', mode: 'plan', effort: 'high', text: 'Fix: ▌. Reproduce it with a failing test first, then fix it, then show the test passing.' },
  { id: 'refactor', label: 'Refactor', mode: 'plan', effort: 'medium', text: "Refactor ▌ without changing behaviour. List what you'll change and why, then wait for my go-ahead." },
  { id: 'plan', label: 'Plan & delegate', mode: 'delegate', effort: 'high', text: 'Plan ▌ as phases and tasks in `docs/BUILD-PLAN.md`, then start the first phase with subagents.' },
  { id: 'review', label: 'Review & QA', mode: 'review', effort: 'low', text: "Review ▌ with three subagents, one each for correctness, security and tests. Report findings; don't edit." },
];

/** A playbook's text without its caret mark, and where the caret goes. */
export function fill(p: Playbook): { text: string; caret: number } {
  const at = p.text.indexOf(CARET);
  return at < 0 ? { text: p.text, caret: p.text.length } : { text: p.text.slice(0, at) + p.text.slice(at + CARET.length), caret: at };
}
