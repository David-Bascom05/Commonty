// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { invoke, status, go, toast, fail } from "../../app.js";
import { el } from "../../shared/kit/dom.js";
import { currentSpace } from "../../space.js";

// git.js, the largest of the screens, is loaded once Home has drawn (home.js)
// or with the first page of Git, whichever is first; not at the app's start
let page = null, own = null, loading = null;
export const ready = () => (loading ??= import("./git.js").then((m) => {
  own = m.appData((action) => invoke("git", { action }), me, redraw);
  page = m;
}, (e) => { loading = null; throw e; }));

const me = () => currentSpace()?.name ?? status?.username ?? "";
// an answer that changed behind a page draws it again in place, unless
// the person is typing in it
let shown = null;
function redraw() {
  if (!shown?.isConnected) return;
  const typing = document.activeElement;
  if (typing && shown.contains(typing) && /^(INPUT|TEXTAREA|SELECT)$/.test(typing.tagName)) return;
  if (shown.querySelector(".pop:not([hidden]), form:not([hidden]) input:focus")) return;
  const view = shown.parentElement;
  const top = view?.scrollTop ?? 0;
  const next = page.redrawn(() => page.render(at, host));
  shown.replaceWith(next);
  shown = next;
  if (view) view.scrollTop = top;
}
// the page's kept answers dropped, as after a restart (the UI walk's cold start)
window.addEventListener("commonty-git-forget", () => own?.forget());
// a push through this app (git at a terminal, or the app itself): its pages read again
window.addEventListener("commonty-git-moved", (e) => own?.moved(String(e.detail ?? "")));
// a sync brought something of Git
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("git")) own?.synced(); });
const host = {
  web: false,
  // phones read repositories and change nothing (no git there to push with)
  get readOnly() { return Boolean(status?.gitReadOnly); },
  me,
  get data() { return own; },
  go: (href) => go("git", { to: href }),
  toast,
  fail,
};

let at = "/";

export const git = {
  frame: "app",
  service: "Git",
  placeholder: "Search code and repositories",
  sub: (p) => (p.to ?? "/") !== "/",
  render(p) {
    at = p.to ?? "/";
    if (page) return (shown = page.render(at, host));
    const wait = el("div", {});
    ready().then(() => { if (shown === wait && wait.isConnected) wait.replaceWith(shown = page.render(at, host)); }, fail);
    return (shown = wait);
  },
  onSearch(q) { ready().then(() => go("git", { to: page.to.search(q), query: q })).catch(fail); },
  back() {
    const parent = page?.up(at);
    if (!parent) return false;
    go("git", { to: parent });
    return true;
  },
};
