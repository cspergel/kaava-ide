// Which link click opens what. main.ts hands both kinds of link to `linkToOpen`: plain URLs in the
// output (@xterm/addon-web-links) and OSC 8 hyperlinks (xterm.js's `linkHandler`), and opens the
// result in the default browser with tauri-plugin-opener (scoped to http and https in
// capabilities/default.json). Never `window.open` (a WebView2 popup) or `confirm()`.
//
// As in Windows Terminal, only Ctrl+click opens a link; a plain click selects text or goes to the
// app. Source: microsoft/terminal v1.25.3131.0, ControlInteractivity::_getHyperLinkForPointerPress
// (`IsLeftButtonDown && modifiers.IsCtrlPressed()`), which covers OSC 8 and detected URLs alike
// (Terminal::GetHyperlinkAtBufferPosition), and the docs for `experimental.detectURLs`: URLs
// "underline on hover and be clickable by pressing Ctrl".

/** The URL to open for a click on `uri`, or null: not Ctrl+click, or not an http(s) URL. */
export function linkToOpen(ev: { ctrlKey: boolean }, uri: string): string | null {
  if (!ev.ctrlKey) return null;
  let url: URL;
  try {
    url = new URL(uri);
  } catch {
    return null;
  }
  return url.protocol === 'http:' || url.protocol === 'https:' ? url.href : null;
}
