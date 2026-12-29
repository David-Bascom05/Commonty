// Another website shown inside the app (docs/design/pages.md, Live content): the one file
// of the window that makes a frame. The audit reads this one by rules of its own and pins
// it by its bytes (app/core/src/audit.rs, LIVE): a change to it is read again first.
//
// The site is a stranger here. The window's policy lets no frame load it: what is loaded
// is a page of the app's own, on an origin that is not the window's and under an address
// good for one press (app/tauri/src/live.rs), and the site stands in that, on its own
// origin. It is given no permission and told of no page it came from; it opens no window
// and moves none; and no message of it reaches the window's code
"use strict";

import { el } from "../kit/dom.js";

const shown = new Set();
// Whether a message comes from a shown site or from a frame in one, however deep, or from
// one that is gone. Heard on the way down, before any other listener
function strange(from) {
  for (let w = from; w; w = w.parent === w ? null : w.parent) {
    if (w === window) return false;
    if ([...shown].some((f) => f.contentWindow === w)) return true;
  }
  return true;
}
window.addEventListener("message", (e) => { if (strange(e.source)) e.stopImmediatePropagation(); }, true);

function made(src, title) {
  if (/android/i.test(navigator.userAgent)) throw new Error("Websites open in the browser on this device");
  if (!/^(live:\/\/localhost|http:\/\/live\.localhost)\/[0-9a-f]{32}$/.test(src)) throw new Error("Not an address of the app's for a website");
  const f = document.createElement("iframe");
  f.setAttribute("sandbox", "allow-scripts allow-same-origin");
  f.setAttribute("referrerpolicy", "no-referrer");
  f.title = title;
  f.src = src;
  for (const x of shown) if (!x.isConnected) shown.delete(x);
  shown.add(f);
  return f;
}

// The button that shows the website at `url`, and the only way to it: nothing is asked for
// and no frame is there before it is pressed. ask(url): the app's address for it.
// put(frame): where it goes
export const showButton = ({ url, title, ask, put, fail, ...look }) => el("c-button", { ...look, onclick: async () => {
  try {
    if (!url.startsWith("https://")) throw new Error("Only a website over https can be shown here");
    put(made(await ask(url), title));
  } catch (e) { fail(e); }
} });
