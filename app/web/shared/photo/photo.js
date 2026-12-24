// Pictures by address (docs/design/photos.md, Browsing): where the `photo:`
// scheme answers and the addresses of a stored photo's tile and screen
// picture, for every app that shows one. It knows no app: the one that shows
// the pictures hands `ready` the call that opens the session.
"use strict";

// where the `photo:` scheme answers on this system (photo://localhost/ on
// Linux and Mac, http://photo.localhost/ on Windows and Android), under this
// unlocking's token: after a lock no old address shows anything
const scheme = (() => {
  try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; }
})();
/// The start of every address, or null before `ready` or `opened`
export let base = null;
let session = null;
/// Resolves once addresses can be made. `ask` opens the session and answers
/// `{ token }`: called once a session, whoever asks first
export function ready(ask) {
  session ??= ask().then((s) => { base = `${scheme}${s.token}/`; }, (e) => { session = null; throw e; });
  return session;
}
/// The session came with another answer: its token, taken when there is none yet
export function opened(token) {
  if (!base) { base = `${scheme}${token}/`; session = Promise.resolve(); }
}
/// The session is over (a lock)
export function forget() { session = null; base = null; }
const hi = devicePixelRatio > 1.5;
export const tileUrl = (id) => `${base}${hi ? "g2" : "g"}/${id}`;
export const screenUrl = (id) => `${base}s/${id}`;
// a piece of a photo's original at its own size, for a zoomed view (look.js)
export const deepUrl = (id, level, c, r) => `${base}d/${level}/${c}-${r}/${id}`;
