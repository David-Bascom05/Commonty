// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, status, go, toast, fail, when } from "../../app.js";
import { render, to, up, appData, redrawn } from "./git.js";
import { trail } from "./trail.js";
import { mayLeave } from "./rules.js";
import { currentSpace } from "../../space.js";
import { preview, changed } from "../../shared/preview/preview.js";
import { keyList, keysUse } from "../../shared/keys/keys.js";

keysUse({ invoke, fail, when });

const me = () => currentSpace()?.name ?? status?.username ?? "";
// an answer that changed behind a page draws it again in place, unless
// the person is typing in it
let shown = null;
function redraw() {
  if (!shown?.isConnected) return;
  const typing = document.activeElement;
  if (typing && shown.contains(typing) && /^(INPUT|TEXTAREA|SELECT)$/.test(typing.tagName)) return;
  if (shown.querySelector(".pop:not([hidden]), form:not([hidden]) input:focus, .rule-edit, .line-form")) return;
  const view = shown.parentElement;
  const top = view?.scrollTop ?? 0;
  const next = redrawn(() => render(at, host));
  shown.replaceWith(next);
  shown = next;
  if (view) view.scrollTop = top;
}
const own = appData((action) => invoke(action.do === "publicSave" ? "git_save" : "git", { action }), me, redraw);
// the page's kept answers dropped, as after a restart (the UI walk's cold start)
window.addEventListener("commonty-git-forget", () => own.forget());
// a push through this app (git at a terminal, or the app itself): its pages read again
window.addEventListener("commonty-git-moved", (e) => own.moved(String(e.detail ?? "")));
// a sync brought something of Git
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("git")) own.synced(); });
const host = {
  web: false,
  // phones read repositories and change nothing (no git there to push with)
  get readOnly() { return Boolean(status?.gitReadOnly); },
  me,
  get data() { return own; },
  go: (href) => (href === to.keys() ? go("settings", { tab: "keys" }) : go("git", { to: href })),
  // the keys that reach a repository, with New key
  keysOf: (repo) => keyList({ repo }),
  // the same page at its canonical address, with no new step back
  redirect: (href) => { walked.replacing(); go("git", { to: href }); },
  canBack: () => walked.length > 0,
  back: () => { git.back(); },
  toast,
  fail,
  preview,
  changed,
};

let at = "/";
const walked = trail();

export const git = {
  frame: "app",
  service: "Git",
  placeholder: "Search code and repositories",
  sub: (p) => (p.to ?? "/") !== "/",
  render(p) {
    const next = p.to ?? "/";
    // an address from before the keys were in Settings
    if (next === to.keys()) {
      queueMicrotask(() => go("settings", { tab: "keys" }));
      return el("div", {});
    }
    const place = walked.arrive(at, next, shown);
    at = next;
    shown = render(at, host);
    if (place) walked.restore(place, () => shown);
    return shown;
  },
  onSearch(q) { go("git", { to: to.search(q), query: q }); },
  back() {
    if (shown && mayLeave(shown, () => git.back())) return true;
    const parent = walked.back() ?? up(at);
    if (!parent) return false;
    go("git", { to: parent });
    return true;
  },
};
