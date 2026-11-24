import { describe, expect, it } from 'vitest';
import { visibilityStep } from './visibility';

const streaming = { streaming: true, paused: false, alive: true };
const paused = { streaming: false, paused: true, alive: true };

describe('visibilityStep: the tab shown while the page is hidden (the window minimized)', () => {
  it('hiding the page pauses the tab shown; showing it again resumes it', () => {
    expect(visibilityStep(true, streaming, true)).toBe('pause');
    expect(visibilityStep(false, paused, true)).toBe('resume');
  });

  it('nothing changes without pause (an older supervisor, or no connection): the tab streams on', () => {
    expect(visibilityStep(true, streaming, false)).toBe('none');
    expect(visibilityStep(false, paused, false)).toBe('none');
  });

  it('an ended session is not paused: it writes nothing more, and a resume would cost a replay', () => {
    expect(visibilityStep(true, { ...streaming, alive: false }, true)).toBe('none');
  });

  it('a tab already paused stays so when hidden; a tab streaming when shown is left alone', () => {
    expect(visibilityStep(true, paused, true)).toBe('none');
    expect(visibilityStep(false, streaming, true)).toBe('none');
  });

  it('an ended tab paused while hidden (or restored hidden) is still resumed, to show its screen', () => {
    expect(visibilityStep(false, { ...paused, alive: false }, true)).toBe('resume');
  });

  it('a tab neither streaming nor paused (not attached yet) is left alone', () => {
    const idle = { streaming: false, paused: false, alive: true };
    expect(visibilityStep(true, idle, true)).toBe('none');
    expect(visibilityStep(false, idle, true)).toBe('none');
  });
});
