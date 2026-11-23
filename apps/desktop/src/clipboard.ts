// Paste and right-click decisions; main.ts carries them out on the pane's `paste` and
// `contextmenu` events.
import { filterPaste } from './keys';

/**
 * What a paste sends, for the clipboard's text: filtered as Windows Terminal does (`filterPaste`),
 * or null when nothing is left to paste. Every paste goes through here, whatever started it:
 * Ctrl+V, Ctrl+Shift+V and Shift+Insert (the browser's native paste event) and right-click.
 */
export function pasteText(clipboard: string | null | undefined): string | null {
  const text = filterPaste(clipboard ?? '');
  return text === '' ? null : text;
}

/**
 * Windows Terminal's default right-click (`rightClickContextMenu` false, `copyOnSelect` false):
 * copy the selection and clear it if there is one, otherwise paste. When the app has turned on
 * mouse reporting the click is the app's (xterm.js reports it), unless Shift is held. Source:
 * microsoft/terminal v1.25.3131.0, ControlInteractivity::PointerPressed (the right-button branch:
 * `CopySelectionToClipboard`, then `RequestPasteTextFromClipboard` if nothing was copied, after
 * `_canSendVTMouseInput`), and the defaults in TerminalSettingsModel/MTSMSettings.h.
 */
export function rightClickAction(ev: { shiftKey: boolean }, hasSelection: boolean, mouseReporting: boolean): 'copy' | 'paste' | 'app' {
  if (mouseReporting && !ev.shiftKey) return 'app';
  return hasSelection ? 'copy' : 'paste';
}
