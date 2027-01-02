// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, status, go, toast, fail, when } from "../../app.js";
import { render, to, up, appData, redrawn } from "./git.js";
import { trail } from "./trail.js";
import { mayLeave } from "./rules.js";
import { currentSpace, inOrg } from "../../space.js";
import { linkedIssues } from "./issues.js";
import * as device from "../../here.js";
import { changed } from "../../shared/preview/preview.js";
import { openFit } from "../../fits.js";
import { translating } from "../../kit/translate.js";
import { fileViewer } from "../../shared/file/file.js";
import { readings } from "../../shared/reading/open.js";
import { kindOf } from "../../shared/file/kinds.js";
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
  if (shown.querySelector(".pop:not([hidden]), form:not([hidden]) input:focus, .rule-edit, .line-form, .rel-form")) return;
  const view = shown.parentElement;
  const top = view?.scrollTop ?? 0;
  const next = redrawn(() => render(at, host));
  shown.replaceWith(next);
  shown = next;
  if (view) view.scrollTop = top;
}
const own = appData((action) => {
  if (action.do === "publicSave") return invoke("git_save", { action });
  if (action.do === "releaseAdd") return invoke("git_add", { action });
  return invoke("git", { action });
}, me, redraw);
// the page's kept answers dropped, as after a restart (the UI walk's cold start)
window.addEventListener("commonty-git-forget", () => own.forget());
// a push through this app (git at a terminal, or the app itself): its pages read again
window.addEventListener("commonty-git-moved", (e) => own.moved(String(e.detail ?? "")));
// a sync brought something of Git
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("git")) own.synced(); });

// where the bytes of a file, as it is at one commit, answer for this sitting
// (app/tauri/src/opened.rs)
const scheme = (name) => { try { return window.__TAURI__.core.convertFileSrc("", name); } catch { return `${name}://localhost/`; } };
const hex = (s) => Array.from(new TextEncoder().encode(s), (b) => b.toString(16).padStart(2, "0")).join("");
async function address(repo, at, path, kind = "rv") {
  return `${scheme("photo")}${await invoke("file_token")}/${kind}/git/${hex([repo, at, path].join("\0"))}`;
}

// The file open in the page, in the one viewer every app opens a file in
// (shared/file); a page drawn again in place gets the same one back. What is
// read as text stays Git's own, with its lines to point at: null for those, and
// for a page that was left while its file was read
let open = null; // { which, v }
let left = false;
function shut() { open?.v.stop(); open = null; }
function opened(place, { id, repo, at, name, size, plain, link }) {
  if (left || !shown?.contains(place)) return null;
  if (plain && ["text", "code", "markdown", "other", "mail"].includes(kindOf(name))) return null;
  const which = [repo, at, name].join("\0");
  if (open?.which !== which) {
    shut();
    const words = translating(invoke);
    const v = fileViewer({ words, reading: readings(invoke, { words, open: openFit }) });
    v.stage.autofocus = false;
    open = { which, v };
    v.show({
      name, size, id, plain, link,
      url: () => address(repo, at, name), shapes: () => address(repo, at, name, "rs"), beside: (path) => address(repo, at, path),
      save: async () => {
        try { const r = await invoke("git_save", { action: { do: "bytes", repo, ref: at, path: name } }); if (r.saved) toast(`Saved ${r.name}`); } catch (e) { fail(e); }
      },
      pdf: async (room) => {
        const session = await invoke("open_git_pdf", { repo, at, path: name, room }), base = scheme("pdf");
        return { session, call: (action) => invoke("pdf", { action }), begunUrl: `${base}${session}/begun`, tileUrl: (s, page, scale) => `${base}${s}/${page}/${scale}` };
      },
    });
  }
  return el("div", { className: "card opened" }, open.v.node);
}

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
  opened,
  changed,
  threadSide: (p, t) => linkedIssues(p, t, p.owner === me()),
  // a private repository of the person's own, kept on this device
  keep: (p, repo) => (repo.public || inOrg() || p.owner !== me() ? []
    : [el("span", { className: "wl", text: "To read without a connection" }), el("div", { className: "row" }, device.button([{ app: "git", id: p.repo, title: p.repo }], { label: "Keep on this device" }))]),
};

// an issue made from outside Git's own pages (Monty): where it is
export async function issue(repo, title, body) {
  const r = await own.newIssue(me(), repo, title, body);
  return to.issue(me(), repo, r.number);
}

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
    left = false;
    shown = render(at, host);
    if (place) walked.restore(place, () => shown);
    return shown;
  },
  leave() { left = true; shut(); },
  onSearch(q) { go("git", { to: to.search(q), query: q }); },
  back() {
    if (shown && mayLeave(shown, () => git.back())) return true;
    const parent = walked.back() ?? up(at);
    if (!parent) return false;
    go("git", { to: parent });
    return true;
  },
};
