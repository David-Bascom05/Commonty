// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { invoke, status, go, toast, fail } from "../../app.js";
import { render, to, up, appData, redrawn } from "./git.js";
import { currentSpace } from "../../space.js";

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
  const next = redrawn(() => render(at, host));
  shown.replaceWith(next);
  shown = next;
  if (view) view.scrollTop = top;
}
const own = appData((action) => invoke("git", { action }), me, redraw);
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
  go: (href) => go("git", { to: href }),
  // whether programs, git among them, may use the app; null where none can
  async programs() {
    if (status?.gitReadOnly) return null;
    const st = await invoke("agent", { action: { do: "state" } });
    const git = Boolean(st.on && st.services?.some((s) => s.name === "git" && s.on));
    // off altogether: the page that turns it on; else the Git switch
    return { git, open: () => (st.on ? go("settings", { tab: "developer" }) : go("devOn")) };
  },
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
    shown = render(at, host);
    return shown;
  },
  onSearch(q) { go("git", { to: to.search(q), query: q }); },
  back() {
    const parent = up(at);
    if (!parent) return false;
    go("git", { to: parent });
    return true;
  },
};
