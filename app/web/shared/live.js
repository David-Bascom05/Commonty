// Another website shown inside the app (docs/design/pages.md, Live content): the one
// place the window makes a frame for it. The file is pinned by its bytes
// (app/core/src/audit.rs, LIVE): a change to it is read again first.
//
// The site is a stranger here. The window's policy lets no frame load it: what is
// loaded is a page of the app's own, under an address good for one press
// (app/tauri/src/live.rs), and the site stands in that. It keeps its own origin, never
// ours, so the browser keeps it out of the window; it is given no permission and told
// of no page it came from; it opens no window and moves none; and no message of it
// reaches the window's code
"use strict";

const NONE = ["camera", "microphone", "geolocation", "clipboard-read", "clipboard-write", "display-capture", "fullscreen", "payment", "autoplay"].map((p) => `${p} 'none'`).join("; ");

// Whose messages the window hears: its own, the two frames the app is built with, and
// nobody else's. Taken on the way down, before any other listener
const ours = () => [window, ...["__tauri_isolation__", "mail-html"].map((id) => document.getElementById(id)?.contentWindow)];
window.addEventListener("message", (e) => { if (!e.source || !ours().includes(e.source)) e.stopImmediatePropagation(); }, true);

// `src`: what the app answered to "live" with the site's address
export function liveFrame(src, title) {
  if (!/^(live:\/\/localhost|http:\/\/live\.localhost)\/[0-9a-f]{32}$/.test(src)) throw new Error("Not an address of the app's for a website");
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", "allow-scripts allow-same-origin");
  f.setAttribute("allow", NONE);
  f.setAttribute("referrerpolicy", "no-referrer");
  f.title = title;
  f.src = src;
  return f;
}
