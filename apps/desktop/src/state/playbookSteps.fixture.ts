// The shared fixture's draft (crates/kaava-ipc/fixtures/playbook_studio.json holds what `toJson`
// writes for it; the supervisor's parser takes that text whole: format.rs's test). Tests only.
import type { Draft } from './playbookSteps';

export const STUDIO_FIXTURE: Draft = {
  name: 'Ship it',
  project: 'C:\\Work\\App',
  steps: [
    { id: 'plan', to: 'lead', mode: 'plan', effort: 'high', model: 'opus', when: 'now', text: 'Plan {goal} in docs/BUILD-PLAN.md, then wait for my go-ahead.' },
    { id: 'build', to: 'step:plan', mode: 'delegate', effort: 'medium', when: 'finished:plan', text: 'Build phase 1 with subagents.' },
    { id: 'review', to: 'new_isolated', count: 2, mode: 'review', effort: 'low', model: 'opus', when: 'finished:plan', text: "Review the plan for {goal}. Don't edit." },
    { id: 'merge', to: 'step:plan', mode: 'ask', effort: 'high', when: 'finished:build,review', text: 'Both are done: merge what passed review.' },
  ],
};
