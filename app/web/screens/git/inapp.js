// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { invoke, status, go, toast, fail } from "../../app.js";
import { render, to, up, parse, appData, redrawn } from "./git.js";
import { trail } from "./trail.js";
import { mayLeave } from "./rules.js";
import { currentSpace, spaceList } from "../../space.js";
import { preview, changed } from "../../shared/preview/preview.js";

// The spaces with repositories, one's own first: a page works in the one its
// repository belongs to, whichever is picked in the header, and goes on there
// when another page is opened meanwhile
const all = () => spaceList().filter((s) => s.sections.includes("git"));
const mine = () => currentSpace() ?? { id: null, name: status?.username ?? "" };
const ofPage = (href) => { const { owner } = parse(href); return all().find((s) => owner && s.name === owner) ?? mine(); };
const kept = new Map(); // what is kept of each space's
function dataOf(space) {
  const { id, name } = space, key = `${id}\n${name}`;
  if (!kept.has(key)) {
    const data = appData((action) => invoke(action.do === "publicSave" ? "git_save" : "git", { action, space: id ?? "" }), () => name, redraw);
    // this device's keys for programs (Keys, a repository's deploy keys)
    data.keys = (action) => invoke("git_keys", { action });
    kept.set(key, data);
  }
  return kept.get(key);
}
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
  const next = redrawn(() => render(at, hostOf(at)));
  shown.replaceWith(next);
  shown = next;
  if (view) view.scrollTop = top;
}
const each = (f) => { for (const data of kept.values()) f(data); };
// the page's kept answers dropped, as after a restart (the UI walk's cold start)
window.addEventListener("commonty-git-forget", () => each((d) => d.forget()));
// a push through this app (git at a terminal, or the app itself): its pages read again
window.addEventListener("commonty-git-moved", (e) => each((d) => d.moved(String(e.detail ?? ""))));
// a sync brought something of Git
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("git")) each((d) => d.synced()); });
const hostOf = (href) => {
  const space = ofPage(href);
  return Object.create(host, { me: { value: () => space.name }, data: { get: () => dataOf(space) }, org: { value: Boolean(space.id) }, person: { value: () => status?.username ?? space.name } });
};
const host = {
  web: false,
  // phones read repositories and change nothing (no git there to push with)
  get readOnly() { return Boolean(status?.gitReadOnly); },
  // who the list and the profile are of, wherever the page is
  self: () => mine().name,
  // in one's own space, the organisations' repositories are listed too; in an
  // organisation's, its own alone
  others: () => (mine().id ? [] : all().filter((s) => s.id).map((s) => ({ name: s.name, list: () => dataOf(s).mine() }))),
  // where a new repository can be made
  owners: () => (mine().id ? [mine()] : [mine(), ...all().filter((s) => s.id && s.makes?.includes("git"))])
    .map((s) => ({ name: s.name, org: Boolean(s.id), create: (...a) => dataOf(s).create(...a) })),
  go: (href) => go("git", { to: href }),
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
    const place = walked.arrive(at, next, shown);
    at = next;
    shown = render(at, hostOf(at));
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
