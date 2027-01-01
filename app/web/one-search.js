// One search (docs/design/search.md): what the header's field asks, of which
// apps, and in what order the answers stand. The page is screens/search.js;
// an app gives its part as a Finder (app/device/src/find.rs)
"use strict";

import { el } from "./kit/dom.js";
import { invoke, go, status, hasScreen } from "./app.js";
import { appOn, byKey, catalog } from "./apps.js";
import { chipsFor, many, said } from "./search-rules.js";

/** What a chip says */
export const labelOf = (c) => c.value ?? byKey(c.app)?.name ?? c.app;

// each search has a greater number than the one before, also after the window
// was loaded again
let last = 0;
export const turn = () => (last = Math.max(Date.now(), last + 1));
export const ask = (app, words, { chips = [], space = "", most = 50, by = "results", turn: t = turn() } = {}) =>
  invoke("find", { asked: { app, words, chips: chipsFor(chips, app), space, most, by, turn: t } });

// the apps that have a Finder, read once an unlocking
let apps = null;
export const findable = () => (apps ??= invoke("findable").catch((e) => { apps = null; throw e; }));
/** The field was chosen: the device gets ready what reads the words, so that the first key waits for nothing */
export const readied = () => invoke("findable").catch((e) => console.info("search: not ready", e));
window.addEventListener("commonty-locked", () => { apps = null; });

/** The header's chips on a page: an app's own search begins with that app's */
export function headChips(screen, params) {
  if (screen.chips) return screen.chips(params);
  const a = screen.onSearch && catalog.find((x) => x.service === screen.service);
  return a ? [{ label: a.name }] : [];
}

/** An app's own page of what was found for `words`, or null where it has none */
export function ownView(app, words) {
  const to = { photos: ["photos", { view: `search/${words}`, query: words }], files: ["files", { view: "search", query: words }], mail: ["mail", { query: words }], pages: ["pages", { query: words }] }[app];
  return to && hasScreen(to[0]) ? to : null;
}

/** For an app's own search that found nothing: how many there are in the other
 *  apps, and the way to them. Hidden while there are none */
export function elsewhere(words, app) {
  if (!words?.trim()) return null;
  const b = el("button", { type: "button", className: "elsewhere", hidden: true, onclick: () => go("search", { query: words }) });
  const t = turn();
  let n = 0, more = false;
  findable().then((all) => all.filter((a) => a !== app && appOn(a, null) && (a !== "mail" || status.account)).forEach((a) => {
    ask(a, words, { most: 200, by: "elsewhere", turn: t }).then((f) => {
      n += many(f);
      more ||= f.more && f.n === undefined;
      b.textContent = `${said(n, more)} in other apps`;
      b.hidden = n === 0;
    }, (e) => console.info("search: elsewhere", a, e));
  }), (e) => console.info("search: elsewhere", e));
  return b;
}
