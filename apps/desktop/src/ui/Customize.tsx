// The top bar's theme button and the header's Customize menu (DESIGN §2, §4, §12; plan Task 10).
// Customize has only rows that work today: Appearance (Theme: Dark · Light · Auto; Ambient light;
// the terminal font read from Windows Terminal, said, not chosen; Terminal colours: Match theme ·
// Always dark · Windows Terminal's scheme, with where the scheme came from), Layout & panels
// (Focus · Agents), and, with a supervisor that keeps state, Show the tour (src/tour) and When
// Kaava starts (Nothing · Tabs · Tabs and screens). Its other rows wait for what they control.
import type { JSX } from 'preact';
import { useEffect, useState } from 'preact/hooks';
import type { RestoreMode } from '../protocol';
import { flippedTheme, shownTheme, type Theme } from '../design/theme';
import { fontLabel } from '../terminalFont';
import type { TerminalColors } from '../terminalColors';
import type { Actions, Layout, Rect, Store } from '../state/store';
import { Icon, type IconName } from './icons';
import { Popover, rectOf, type CloseReason } from './Popover';
import { timelineLink } from '../timeline';
import { modelLink, profilesLink } from '../profiles';
import { pushLink } from '../push';
import { phoneStartLink } from '../phoneStart';

interface Props {
  store: Store;
  actions: Actions;
}

/** Dark ↔ light: the other of the theme on screen (auto included). Auto itself is in Customize. */
export function ThemeButton({ store, actions }: Props): JSX.Element {
  const shown = shownTheme(store.theme.value, store.osDark.value);
  const label = shown === 'dark' ? 'Switch to light theme' : 'Switch to dark theme';
  return (
    <button type="button" class="icon-btn" data-theme-toggle aria-label={label} title={label} onClick={() => actions.setTheme(flippedTheme(store.theme.peek(), store.osDark.peek()))}>
      <Icon name={shown === 'dark' ? 'sun' : 'moon'} />
    </button>
  );
}

export function CustomizeButton({ store }: Props): JSX.Element {
  const open = store.overlay.value?.kind === 'customize';
  return (
    <button
      type="button"
      class="btn btn-quiet customize"
      data-opens="customize"
      data-tour="customize"
      aria-haspopup="menu"
      aria-expanded={open}
      onClick={(e) => (store.overlay.value = open ? null : { kind: 'customize', anchor: rectOf(e.currentTarget) })}
    >
      <Icon name="sliders" />
      Customize
    </button>
  );
}

const THEMES: Array<{ theme: Theme; label: string; icon: IconName }> = [
  { theme: 'dark', label: 'Dark', icon: 'moon' },
  { theme: 'light', label: 'Light', icon: 'sun' },
  { theme: 'auto', label: 'Auto', icon: 'auto' },
];
const COLORS: Array<{ colors: TerminalColors; label: string; icon: IconName }> = [
  { colors: 'match', label: 'Match theme', icon: 'auto' },
  { colors: 'dark', label: 'Always dark', icon: 'moon' },
  { colors: 'wt', label: "Windows Terminal's scheme", icon: 'terminal' },
];
const LAYOUTS: Array<{ layout: Layout; label: string; hint: string; icon: IconName }> = [
  { layout: 'focus', label: 'Focus', hint: 'Terminal only', icon: 'layoutFocus' },
  { layout: 'agents', label: 'Agents', hint: 'Terminal and agent rail', icon: 'layoutAgents' },
];

const RESTORE_MODES: Array<{ mode: RestoreMode; label: string; hint: string }> = [
  { mode: 'nothing', label: 'Nothing', hint: 'A new Claude tab' },
  { mode: 'tabs', label: 'Tabs', hint: 'The tabs and layout' },
  { mode: 'tabs_and_screens', label: 'Tabs and screens', hint: 'Each tab\u2019s last screen too' },
];

/** The check of a chosen row: the same mark for every radio and checkbox row (and the gold word). */
const Check = ({ on }: { on: boolean }): JSX.Element => <span class="mark">{on && <Icon name="check" />}</span>;

