// @vitest-environment jsdom
// Where a user looks to add a workspace (first real use: "there's no new project button?"): the
// Workspaces + opens the path box (Add a folder: an existing folder becomes a project) with New
// project… at its top when the supervisor lists `project_create`; and with no project at all yet,
// the empty screen offers both.
import { afterEach, describe, expect, it } from 'vitest';
import { newProjectLink } from '../newProject';
import { createStore } from '../state/store';
import { byRole, mount } from '../testing/render';
import { world } from '../testing/status-world';
import { Empty, Overlays } from './mount';
import { Sidebar } from './Sidebar';

let unmount: (() => void) | null = null;
afterEach(() => {
  unmount?.();
  unmount = null;
  newProjectLink.on = false;
});

function open(on: boolean) {
  newProjectLink.on = on;
  const w = world({ Work: [1] });
  unmount = mount(
    <>
      <Sidebar store={w.store} actions={w.actions} />
      <Overlays store={w.store} actions={w.actions} />
    </>,
  ).unmount;
  const plus = document.querySelector<HTMLButtonElement>('[data-opens="pathbox"]')!;
  plus.click();
  return { w, plus };
}

const newRow = (): HTMLElement | undefined => byRole(document.body, 'button', /^New project…/)[0];
const pathInput = (): HTMLInputElement | null => document.querySelector<HTMLInputElement>('input[aria-label="Folder to open as a project"]');

describe('the Workspaces +', () => {
  it('opens the path box (Add a folder) with New project… first when the supervisor can make one', () => {
    const { w, plus } = open(true);
    expect(w.store.overlay.value?.kind).toBe('pathbox');
    expect(pathInput(), 'the path box is open').not.toBeNull();
    expect(document.activeElement, 'typing a path still works at once').toBe(pathInput());
    expect(plus.title).toContain('new project');
    const row = newRow()!;
    expect(row, 'New project… is offered').toBeDefined();
    expect(row.compareDocumentPosition(pathInput()!) & Node.DOCUMENT_POSITION_FOLLOWING, 'before the path').toBeTruthy();
    row.click();
    expect(w.store.overlay.value).toEqual({ kind: 'newProject', anchor: null });
    expect(pathInput(), 'the path box closed').toBeNull();
  });

  it('offers no New project… when the supervisor does not list project_create', () => {
    const { w } = open(false);
    expect(w.store.overlay.value?.kind).toBe('pathbox');
    expect(pathInput()).not.toBeNull();
    expect(newRow()).toBeUndefined();
  });
});

describe('no project yet', () => {
  function empty(on: boolean) {
    newProjectLink.on = on;
    const store = createStore();
    const w = world({ Work: [1] });
    unmount = mount(<Empty store={store} actions={w.actions} />).unmount;
    return store;
  }

  it('offers Add a folder… (the path box) and New project…', () => {
    const store = empty(true);
    expect(document.body.textContent).toContain('No projects yet.');
    byRole(document.body, 'button', 'Add a folder…')[0].click();
    expect(store.overlay.value?.kind).toBe('pathbox');
    byRole(document.body, 'button', 'New project…')[0].click();
    expect(store.overlay.value).toEqual({ kind: 'newProject', anchor: null });
  });

  it('only Add a folder… without project_create', () => {
    empty(false);
    expect(byRole(document.body, 'button', 'Add a folder…')).toHaveLength(1);
    expect(byRole(document.body, 'button', 'New project…')).toHaveLength(0);
  });
});