/** A choice applies at once and the menu stays open (Esc, or a click outside, closes it). */
export function CustomizeMenu({ store, actions, anchor, onClose }: Props & { anchor: Rect; onClose: (r: CloseReason) => void }): JSX.Element {
  const theme = store.theme.value;
  const layout = store.layout.value;
  const ambient = store.ambient.value;
  const font = store.terminalFont.value;
  const restoreMode = store.restoreMode.value;
  const colors = store.terminalColors.value;
  const shown = shownTheme(store.theme.value, store.osDark.value);
  return (
    <Popover anchor={anchor} align="end" role="menu" label="Customize" class="menu customize-menu" trigger="customize" onClose={onClose}>
      <div class="menu-title" id="cz-theme">
        Theme
      </div>
      <div role="group" aria-labelledby="cz-theme">
        {THEMES.map((t) => (
          <button type="button" role="menuitemradio" class="menu-row" key={t.theme} aria-checked={theme === t.theme} data-autofocus={theme === t.theme ? '' : undefined} onClick={() => actions.setTheme(t.theme)}>
            <Icon name={t.icon} />
            <span class="lbl">{t.label}</span>
            {t.theme === 'auto' && <span class="hint">follows Windows</span>}
            <Check on={theme === t.theme} />
          </button>
        ))}
      </div>
      <button type="button" role="menuitemcheckbox" class="menu-row" aria-checked={ambient} onClick={() => actions.setAmbient(!store.ambient.peek())}>
        <Icon name="ambient" />
        <span class="lbl">Ambient light</span>
        <span class="hint">{ambient ? 'On' : 'Off'}</span>
        <Check on={ambient} />
      </button>
      {font && (
        <div class="menu-note" title="Read from your Windows Terminal profile. Kaava never writes to Windows Terminal's settings.">
          Terminal font: {fontLabel(font)}
        </div>
      )}
      <div class="menu-title" id="cz-colors">
        Terminal colours
      </div>
      <div role="group" aria-labelledby="cz-colors">
        {COLORS.map((c) => (
          <button type="button" role="menuitemradio" class="menu-row" key={c.colors} aria-checked={colors === c.colors} onClick={() => actions.setTerminalColors(c.colors)}>
            <Icon name={c.icon} />
            <span class="lbl">{c.label}</span>
            <Check on={colors === c.colors} />
          </button>
        ))}
      </div>
      {colors === 'wt' && <div class="menu-note">Scheme: {store.wtSchemes.value?.[shown].label}</div>}
      <div class="menu-sep" />
      <div class="menu-title" id="cz-layout">
        Layout &amp; panels
      </div>
      <div role="group" aria-labelledby="cz-layout">
        {LAYOUTS.map((l) => (
          <button type="button" role="menuitemradio" class="menu-row" key={l.layout} aria-checked={layout === l.layout} onClick={() => actions.setLayout(l.layout)}>
            <Icon name={l.icon} />
            <span class="lbl">{l.label}</span>
            <span class="hint">{l.hint}</span>
            <Check on={layout === l.layout} />
          </button>
        ))}
      </div>
      {/* The quota forecaster (FEATURE_USAGE): exact limits, your limit and the warnings. */}
      {store.usage.on.value && (
        <button
          type="button"
          role="menuitem"
          class="menu-row"
          data-opens="usage-sheet"
          onClick={() => {
            store.overlay.value = { kind: 'usageSheet', anchor };
            actions.usageSend?.({ type: 'statusline_snippet' });
          }}
        >
          <span class="lbl">Usage…</span>
          <span class="hint">{store.usage.state.value?.exact.on ? 'Exact limits on' : 'Exact limits off'}</span>
        </button>
      )}
      {/* Launch profiles and their keys (FEATURE_PROFILES): their own chunk. */}
      {profilesLink.on && (
        <button type="button" role="menuitem" class="menu-row" data-opens="profiles" onClick={() => (store.overlay.value = { kind: 'profiles', anchor })}>
          <span class="lbl">Profiles…</span>
          <span class="hint">launch environments and keys</span>
        </button>
      )}
      {/* A project's model and effort for its new Claude tabs (FEATURE_PROJECT_MODEL): its own chunk. */}
      {modelLink.on && store.current.value !== null && (
        <button type="button" role="menuitem" class="menu-row" data-opens="project-model" onClick={(e) => (store.overlay.value = { kind: 'projectModel', anchor: rectOf(e.currentTarget) })}>
          <span class="lbl">Model and effort…</span>
          <span class="hint">this project’s new Claude tabs</span>
        </button>
      )}
      {/* With a supervisor that keeps state: the one that remembers the tour was seen. */}
      {actions.showTour && restoreMode !== null && (
        <button type="button" role="menuitem" class="menu-row" onClick={() => (onClose('done'), actions.showTour?.())}>
          Show the tour
        </button>
      )}
      {restoreMode !== null && (
        <>
          <div class="menu-sep" />
          <div class="menu-title" id="cz-restore">
            When Kaava starts
          </div>
          <div role="group" aria-labelledby="cz-restore">
            {RESTORE_MODES.map((r) => (
              <button type="button" role="menuitemradio" class="menu-row" key={r.mode} aria-checked={restoreMode === r.mode} onClick={() => actions.setRestoreMode(r.mode)}>
                <span class="lbl">{r.label}</span>
                <span class="hint">{r.hint}</span>
                <Check on={restoreMode === r.mode} />
              </button>
            ))}
          </div>
          <div class="menu-note">Saved screens are kept for {store.retentionDays.value ?? 7} days after a tab ends.</div>
          {timelineLink.on && <LazyKeeps store={store} />}
          <button type="button" role="menuitem" class="menu-row" data-clear-saved onClick={() => actions.clearSaved()}>
            <span class="lbl">Clear saved screens…</span>
          </button>
          <div class="menu-note">Kaava’s saved screens are encrypted. Claude Code keeps its own transcripts.</div>
          {/* The Windows notification (the review cards plan, Task 9): the supervisor shows it, off
              unless turned on here; Windows shows it only once the Start-menu shortcut is made. */}
          {store.osNotifyOk.value && (
            <>
              <div class="menu-sep" />
              <button type="button" role="menuitemcheckbox" class="menu-row" data-os-notify="" aria-checked={store.osNotify.value} onClick={() => actions.setOsNotify?.(!store.osNotify.peek())}>
                <Icon name="bell" />
                <span class="lbl">Windows notifications</span>
                <span class="hint">{store.osNotify.value ? 'Done and Needs you, window open or closed' : 'Off'}</span>
                <Check on={store.osNotify.value} />
              </button>
              <button type="button" role="menuitem" class="menu-row" data-opens="win-notify" onClick={() => (store.overlay.value = { kind: 'winNotify', anchor })}>
                <span class="lbl">{store.osShortcut.value?.shortcut.ours ? 'Windows notifications shortcut…' : 'Turn on Windows notifications…'}</span>
              </button>
              {store.osNotify.value && store.osShortcut.value !== null && !store.osShortcut.value.shortcut.ours && (
                <div class="menu-note" data-os-notify-missing="">Windows won’t show them until the Start-menu shortcut is made.</div>
              )}
            </>
          )}
          {pushLink.on && (
            <button type="button" role="menuitem" class="menu-row" data-opens="push" onClick={() => (store.overlay.value = { kind: 'push', anchor })}>
              <span class="lbl">Phone and push…</span>
              <span class="hint">ntfy, webhook</span>
            </button>
          )}
          {(phoneStartLink.on || phoneStartLink.pairOn) && (
            <button type="button" role="menuitem" class="menu-row" data-opens="phone" onClick={() => (store.overlay.value = { kind: 'phone', anchor })}>
              <span class="lbl">Phone…</span>
              <span class="hint">{phoneStartLink.allowed.value ? 'Starts allowed' : 'Starts off'}</span>
            </button>
          )}
        </>
      )}
      {/* Quit Kaava… (its own chunk): keep the sessions running, or end them all and quit. */}
      <div class="menu-sep" />
      <button type="button" role="menuitem" class="menu-row" data-opens="quit" onClick={() => (store.overlay.value = { kind: 'quit', anchor })}>
        <span class="lbl">Quit Kaava…</span>
        <span class="hint">Ctrl+Q</span>
      </button>
    </Popover>
  );
}

type KeepsComponent = typeof import('./TimelineKeeps').TimelineKeeps;
let keeps: KeepsComponent | null = null;

/** Saved screens' timelines line (the review cards plan, RV10), from its chunk the first time it shows. */
function LazyKeeps(props: { store: Store }): JSX.Element | null {
  const [C, setC] = useState<KeepsComponent | null>(() => keeps);
  useEffect(() => {
    let live = true;
    if (!C)
      void import('./TimelineKeeps').then((m) => {
        keeps = m.TimelineKeeps;
        if (live) setC(() => m.TimelineKeeps);
      });
    return () => void (live = false);
  }, []);
  return C ? <C {...props} /> : null;
}
