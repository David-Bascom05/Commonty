// Git: repositories, drawn the same in the app (the member's own, private
// ones included, from the app's `git` command) and on git.commonty.org
// (public ones, from the site's API). Every place is an address
// (docs/design/git.md, Pages); `host` says where the data comes from and
// how to move to another address. Everything a repository holds is shown as
// text: file names, messages, code and diffs; its README through
// kit/markdown.js, which never reads markup
"use strict";

import { confirmPopup } from "../../kit/popup.js";
import { el, icon, link } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import { failure, says } from "../../kit/failure.js";
import "../../kit/badge.js";
import "../../kit/repohead.js";
import "../../kit/tree.js";
import "../../kit/code.js";
import "../../kit/diff.js";
import { pieces } from "../../shared/preview/pieces.js";
import "../../kit/button.js";
import "../../kit/field.js";
import "../../kit/tabs.js";
import { approvals, ciData, ciSettings, liveRun, runCard, summaryOf } from "./ci.js";
import { frameRow, hear } from "./frame.js";
import { deployKeys, keysPage } from "./keys.js";
import { mayLeave, rulesPage } from "./rules.js";
import { pullFiles } from "./pullfiles.js";

// ---- addresses

// one part of an address: never empty, so an address never starts "//"
const enc = (s) => encodeURIComponent(s || "-");
const encPath = (p) => p.split("/").map(enc).join("/");
const qs = (o) => {
  const s = new URLSearchParams(Object.entries(o).filter(([, v]) => v !== undefined && v !== null && v !== "")).toString();
  return s ? `?${s}` : "";
};

export const to = {
  home: () => "/",
  search: (q, type = "repos", more = {}) => `/search${qs({ q, type: type === "repos" ? "" : type, ...more })}`,
  newRepo: () => "/new",
  notifications: () => "/notifications",
  // `settings` is nobody's username
  keys: () => "/settings/keys",
  account: (section) => `/settings/${section}`,
  profile: (o) => `/${enc(o)}`,
  repo: (o, r) => `/${enc(o)}/${enc(r)}`,
  tree: (o, r, ref, path) => (path ? `/${enc(o)}/${enc(r)}/tree/${encPath(path)}${qs({ ref })}` : `/${enc(o)}/${enc(r)}${qs({ ref })}`),
  blob: (o, r, ref, path) => `/${enc(o)}/${enc(r)}/blob/${encPath(path)}${qs({ ref })}`,
  commits: (o, r, ref, path) => `/${enc(o)}/${enc(r)}/commits${qs({ ref, path })}`,
  commit: (o, r, id) => `/${enc(o)}/${enc(r)}/commit/${enc(id)}`,
  blame: (o, r, ref, path) => `/${enc(o)}/${enc(r)}/blame/${encPath(path)}${qs({ ref })}`,
  branches: (o, r) => `/${enc(o)}/${enc(r)}/branches`,
  tags: (o, r) => `/${enc(o)}/${enc(r)}/tags`,
  contributors: (o, r) => `/${enc(o)}/${enc(r)}/contributors`,
  activity: (o, r) => `/${enc(o)}/${enc(r)}/activity`,
  settings: (o, r, section) => `/${enc(o)}/${enc(r)}/settings${section && section !== "general" ? `/${section}` : ""}`,
  actions: (o, r) => `/${enc(o)}/${enc(r)}/actions`,
  releases: (o, r) => `/${enc(o)}/${enc(r)}/releases`,
  packages: (o, r) => `/${enc(o)}/${enc(r)}/packages`,
  images: (o, r, ref) => `/${enc(o)}/${enc(r)}/images${qs({ ref })}`,
  issues: (o, r, state) => `/${enc(o)}/${enc(r)}/issues${qs({ state: state === "closed" ? "closed" : "" })}`,
  pulls: (o, r, state) => `/${enc(o)}/${enc(r)}/pulls${qs({ state: state === "closed" ? "closed" : "" })}`,
  issue: (o, r, n) => `/${enc(o)}/${enc(r)}/issues/${n}`,
  pull: (o, r, n) => `/${enc(o)}/${enc(r)}/pull/${n}`,
  pullFiles: (o, r, n, file) => `/${enc(o)}/${enc(r)}/pull/${n}/files${qs({ file })}`,
  newIssue: (o, r) => `/${enc(o)}/${enc(r)}/issues/new`,
  newPull: (o, r, head) => `/${enc(o)}/${enc(r)}/pulls/new${qs({ head })}`,
};

// an issue's or pull request's number, as an address has it
const NUMBER = /^[1-9][0-9]{0,12}$/;

// an address as the screen it names
export function parse(href) {
  let url;
  try { url = new URL(href, "https://git.invalid"); } catch { return { view: "missing" }; }
  let segs;
  try { segs = url.pathname.split("/").filter(Boolean).map(decodeURIComponent); } catch { return { view: "missing" }; }
  const q = url.searchParams;
  if (!segs.length) return { view: "home" };
  if (segs[0] === "search" && segs.length === 1) {
    return { view: "search", q: q.get("q") ?? "", type: q.get("type") === "code" ? "code" : "repos", owner: q.get("owner") ?? "", lang: q.get("lang") ?? "", sort: q.get("sort") === "stars" ? "stars" : "" };
  }
  if (segs[0] === "new" && segs.length === 1) return { view: "new" };
  if (segs[0] === "notifications" && segs.length === 1) return { view: "notifications" };
  if (segs[0] === "settings") return segs.length <= 2 && ACCOUNT.some(([key]) => key === (segs[1] ?? "keys")) ? { view: "keys", section: segs[1] ?? "keys" } : { view: "missing" };
  const owner = segs[0];
  if (segs.length === 1) return { view: "profile", owner };
  const repo = segs[1];
  const ref = q.get("ref") ?? "";
  const rest = segs.slice(3).join("/");
  const base = { owner, repo, ref };
  switch (segs[2]) {
    case undefined: return { view: "code", ...base, path: "" };
    case "tree": return { view: "code", ...base, path: rest };
    case "blob": return rest ? { view: "file", ...base, path: rest } : { view: "missing" };
    case "blame": return rest ? { view: "blame", ...base, path: rest } : { view: "missing" };
    case "tags": case "contributors": return segs.length === 3 ? { view: segs[2], ...base } : { view: "missing" };
    case "commits": return { view: "commits", ...base, path: q.get("path") ?? "" };
    case "commit": return segs.length === 4 ? { view: "commit", ...base, id: segs[3] } : { view: "missing" };
    case "branches": return segs.length === 3 ? { view: "branches", ...base } : { view: "missing" };
    case "settings": {
      const section = segs[3] ?? "general";
      return segs.length <= 4 && SECTIONS.some(([key]) => key === section) ? { view: "settings", ...base, section } : { view: "missing" };
    }
    case "activity": return segs.length === 3 ? { view: "activity", ...base } : { view: "missing" };
    case "actions": return segs.length === 3 ? { view: "actions", ...base } : { view: "missing" };
    case "releases": return segs.length === 3 ? { view: "releases", ...base } : { view: "missing" };
    case "packages": return segs.length === 3 ? { view: "packages", ...base } : { view: "missing" };
    case "images": return segs.length === 3 ? { view: "images", ...base } : { view: "missing" };
    case "issues": case "pulls": {
      const kind = segs[2] === "pulls" ? "pull" : "issue";
      if (segs.length === 3) return { view: "threads", ...base, kind, state: q.get("state") === "closed" ? "closed" : "open" };
      if (segs.length === 4 && segs[3] === "new") return kind === "pull" ? { view: "newPull", ...base, head: q.get("head") ?? "" } : { view: "newIssue", ...base };
      if (segs.length === 4 && kind === "issue" && NUMBER.test(segs[3])) return { view: "thread", ...base, kind, number: Number(segs[3]) };
      return { view: "missing" };
    }
    case "pull": {
      const files = segs.length === 5 && segs[4] === "files";
      if (!NUMBER.test(segs[3] ?? "") || (segs.length !== 4 && !files)) return { view: "missing" };
      return { view: "thread", ...base, kind: "pull", number: Number(segs[3]), ...(files ? { files, file: q.get("file") ?? "" } : {}) };
    }
    default: return { view: "missing" };
  }
}

// the address one step up, for a phone's back arrow
export function up(href) {
  const p = parse(href);
  switch (p.view) {
    case "home": case "missing": return null;
    case "search": case "new": case "profile": case "notifications": case "keys": return to.home();
    case "code": {
      if (!p.path) return to.profile(p.owner);
      const cut = p.path.lastIndexOf("/");
      return to.tree(p.owner, p.repo, p.ref, cut > 0 ? p.path.slice(0, cut) : "");
    }
    case "file": {
      const cut = p.path.lastIndexOf("/");
      return to.tree(p.owner, p.repo, p.ref, cut > 0 ? p.path.slice(0, cut) : "");
    }
    case "blame": return to.blob(p.owner, p.repo, p.ref, p.path);
    case "commit": return to.commits(p.owner, p.repo);
    case "thread": case "newIssue": case "newPull":
      if (p.files) return p.file ? to.pullFiles(p.owner, p.repo, p.number) : to.pull(p.owner, p.repo, p.number);
      return p.kind === "pull" || p.view === "newPull" ? to.pulls(p.owner, p.repo) : to.issues(p.owner, p.repo);
    default: return to.repo(p.owner, p.repo);
  }
}

export function title(href) {
  const p = parse(href);
  switch (p.view) {
    case "home": return "Git";
    case "search": return p.q ? `${p.q}: search` : "Search";
    case "new": return "New repository";
    case "notifications": return "Notifications";
    case "keys": return p.section === "keys" ? "Keys" : "Git settings";
    case "profile": return p.owner;
    case "missing": return "Not found";
    case "file": return `${p.path.slice(p.path.lastIndexOf("/") + 1)} in ${p.owner}/${p.repo}`;
    case "thread": return `${p.files ? "Files of " : ""}#${p.number} in ${p.owner}/${p.repo}`;
    case "threads": return `${p.kind === "pull" ? "Pull requests" : "Issues"} in ${p.owner}/${p.repo}`;
    case "newIssue": return "New issue";
    case "newPull": return "New pull request";
    case "activity": return `Activity in ${p.owner}/${p.repo}`;
    case "blame": return `Blame of ${p.path.slice(p.path.lastIndexOf("/") + 1)} in ${p.owner}/${p.repo}`;
    default: return `${p.owner}/${p.repo}`;
  }
}

// ---- small things the screens share

// how long ago, as people say it
export function ago(secs) {
  if (!secs) return "";
  const d = new Date(secs * 1000);
  const now = new Date();
  const s = (now - d) / 1000;
  if (s < 60) return "just now";
  if (s < 3600) { const m = Math.floor(s / 60); return `${m} ${m === 1 ? "minute" : "minutes"} ago`; }
  if (s < 86400) { const h = Math.floor(s / 3600); return `${h} ${h === 1 ? "hour" : "hours"} ago`; }
  const day = (x) => new Date(x.getFullYear(), x.getMonth(), x.getDate()).getTime();
  const days = Math.round((day(now) - day(d)) / 86400000);
  if (days === 1) return "Yesterday";
  if (d.getFullYear() === now.getFullYear()) return d.toLocaleDateString("en-US", { month: "short", day: "numeric" });
  return d.toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" });
}
const dayOf = (secs) => new Date(secs * 1000).toLocaleDateString("en-US", { year: "numeric", month: "short", day: "numeric" });
const timeOf = (secs) => {
  const d = new Date(secs * 1000);
  return `${dayOf(secs)}, ${d.toLocaleTimeString("en-US", { hour: "numeric", minute: "2-digit" }).toLowerCase()}`;
};
const short = (id) => String(id ?? "").slice(0, 7);
const plural = (n, one, many = `${one}s`) => `${n.toLocaleString("en-US")} ${n === 1 ? one : many}`;

const AVATAR = ["#1D5C42", "#1D4470", "#8A5A12", "#7A4E9C", "#5B7FB3", "#B5651D"];
function avatar(name, size = 24) {
  let h = 0;
  for (const c of String(name)) h = (h * 31 + c.codePointAt(0)) >>> 0;
  const a = el("span", { className: `avatar s${size}`, ariaHidden: "true", text: (String(name)[0] ?? "?").toUpperCase() });
  a.style.setProperty("--bg", AVATAR[h % AVATAR.length]);
  return a;
}

function lang(name) {
  if (!name) return null;
  return el("span", { className: "lang", dataset: { lang: name } }, el("span", { className: "dot" }), name);
}

function vis(pub) {
  return el("c-badge", { className: "vis", text: pub ? "Public" : "Private", tone: pub ? "green" : "amber", icon: pub ? "globe" : "lock" });
}

// a file of a run, a release or a package: a link on the website; in the app a
// button, `mine` for one's own repository, or anyone's public one saved where
// the person says. Words only where there is no way to it
function fileOf(host, p, f, mine, { text = f.name, className = "" } = {}) {
  const name = f.name.split("/").pop();
  if (f.url && host.web) return el("a", { className, href: f.url, download: name, text });
  const save = mine ?? (f.url && (async () => {
    b.disabled = true;
    try { const r = await host.data.savePublic(p.owner, p.repo, f.oid, name); if (r.saved) host.toast(`Saved ${r.name}`); }
    catch (e) { host.fail(e); }
    b.disabled = false;
  }));
  if (!save) return el("span", { className, text });
  const b = el("button", { type: "button", className: className || "linkish", text, onclick: save });
  return b;
}

function findField(placeholder, oninput, width) {
  const input = el("input", { type: "search", ariaLabel: placeholder, placeholder, autocomplete: "off", oninput });
  const l = el("label", { className: "gfind" }, icon("search", 14), input);
  if (width) l.style.setProperty("--w", `${width}px`);
  return [l, input];
}

const loading = () => el("div", { className: "empty", text: "Loading…" });
const nothing = (text) => el("div", { className: "empty", text });
const wrong = (e) => says(nothing(""), e);

function copyButton(text, label) {
  return el("button", { type: "button", className: "sq", ariaLabel: label, title: label, onclick: async (e) => {
    const b = e.currentTarget;
    try { await navigator.clipboard.writeText(text); b.classList.add("done"); setTimeout(() => b.classList.remove("done"), 1500); } catch { /* no clipboard here */ }
  } }, icon("copy", 14));
}

function btn(label, iconName, onclick, cls = "") {
  return el("button", { type: "button", className: `gbtn ${cls}`, onclick }, iconName ? icon(iconName, 16) : null, label ? el("span", { text: label }) : null);
}

function linkBtn(href, label, iconName, cls = "") {
  return link(href, { className: `gbtn ${cls}` }, iconName ? icon(iconName, 16) : null, el("span", { text: label }));
}

// a shown popup moved sideways, where it would run past the window's edge
function keepInView(panel) {
  panel.style.left = panel.style.right = "";
  const r = panel.getBoundingClientRect();
  const from = panel.offsetParent?.getBoundingClientRect().left ?? 0;
  const edge = document.documentElement.clientWidth - 8;
  if (r.left < 8) { panel.style.left = `${8 - from}px`; panel.style.right = "auto"; }
  else if (r.right > edge) { panel.style.left = `${edge - r.width - from}px`; panel.style.right = "auto"; }
}

addEventListener("resize", () => { for (const p of document.querySelectorAll(".pop-wrap .pop:not([hidden])")) keepInView(p); });

// a popup under a button: opens and closes with it, closes on a click
// outside or Escape
function popup(button, panel) {
  const wrap = el("div", { className: "pop-wrap" }, button, panel);
  panel.hidden = true;
  const close = () => { panel.hidden = true; button.ariaExpanded = "false"; };
  const open = () => {
    for (const other of document.querySelectorAll(".pop-wrap .pop:not([hidden])")) other.dispatchEvent(new Event("close"));
    panel.hidden = false;
    keepInView(panel);
    button.ariaExpanded = "true";
    wrap.dispatchEvent(new Event("open"));
    panel.querySelector("input, a, button")?.focus();
  };
  panel.addEventListener("close", close);
  button.addEventListener("click", () => (panel.hidden ? open() : close()));
  button.ariaExpanded = "false";
  const outside = (e) => { if (!wrap.isConnected) { document.removeEventListener("pointerdown", outside); return; } if (!wrap.contains(e.target)) close(); };
  document.addEventListener("pointerdown", outside);
  panel.addEventListener("keydown", (e) => { if (e.key === "Escape") { close(); button.focus(); } });
  wrap.addEventListener("go", close);
  return wrap;
}

// what did not load, in place of the page alone: the row at the top, and in a
// repository its name and tabs (`at` its main part), still lead away
function problem(e, at) {
  const { text } = failure(e);
  const card = el("div", { className: "card notfound" },
    icon("warn", 34), el("b", { text: /not found|no such|404/i.test(text) ? "Not found" : "This did not load" }), says(el("span"), e));
  if (at.localName === "main") at.replaceChildren(card);
  else at.replaceChildren(...at.querySelectorAll(":scope > .git-row"), el("div", { className: "git-page narrow" }, card));
}

// ---- the screens

export function render(href, outer) {
  const p = parse(href);
  const root = el("div", { className: "git" });
  // no link and no Back leaves a half-changed rule without asking
  const asked = (leave) => { if (!mayLeave(root, leave)) leave(); };
  const host = Object.create(outer, { go: { value: (to) => asked(() => outer.go(to)) }, back: { value: outer.back && (() => asked(() => outer.back())) } });
  root.addEventListener("go", (e) => { e.stopPropagation(); host.go(e.detail); });
  const views = { home, search, profile, new: newRepo, code, file, commits, commit, branches, tags, activity, settings, actions, releases, packages, images, threads, thread, newIssue, newPull, notifications, keys };
  // the site brings screens of its own (site/public.js)
  const view = host.screens?.[p.view] ?? views[p.view];
  // the site's front page leads on by itself
  if (!(host.web && p.view === "home")) root.append(frameRow(p, host, to, up(href)));
  const appOnly = ["newIssue", "newPull", "notifications"].includes(p.view) && !host.screens?.[p.view];
  if (!view || ((host.web || host.readOnly) && (["new", "settings", "keys"].includes(p.view) || (p.view === "newPull" && !host.web))) || (host.web && appOnly)) {
    problem("Not found", root);
    return root;
  }
  try { view(p, host, root); } catch (e) { problem(e, root); }
  return root;
}

// a member by name, leading to their page; one whose name is not known here
// ("member 1a2b3c4d") has none to lead to
const person = (name) => (/^[a-z0-9-]+$/.test(name ?? "") ? link(to.profile(name), { className: "by-name", text: name }) : el("b", { text: name ?? "" }));

// what a commit says, with each #12 leading to that issue or pull request
function withNumbers(p, text) {
  return text.split(/(?<![\w#&/])(#[1-9][0-9]{0,8})(?!\w)/).map((part, i) => (i % 2 ? link(to.issue(p.owner, p.repo, part.slice(1)), { text: part }) : part));
}

function repoRow(r, showOwner) {
  return el("div", { className: "repo-row" },
    el("div", { className: "top" }, link(to.repo(r.owner, r.name), { className: "rname", text: showOwner ? `${r.owner}/${r.name}` : r.name, title: showOwner ? `${r.owner}/${r.name}` : r.name }), r.bare ? null : vis(r.public)),
    r.description ? el("p", { text: r.description }) : null,
    el("div", { className: "meta" }, lang(r.language), starCount(r), r.updated ? el("span", { text: `Updated ${ago(r.updated)}` }) : null));
}

function starCount(r) {
  return r.stars ? el("span", { className: "stars", title: plural(r.stars, "star") }, icon("star", 14), r.stars.toLocaleString("en-US")) : null;
}

function repoList(list, showOwner, empty) {
  const card = el("div", { className: "card repos" });
  card.replaceChildren(...(list.length ? list.map((r) => repoRow(r, showOwner)) : [nothing(empty)]));
  return card;
}

const byUpdated = (a, b) => (b.updated ?? 0) - (a.updated ?? 0);

// one's own repositories with the stars the site counts: a public one's are
// not on this device
async function withStars(host, list) {
  if (host.web || !list.some((r) => r.public)) return list;
  const stars = new Map((await host.data.siteRepos(host.me())).map((r) => [r.name, r.stars]));
  return list.map((r) => ({ ...r, stars: stars.get(r.name) ?? 0 }));
}

function home(p, host, root) {
  let list = [];
  // each organisation's own beside them, as each answers
  const orgs = new Map();
  const missing = new Map();
  const [find, input] = findField("Find a repository", () => redraw(), 240);
  const section = el("section", { className: "main-col" },
    el("div", { className: "head" }, el("h1", { text: "Your repositories" }), find,
      host.readOnly ? null : linkBtn(to.newRepo(), "New", "plus", "primary")),
    el("div", { className: "card" }, loading()));
  // the list redraws in place
  const redraw = () => {
    const q = input.value.trim().toLowerCase();
    const both = orgs.size ? [...list, ...orgs.values()].flat().sort(byUpdated) : list;
    const shown = both.filter((r) => !q || `${r.owner}/${r.name} ${r.description ?? ""}`.toLowerCase().includes(q));
    const card = repoList(shown, orgs.size > 0, q ? "No repository matches" : "No repositories yet");
    for (const [name, e] of missing) card.append(el("div", { className: "org-missing" }, el("b", { text: name }), wrong(e)));
    section.lastChild.replaceWith(card);
  };
  const members = el("div", { className: "card members" }, loading());
  root.append(el("main", { className: "git-page git-home" }, section,
    el("aside", { className: "side-col" }, el("h2", { text: "From members" }), members)));
  host.data.mine().then((l) => {
    list = [...l].sort(byUpdated);
    redraw();
    withStars(host, list).then((s) => { list = s; redraw(); }).catch(() => {}); // the site is out of reach: the list stands without its stars
  }).catch((e) => { section.lastChild.replaceWith(el("div", { className: "card" }, wrong(e))); });
  for (const o of host.others?.() ?? []) {
    o.list().then((l) => { if (l.length) { orgs.set(o.name, l); redraw(); } }, (e) => { missing.set(o.name, e); redraw(); });
  }
  host.data.recent().then((hits) => {
    const theirs = (hits.hits ?? []).filter((r) => r.owner !== host.me()).slice(0, 8);
    members.replaceChildren(...(theirs.length ? theirs.map((r) => link(to.repo(r.owner, r.name), { className: "member-row" },
      avatar(r.owner, 28),
      el("span", { className: "what" },
        el("span", { className: "rname", text: `${r.owner}/${r.name}`, title: `${r.owner}/${r.name}` }),
        r.description ? el("span", { className: "desc", text: r.description }) : null,
        el("span", { className: "meta" }, lang(r.language), el("span", { text: ago(r.updated) })))))
      : [nothing("No public repositories from members yet")]));
  }).catch(() => members.replaceChildren(nothing("Members' repositories did not load")));
}

function search(p, host, root) {
  const q = p.q.trim();
  const type = p.type;
  const filters = { owner: p.owner, lang: p.lang, sort: p.sort };
  const full = [q, filters.owner && `owner:${filters.owner}`, filters.lang && `lang:${/\s/.test(filters.lang) ? `"${filters.lang}"` : filters.lang}`].filter(Boolean).join(" ");
  const counts = { repos: el("span", { className: "n" }), code: el("span", { className: "n" }) };
  const tab = (key, label, iconName) => link(to.search(q, key, filters), { className: "kind", ariaCurrent: key === type ? "page" : undefined },
    icon(iconName, 16), el("span", { className: "label", text: label }), counts[key]);
  const owners = el("div", { className: "facet" });
  const langs = el("div", { className: "facet" });
  const heading = el("h1", { text: q ? `Searching for “${q}”…` : host.web && type === "repos" ? "Public repositories" : "Search" });
  const order = (sort, text) => link(to.search(q, type, { ...filters, sort }), { ariaCurrent: p.sort === sort ? "true" : undefined, text });
  const orders = el("nav", { className: "orders", ariaLabel: "Order" }, order("", q ? "Best match" : "Changed lately"), order("stars", "Most stars"));
  const results = el("div", { className: "results-col" }, loading());
  const more = el("div");
  root.append(el("main", { className: "git-page git-search" },
    el("aside", { className: "filters" },
      el("nav", { className: "kinds", ariaLabel: "Result type" }, tab("repos", "Repositories", "repo"), tab("code", "Code", "code")),
      owners, langs),
    el("section", { className: "main-col" }, el("div", { className: "head" }, heading, type === "repos" ? orders : null), results, more)));
  // the site's search with no words is its whole list
  if (!q && !(host.web && type === "repos")) {
    results.replaceChildren(el("div", { className: "card" }, nothing(host.web ? "Search public repositories and their code" : "Search repositories and code")));
    return;
  }
  const check = (group, value, n) => {
    const on = filters[group] === value;
    const next = { ...filters, [group]: on ? "" : value };
    return link(to.search(q, type, next), { className: "check", role: "checkbox", ariaChecked: String(on) },
      el("span", { className: "box" }, on ? icon("check", 12) : null),
      group === "lang" ? lang(value) : el("span", { text: value }),
      el("span", { className: "n", text: String(n) }));
  };
  const facet = (box, group, heading, counts) => {
    const entries = Object.entries(counts ?? {}).sort((a, b) => b[1] - a[1]).slice(0, 8);
    if (filters[group] && !entries.some(([k]) => k === filters[group])) entries.unshift([filters[group], 0]);
    box.replaceChildren(...(entries.length ? [el("h2", { text: heading }), ...entries.map(([k, n]) => check(group, k, n))] : []));
  };
  const plain = host.data.searchRepos(q, 1, p.sort);
  const plainCode = q ? host.data.searchCode(q, 1) : Promise.reject(new Error("no words"));
  plain.then((r) => { counts.repos.textContent = String(r.total ?? 0); }).catch(() => {});
  plainCode.then((r) => { counts.code.textContent = String(r.total ?? 0); }).catch(() => {});
  (type === "code" ? plainCode : plain).then((r) => {
    facet(owners, "owner", "Owner", r.facets?.owners);
    facet(langs, "lang", "Language", r.facets?.languages);
  }).catch(() => {});
  const shown = [];
  let page = 1;
  const draw = (r) => {
    const total = r.total ?? 0;
    const forWhat = q ? ` for “${q}”` : "";
    heading.textContent = type === "code" ? `${plural(total, "code result")}${forWhat}` : `${plural(total, q ? "repository" : "public repository", q ? "repositories" : "public repositories")}${forWhat}`;
    shown.push(...(r.hits ?? []));
    if (type === "code") {
      results.replaceChildren(...(shown.length ? shown.map((h) => codeHit(h)) : [el("div", { className: "card" }, nothing("No code matches"))]));
    } else {
      results.replaceChildren(shown.length ? repoList(shown, true, "") : el("div", { className: "card" }, nothing("No repository matches")));
    }
    more.replaceChildren(shown.length < total && (r.hits ?? []).length
      ? btn("More results", "", () => { page++; get().then(draw).catch(host.fail); }, "more") : "");
  };
  const get = () => (type === "code" ? host.data.searchCode(full, page) : host.data.searchRepos(full, page, p.sort));
  (full === q ? (type === "code" ? plainCode : plain) : get()).then(draw).catch((e) => {
    heading.textContent = `Search for “${q}”`;
    results.replaceChildren(el("div", { className: "card" }, wrong(e)));
  });
}

// a line of code with the matched parts marked, as text
function marked(text, ranges) {
  const out = [];
  let at = 0;
  const chars = [...text];
  for (const [s, e] of [...(ranges ?? [])].sort((a, b) => a[0] - b[0])) {
    if (s < at || e <= s) continue;
    out.push(chars.slice(at, s).join(""), el("mark", { text: chars.slice(s, e).join("") }));
    at = e;
  }
  out.push(chars.slice(at).join(""));
  return out;
}

function codeHit(h) {
  return el("div", { className: "card code-hit" },
    el("div", { className: "hit-head" }, avatar(h.owner, 20),
      link(to.repo(h.owner, h.repo), { className: "rname", text: `${h.owner}/${h.repo}`, title: `${h.owner}/${h.repo}` }),
      el("span", { className: "slash", text: "/" }),
      link(to.blob(h.owner, h.repo, h.ref, h.path), { className: "path", text: h.path, title: h.path })),
    el("div", { className: "hit-lines" }, (h.lines ?? []).map((l) => el("div", { className: "hl" },
      el("span", { className: "n", text: String(l.number) }), el("span", { className: "t" }, ...marked(l.text, l.ranges))))));
}

function profile(p, host, root) {
  const owner = p.owner;
  const count = el("span", { className: "count", text: "" });
  const own = !host.web && owner === host.me();
  let list = [];
  const [find, input] = findField("Find a repository", () => redraw(), 260);
  const section = el("section", { className: "main-col" },
    el("div", { className: "head" }, el("h2", { text: "Repositories" }), find), el("div", { className: "card" }, loading()));
  const redraw = () => {
    const q = input.value.trim().toLowerCase();
    const shown = list.filter((r) => !q || `${r.name} ${r.description ?? ""}`.toLowerCase().includes(q));
    section.lastChild.replaceWith(repoList(shown, false, q ? "No repository matches" : "No public repositories yet"));
  };
  const starred = el("section", { className: "starred", hidden: true });
  root.append(el("main", { className: "git-page git-profile" },
    el("aside", { className: "who" }, avatar(owner, 120), el("h1", { text: owner }), count),
    el("div", { className: "main-col" }, host.web ? null : accountActivity(host, owner), section, starred)));
  Promise.all([own ? host.data.stars() : null, host.data.userStars(owner).catch(() => []), // the page says so where its repositories are
  ]).then(([mine, cards]) => {
    // one's own list is one's own files; the site adds what it knows of each
    const known = new Map(cards.map((c) => [`${c.owner}/${c.name}`.toLowerCase(), c]));
    const all = mine ? mine.repos.map((r) => known.get(`${r.owner}/${r.name}`.toLowerCase()) ?? { ...r, bare: true }) : cards;
    if (!all.length) return;
    starred.hidden = false;
    starred.replaceChildren(el("div", { className: "head" }, el("h2", { text: "Starred" }), mine ? starsShown(host, mine) : null), repoList(all, true, ""));
  }).catch(host.fail);
  host.data.userRepos(owner).then((l) => {
    list = l.filter((r) => r.public).sort(byUpdated);
    count.textContent = plural(list.length, "public repository", "public repositories");
    redraw();
    if (own) withStars(host, list).then((s) => { list = s; redraw(); }).catch(() => {}); // as on the home page
  }).catch((e) => problem(e, root));
}

// the repository name rule (docs/design/git.md, Decided), told before asking
export function nameProblem(name) {
  if (!name) return "Give it a name";
  if (name.length > 100) return "At most 100 characters";
  if (!/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(name)) return "Letters, digits, '.', '_' and '-', starting with a letter or digit";
  if (name.includes("..")) return "No '..'";
  if (name.toLowerCase().endsWith(".git")) return "Not ending in .git";
  return "";
}

function newRepo(p, host, root) {
  const owners = host.owners?.() ?? [{ name: host.me(), create: (...a) => host.data.create(...a) }];
  let owner = owners[0];
  const name = el("input", { id: "repo-name", autocomplete: "off", spellcheck: false, autofocus: true });
  const about = el("input", { id: "repo-about", autocomplete: "off" });
  const said = el("span", { className: "said", role: "alert" });
  let pub = false;
  const choice = (key, label, line, iconName) => {
    const radio = el("input", { type: "radio", name: "vis", checked: key === pub, onchange: () => { pub = key; drawChoices(); } });
    return el("label", { className: "choice", dataset: { on: String(key === pub) } }, radio, icon(iconName, 20),
      el("span", { className: "words" }, el("b", { text: label }), el("span", { text: line })));
  };
  const choices = el("fieldset", { className: "choices" });
  const drawChoices = () => choices.replaceChildren(el("legend", { text: "Who can see it" }),
    choice(false, "Private", owner.org ? `Those with access to Git in ${owner.name}.` : "Only you. Opens in the Commonty app.", "lock"),
    ...(owner.org ? [] : [choice(true, "Public", "Anyone on the internet can browse and clone it.", "globe")]));
  drawChoices();
  const create = el("button", { type: "submit", className: "gbtn primary big", text: "Create repository" });
  const form = el("form", { className: "new-form", onsubmit: async (e) => {
    e.preventDefault();
    const n = name.value.trim();
    const bad = nameProblem(n);
    said.textContent = bad;
    if (bad) { name.focus(); return; }
    create.disabled = true;
    // the repository shows at once, saving; a refusal brings this form back
    // with the reason
    const me = owner.name;
    const made = owner.create(n, about.value.trim(), pub);
    host.go(to.repo(me, n));
    made.then(() => host.toast(`Created ${me}/${n}`), (err) => {
      host.fail(`${me}/${n} was not created: ${err}`);
      host.go(to.newRepo());
    });
  } },
    el("h1", { text: "New repository" }),
    el("div", { className: "owner-name" },
      owners.length > 1
        ? el("c-select", { label: "Owner", options: owners.map((o) => ({ value: o.name })), value: owner.name, onchange: (e) => { owner = owners.find((o) => o.name === e.detail) ?? owner; if (owner.org) pub = false; drawChoices(); } })
        : el("label", {}, el("span", { className: "label", text: "Owner" }), el("span", { className: "owner-box" }, avatar(owner.name, 22), owner.name)),
      el("span", { className: "slash", text: "/" }),
      el("label", {}, el("span", { className: "label", text: "Name" }), name)),
    said,
    el("label", {}, el("span", { className: "label", text: "Description" }), about),
    choices,
    el("div", { className: "buttons" }, create, linkBtn(to.home(), "Cancel", "", "big")));
  name.addEventListener("input", () => { if (said.textContent) said.textContent = nameProblem(name.value.trim()); });
  root.append(el("main", { className: "git-page git-new" }, form));
}

// the same address with the repository's name as its owner gave it
function canonical(href, p, name) {
  let url;
  try { url = new URL(href, "https://git.invalid"); } catch { return null; }
  const segs = url.pathname.split("/");
  if (segs.length < 3 || decodeURIComponent(segs[2]) !== p.repo) return null;
  segs[2] = enc(name);
  return segs.join("/") + url.search;
}

// what every repository page loads first: the repository, and its head
function repoPage(p, host, root, active, fill) {
  const head = el("c-repohead", { owner: p.owner, repo: p.repo, active, about: "",
    links: { owner: to.profile(p.owner), repo: to.repo(p.owner, p.repo) },
    tabs: [
      { key: "code", label: "Code", href: to.repo(p.owner, p.repo) },
      ...[{ key: "issues", label: "Issues", href: to.issues(p.owner, p.repo) },
        { key: "pulls", label: "Pull requests", href: to.pulls(p.owner, p.repo) }],
      { key: "commits", label: "Commits", href: to.commits(p.owner, p.repo, p.ref) },
      { key: "branches", label: "Branches", href: to.branches(p.owner, p.repo) },
      { key: "tags", label: "Tags", href: to.tags(p.owner, p.repo) },
      { key: "releases", label: "Releases", href: to.releases(p.owner, p.repo) },
      { key: "packages", label: "Packages", href: to.packages(p.owner, p.repo) },
      { key: "actions", label: "Actions", href: to.actions(p.owner, p.repo) },
      ...(host.web ? [] : [{ key: "activity", label: "Activity", href: to.activity(p.owner, p.repo) }]),
      ...(host.web ? [{ key: "contributors", label: "Contributors", href: to.contributors(p.owner, p.repo) }] : []),
      ...(host.web || host.org || p.owner !== host.me() ? [] : [{ key: "images", label: "Images", href: to.images(p.owner, p.repo, p.ref) }]),
      ...(host.web || host.readOnly || p.owner !== host.me() ? [] : [{ key: "settings", label: "Settings", href: to.settings(p.owner, p.repo) }]),
    ] });
  const main = el("main", { className: "git-page repo-main" }, loading());
  root.append(head, main);
  // how many are open, on their tabs, on every page of the repository
  if (!host.web) {
    for (const [kind, key] of [["issue", "issues"], ["pull", "pulls"]]) {
      host.data.issues(p.owner, p.repo, kind, "open").then((found) => {
        head.update({ tabs: head.tabs.map((t) => (t.key === key ? { ...t, count: found.open } : t)) });
      }).catch(() => {});
    }
  }
  host.data.repo(p.owner, p.repo).then((r) => {
    // asked in another case: the address its owner gave it, as GitHub does
    if (r.name && r.name !== p.repo && r.name.toLowerCase() === p.repo.toLowerCase()) {
      const at = canonical(location.pathname + location.search, p, r.name);
      if (at) { (host.redirect ?? host.go)(at); return; }
    }
    head.update({ about: r.description ?? "", public: r.public });
    if (r.forkOf && !head.querySelector(".forked")) {
      const [fo, fr] = r.forkOf.split("/");
      head.querySelector(".name")?.after(el("p", { className: "forked" }, "Forked from ", link(to.repo(fo, fr), { text: r.forkOf })));
    }
    const ref = p.ref || r.defaultBranch;
    main.replaceChildren();
    if (r.saving) main.append(el("div", { className: "saving" }, el("c-badge", { text: "Saving to your boxes", tone: "amber", icon: "clock" })));
    fill(main, r, ref);
    host.beside?.(p, main, r, ref);
    if (!r.saving) host.data.prefetch?.(p.owner, p.repo, ref);
  }).catch((e) => problem(e, root));
}

function branchPicker(p, host, repo, ref, target) {
  const label = el("span", { className: "ref", text: /^[0-9a-f]{40,64}$/.test(ref) ? short(ref) : ref });
  const button = el("button", { type: "button", className: "gbtn", ariaHasPopup: "menu" }, icon("branch", 16), label, icon("down", 14));
  const [find, input] = findField("Find a branch", () => draw());
  const list = el("div", { className: "pitems" });
  const panel = el("div", { className: "pop branches-pop", role: "menu" }, find, list,
    link(to.branches(p.owner, p.repo), { className: "all", text: "All branches" }));
  let names = null;
  const draw = () => {
    if (!names) { list.replaceChildren(el("span", { className: "none", text: "Loading…" })); return; }
    const q = input.value.trim().toLowerCase();
    const shown = names.filter((n) => n.toLowerCase().includes(q));
    list.replaceChildren(...(shown.length ? shown.map((n) => link(target(n), { className: "item", role: "menuitemradio", ariaChecked: String(n === ref) },
      el("span", { className: "tick" }, n === ref ? icon("check", 14) : null), el("span", { className: "bn", text: n, title: n })))
      : [el("span", { className: "none", text: "No branch matches" })]));
  };
  const wrap = popup(button, panel);
  wrap.addEventListener("open", () => {
    draw();
    if (names) return;
    host.data.branches(p.owner, p.repo, true).then((b) => { names = b.map((x) => x.name); draw(); }).catch(() => { names = [repo.defaultBranch]; draw(); });
  });
  return wrap;
}

// the HTTPS clone address: the site's, never the app's commonty:// one
function httpsOf(p, repo) {
  return /^https:\/\//.test(repo.cloneUrl ?? "") ? repo.cloneUrl : `https://git.commonty.org/${p.owner}/${p.repo}.git`;
}

// one's own files as one file, made from this device's copy
function downloads(p, host, repo) {
  if (host.web || host.readOnly || p.owner !== host.me() || !repo.commits) return [];
  const save = async (e, kind) => {
    const pressed = e.currentTarget;
    pressed.disabled = true;
    try { const r = await host.data.archive(p.repo, p.ref, kind); host.toast(`Saved to ${r.path}`); }
    catch (err) { host.fail(err); }
    pressed.disabled = false;
  };
  return [el("span", { className: "wl", text: "Or without git" }),
    el("div", { className: "row" }, ["zip", "tar.gz"].map((kind) => el("c-button", { variant: "secondary", size: "small", label: `Download ${kind}`, onclick: (e) => save(e, kind) })))];
}

function cloneBox(p, host, repo) {
  const button = el("button", { type: "button", className: "gbtn primary", ariaHasPopup: "dialog" }, icon("code", 16), el("span", { text: "Clone" }), icon("down", 14));
  const https = httpsOf(p, repo);
  const ways = [];
  // commonty:// is the owner's own address, read and write (git.md, Decided)
  if (!host.web && p.owner === host.me()) ways.push(["Commonty app", `commonty://${p.owner}/${p.repo}`]);
  if (repo.public) ways.push(["HTTPS", https]);
  const panel = el("div", { className: "pop clone-pop", role: "dialog", ariaLabel: "Clone" }, el("b", { text: "Clone" }),
    ...ways.map(([label, url]) => el("div", { className: "way" }, el("span", { className: "wl", text: label }),
      el("div", { className: "url" }, el("span", { className: "u", text: url, title: url }), copyButton(url, `Copy ${label} address`)),
      el("div", { className: "url" }, el("span", { className: "u", text: `git clone ${url}`, title: `git clone ${url}` }), copyButton(`git clone ${url}`, `Copy the ${label} command`)))), ...(host.cloneMore?.(p, repo) ?? downloads(p, host, repo)));
  return popup(button, panel);
}

// whether others see the list of what the person starred
function starsShown(host, mine) {
  const box = el("c-check", { checked: mine.shown, label: "Show this list on my page", line: "Each repository still counts your star and can show who gave it." });
  box.addEventListener("change", async () => {
    box.disabled = true;
    try {
      const r = await host.data.stars({ show: box.checked });
      const soon = r.left ? " soon" : "";
      host.toast(r.shown ? `Shown on your page${soon}` : `Hidden from your page${soon}`);
    } catch (e) { box.checked = !box.checked; host.fail(e); }
    box.disabled = false;
  });
  return box;
}

// the person's star, and how many there are, as this device checked them
function starBox(p, host, repo) {
  if (host.web) return host.star?.(p, repo) ?? null;
  if (host.readOnly) return null;
  const button = btn("Star", "star", () => flip(), "star");
  const words = button.lastChild;
  const n = el("span", { className: "n" });
  button.append(n);
  let on = false;
  let count = repo.stars ?? 0;
  const draw = () => {
    words.textContent = on ? "Starred" : "Star";
    n.textContent = count.toLocaleString("en-US");
    button.ariaPressed = String(on);
    button.title = repo.public ? "Stars are public" : "Only those who can read this repository see its stars";
  };
  // the others' stars were not read this time: the count shown stays
  const take = (s) => { on = s.starred; button.disabled = s.may === false; if (s.whole !== false) count = s.stars; draw(); };
  draw();
  // not to be had here (a shared space's): no button
  host.data.star(p.owner, p.repo).then(take).catch(() => button.remove());
  const flip = async () => {
    const was = { starred: on, stars: count };
    const next = !on;
    take({ starred: next, stars: Math.max(0, count + (next ? 1 : -1)) });
    button.disabled = true;
    try {
      take(await host.data.star(p.owner, p.repo, next));
      if (next) host.toast(repo.public ? "Starred. Stars are public." : "Starred");
    } catch (e) { take(was); host.fail(e); }
  };
  return button;
}

// how closely the person follows a repository (git.md, Notifications): a word,
// custom's with the kinds that are on ("custom-issues-releases")
const HEARD = [{ value: "all", label: "All activity" }, { value: "participating", label: "Participating and mentions" }, { value: "custom", label: "Custom" }, { value: "ignore", label: "Ignore" }];
const KINDS = [["issues", "Issues"], ["pulls", "Pull requests"], ["releases", "Releases"], ["pushes", "Pushes"], ["runs", "Failed runs"]];
const levelOf = (word) => word.split("-")[0];

// custom's switches: `save` gets the new word
function kindsOf(word, save) {
  const on = new Set(word.split("-").slice(1));
  return el("div", { className: "kinds" }, KINDS.map(([kind, label]) => {
    const c = el("c-check", { label, checked: on.has(kind) });
    c.addEventListener("change", () => { if (c.checked) on.add(kind); else on.delete(kind); save(["custom", ...KINDS.map(([k]) => k).filter((k) => on.has(k))].join("-")); });
    return c;
  }));
}

function watchBox(p, host) {
  if (host.web) return null;
  const pick = el("c-select", { label: "Watch", bare: true, size: "small", title: "What you hear of", options: HEARD });
  const panel = el("div", { className: "pop kinds-pop", role: "dialog", ariaLabel: "What you hear of" });
  const which = popup(el("button", { type: "button", className: "gbtn", ariaHasPopup: "dialog", text: "Choose" }), panel);
  let kept = "";
  const show = (word) => { kept = word; pick.value = levelOf(word); which.hidden = levelOf(word) !== "custom"; };
  const draw = () => panel.replaceChildren(kindsOf(kept, save));
  // the newest choice is the one that stays
  let last = Promise.resolve();
  function save(word) {
    const before = kept;
    show(word);
    last = last.then(() => host.data.watch(p.owner, p.repo, word)).then(() => host.toast("Watching changed"), (e) => { if (kept === word) { show(before); draw(); } host.fail(e); });
  }
  which.hidden = true;
  host.data.watch(p.owner, p.repo).then((w) => { show(w.level); draw(); }).catch(() => {});
  pick.addEventListener("change", () => { save(pick.value); draw(); });
  return el("span", { className: "watch-box" }, icon("bell", 16), pick, which);
}

// one conversation, whatever its repository's level
const THREAD = [{ value: "usual", label: "As the repository" }, { value: "follow", label: "Follow" }, { value: "mute", label: "Mute" }];
function threadWatch(p, host) {
  if (host.web) return null;
  const pick = el("c-select", { label: "What you hear of this conversation", bare: true, size: "small", disabled: true, options: THREAD });
  let kept = "usual";
  host.data.watchThread(p.owner, p.repo, p.number).then((w) => { kept = w.thread; pick.update({ value: kept, disabled: false }); }).catch(() => {});
  pick.addEventListener("change", () => {
    const level = pick.value;
    host.data.watchThread(p.owner, p.repo, p.number, level).then(() => { kept = level; host.toast({ follow: "Following", mute: "Muted" }[level] ?? "As the repository"); }, (e) => { pick.value = kept; host.fail(e); });
  });
  return el("span", { className: "watch-box" }, icon("bell", 16), pick);
}

// the bell: what the person has not read yet
// What the person hears of, newest first: their repositories, the threads
// they took part in, mentions of them, and repositories they watch
function notifications(p, host, root) {
  const list = el("div", { className: "card nrows" }, loading());
  const read = btn("Mark all as read", "check", async () => {
    const now = Math.floor(Date.now() / 1000);
    try { await (host.readAll?.(now) ?? host.data.readNotifications(now)); host.toast("All read"); host.go(to.notifications()); } catch (e) { host.fail(e); }
  });
  const tell = el("c-check", { disabled: true, label: "Tell me about new stars" });
  host.data.stars().then((s) => { tell.checked = s.tell; tell.disabled = false; }).catch(() => { tell.hidden = true; });
  tell.addEventListener("change", () => host.data.stars({ tell: tell.checked }).then(() => host.go(to.notifications()), (e) => { tell.checked = !tell.checked; host.fail(e); }));
  root.append(el("main", { className: "git-page notif-page" }, el("div", { className: "tools" }, el("h1", { text: "Notifications" }), el("span", { className: "grow" }), tell, read), list));
  const WHY = { yours: "Yours", mention: "Mentioned", participating: "Participating", following: "Following", watching: "Watching" };
  hear(host, (n) => {
    read.hidden = !n.unread;
    list.replaceChildren(...(n.items.length ? n.items.map((i) => link(noticeOf(i), { className: `nrow${i.unread ? " unread" : ""}` },
      el("span", { className: `st ${i.what === "merged" ? "st-merged" : "st-open"}` }, icon(NOTICE[i.what] ?? (!i.number ? "warn" : i.pull ? (i.what === "merged" ? "merge" : "pull") : "issue"), 18)),
      el("span", { className: "what" },
        el("span", { className: "head" }, el("b", { text: i.by }), ` ${i.number || NOTICE[i.what] ? i.what : "failed"} `, el("span", { className: "ttl", text: i.title }), i.number ? el("span", { className: "num", text: ` #${i.number}` }) : null),
        i.text ? el("span", { className: "snip", text: i.text, title: i.text }) : null,
        el("span", { className: "by" }, el("span", { className: "mono", text: `${i.owner}/${i.repo}` }), el("span", { text: WHY[i.why] ?? "" }), el("span", { text: ago(i.time) }))),
      i.unread ? el("span", { className: "dot", ariaLabel: "Unread" }) : el("span")))
      : [nothing("Nothing yet")]),
    ...(n.missing ?? []).map(([name, e]) => el("div", { className: "org-missing" }, el("b", { text: name }), wrong(e))));
  }, (e) => list.replaceChildren(wrong(e)));
}

// what is told of no thread, and its icon; a failed run is the rest
const NOTICE = { starred: "star", released: "box", pushed: "commit" };
// where a notice leads: its thread; a star, its repository; a release, a
// branch's commits; a failed run, its runs
const noticeOf = (i) => (i.number ? (i.pull ? to.pull : to.issue)(i.owner, i.repo, i.number)
  : i.what === "pushed" ? to.commits(i.owner, i.repo, i.title, "") : ({ starred: to.repo, released: to.releases }[i.what] ?? to.actions)(i.owner, i.repo));

// another member's public repository, forked under the person's own name
// (git.md, Forks): the original's name unless they give another
function forkBox(p, host, repo) {
  if (host.web || host.readOnly || p.owner === host.me() || !repo.public) return null;
  const button = el("button", { type: "button", className: "gbtn", ariaHasPopup: "dialog" }, icon("fork", 16), el("span", { text: "Fork" }));
  const name = el("input", { className: "fork-name", ariaLabel: "Name", value: repo.name, autocomplete: "off", spellcheck: false });
  const said = el("span", { className: "said", role: "alert" });
  const go = el("button", { type: "submit", className: "gbtn primary", text: "Fork" });
  const panel = el("form", { className: "pop fork-pop", role: "dialog", ariaLabel: "Fork", onsubmit: async (e) => {
    e.preventDefault();
    const n = name.value.trim();
    const bad = nameProblem(n);
    said.textContent = bad;
    if (bad) return;
    go.disabled = true;
    try {
      await host.data.fork(p.owner, p.repo, n);
      host.toast(`Forked as ${host.me()}/${n}`);
      host.go(to.repo(host.me(), n));
    } catch (err) { says(said, err); go.disabled = false; }
  } }, el("b", { text: `Fork ${p.owner}/${repo.name}` }),
    el("label", {}, el("span", { className: "label", text: "Name" }), name), said, el("div", { className: "buttons" }, go));
  return popup(button, panel);
}

function crumbs(p, ref, path, lastIsFile) {
  const parts = path ? path.split("/") : [];
  const out = [link(to.tree(p.owner, p.repo, p.ref, ""), { className: "seg", text: p.repo })];
  parts.forEach((part, i) => {
    out.push(el("span", { className: "slash", text: "/" }));
    const at = parts.slice(0, i + 1).join("/");
    out.push(i === parts.length - 1 ? el("span", { className: "here", text: part }) : link(to.tree(p.owner, p.repo, p.ref, at), { className: "seg", text: part }));
  });
  return el("nav", { className: "crumbs", ariaLabel: "Path" }, ...out);
}

function lastBar(p, c, extra) {
  if (!c) return el("div", { className: "last-bar" }, el("span", { className: "cmsg", text: "No commits yet" }));
  return el("div", { className: "last-bar" }, avatar(c.author?.name ?? "?", 24),
    el("span", { className: "who", text: c.author?.name ?? "" }),
    link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary, title: c.summary }),
    el("span", { className: "id", text: short(c.id) }),
    el("span", { className: "when", text: ago(c.committer?.time ?? c.author?.time) }),
    extra);
}

function code(p, host, root) {
  // the files asked for beside the repository's card, not after it (the
  // branch left to the answer when the address names none): one wait, not two
  const shown = host.data.tree(p.owner, p.repo, p.ref, p.path);
  const newest = host.data.commits(p.owner, p.repo, p.ref, p.path, 1).then((log) => log.commits?.[0]);
  for (const asked of [shown, newest]) asked.catch(() => {});
  repoPage(p, host, root, "code", (main, repo, ref) => {
    const path = p.path;
    const tools = el("div", { className: "tools" }, branchPicker(p, host, repo, ref, (b) => to.tree(p.owner, p.repo, b, path)));
    if (path) tools.append(crumbs(p, ref, path));
    else tools.append(link(to.branches(p.owner, p.repo), { className: "count-link" }, icon("branch", 15), el("span", { text: plural(repo.branches ?? 0, "branch", "branches") })));
    tools.append(...[el("span", { className: "grow" }), goToFile(p, host, ref), starBox(p, host, repo), watchBox(p, host), forkBox(p, host, repo), cloneBox(p, host, repo)].filter(Boolean));
    const files = el("div", { className: "card tree-card" }, loading());
    const readme = el("div");
    // the front page of a repository says what it is beside its files
    if (path) main.append(tools, files, readme);
    else {
      main.classList.add("front");
      tools.querySelector(".count-link").after(tagCount(p, host));
      main.append(el("div", { className: "front-main" }, tools, files, readme), aboutSide(p, host, repo, ref));
    }
    if (!repo.commits && !repo.branches) { files.replaceWith(emptyRepo(p, host, repo)); return; }
    shown.then((tree) => {
      const lasts = new Map();
      const rows = tree.entries.map((e) => {
        const msg = el("span", { className: "cmsg" });
        const when = el("span", { className: "when" });
        lasts.set(e.name, [msg, when]);
        const target = e.kind === "dir" ? to.tree(p.owner, p.repo, p.ref, e.path) : to.blob(p.owner, p.repo, p.ref, e.path);
        return el("div", { className: "frow" },
          link(target, { className: "fname" }, icon(e.kind === "dir" ? "folder" : "file", 16), el("span", { text: e.name, title: e.name })),
          msg, when);
      });
      if (path) {
        const cut = path.lastIndexOf("/");
        rows.unshift(el("div", { className: "frow" }, link(to.tree(p.owner, p.repo, p.ref, cut > 0 ? path.slice(0, cut) : ""), { className: "fname up", ariaLabel: "Up one folder" }, icon("folder", 16), el("span", { text: ".." })), el("span"), el("span")));
      }
      const state = el("span", { className: "head-check" });
      const end = el("span", { className: "bar-end" }, state, link(to.commits(p.owner, p.repo, p.ref, path), { className: "count-link" }, icon("clock", 15),
        el("span", { text: path || !repo.commits ? "History" : plural(repo.commits, "commit") })));
      // the files do not wait for who changed them last: a large repository
      // coming in has their list long before its history
      let bar = el("div", { className: "last-bar" }, el("span", { className: "cmsg", text: "Loading…" }), end);
      files.replaceChildren(bar, ...rows);
      newest.then((head) => {
        if (!path && head) checkState(p, host, head.id, state);
        bar.replaceWith(lastBar(p, head, end));
      }).catch(() => bar.replaceChildren(el("span", { className: "cmsg" }), end)); // the files stand without it
      host.data.last(p.owner, p.repo, ref, path).then((last) => {
        for (const [name, [msg, when]] of lasts) {
          const c = last?.[name];
          if (!c) continue;
          msg.replaceWith(link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary, title: c.summary }));
          when.textContent = ago(c.committer?.time ?? c.author?.time);
        }
      }).catch(() => {});
      const named = tree.entries.find((e) => e.kind === "file" && /^readme(\.(md|markdown|txt))?$/i.test(e.name));
      const getting = path ? (named ? host.data.blob(p.owner, p.repo, ref, named.path) : Promise.resolve(null)) : host.data.readme(p.owner, p.repo, ref);
      getting.then((b) => { if (b && b.text !== null && b.text !== undefined) readme.replaceWith(readmeCard(p, host, ref, b)); }).catch(() => {});
    }).catch((e) => files.replaceChildren(wrong(e)));
  });
}

// What stands of a commit's runs: those going, the newest attempt of each job,
// and the attempts behind them. A workflow going again puts all it ran before
// behind it
function standing(all, commit) {
  const runs = (all ?? []).filter((r) => r.commit === commit);
  const going = runs.filter((r) => r.live);
  const again = new Set(going.map((r) => r.workflow));
  const latest = new Map(), older = [];
  for (const r of runs.filter((r) => !r.live).sort((x, y) => y.started - x.started)) {
    const job = `${r.workflow}\n${r.job}`;
    if (again.has(r.workflow) || latest.has(job)) older.push(r); else latest.set(job, r);
  }
  return { going, latest: [...latest.values()], older };
}

// a commit's runs as one word: failed if any stands failed, else running or
// waiting if any still is, else passed; nothing when it has none
function checkState(p, host, commit, into) {
  host.data.runs(p.owner, p.repo).then((all) => {
    const { going, latest } = standing(all, commit);
    if (!going.length && !latest.length) return;
    const is = (...words) => latest.some((r) => words.includes(r.conclusion));
    const [word, tone] = is("failure", "failed", "timed_out") || going.some((r) => r.conclusion.startsWith("failed")) ? ["Failed", "red"]
      : going.length ? ["Running", "blue"] : is("waiting", "queued", "pending") ? ["Waiting", "amber"]
      : latest.every((r) => ["success", "skipped", "neutral"].includes(r.conclusion)) ? ["Passed", "green"] : ["Cancelled", "grey"];
    into.replaceChildren(link(to.actions(p.owner, p.repo), { ariaLabel: `Checks: ${word}` }, el("c-badge", { text: word, tone })));
  }).catch(() => {}); // an extra beside the files: left out if it cannot be read
}

function tagCount(p, host) {
  const at = link(to.tags(p.owner, p.repo), { className: "count-link tag-count" });
  host.data.tags(p.owner, p.repo).then((t) => at.replaceChildren(icon("label", 15), el("span", { text: plural(t.length, "tag") }))).catch(() => {}); // an extra beside the files: left out if it cannot be read
  return at;
}

const LANGUAGE_NAMES = { rust: "Rust", python: "Python", javascript: "JavaScript", typescript: "TypeScript", c: "C", cpp: "C++", go: "Go", java: "Java",
  kotlin: "Kotlin", swift: "Swift", ruby: "Ruby", php: "PHP", csharp: "C#", shell: "Shell", nix: "Nix", lean: "Lean", html: "HTML", css: "CSS", scss: "SCSS",
  sql: "SQL", haskell: "Haskell", ocaml: "OCaml", lua: "Lua", zig: "Zig", elixir: "Elixir", erlang: "Erlang", scala: "Scala", dart: "Dart", vue: "Vue",
  svelte: "Svelte", tex: "TeX", r: "R", julia: "Julia", perl: "Perl", kicad: "KiCad", make: "Makefile", dockerfile: "Dockerfile" };

// `ask()` until its answer is no longer `counting`, each shown by `show`,
// while `at` is on the page and for two minutes at most
function whileCounting(at, ask, show, asks = 120) {
  const again = (a) => {
    show(a);
    if (a?.counting && asks-- > 0) setTimeout(() => { if (at.isConnected) ask().then(again).catch(() => {}); }, 1000); // what is shown stays
  };
  return again;
}

const sum = (days, from = 0) => days.reduce((n, [d, c]) => n + (d > from ? c : 0), 0);
const today = () => Math.floor(Date.now() / 86400000);
// how much was committed lately, over its calendar
function yearCard(days) {
  return [el("div", { className: "year-top" }, el("b", { text: `${plural(sum(days, today() - 371), "commit")} in the last year` }), el("span", { className: "note", text: `${sum(days, today() - 30).toLocaleString("en-US")} in the last 30 days` })),
    el("c-year", { days, unit: "commit" })];
}

// the account's own year: every repository's days together, and each one's sum
function accountActivity(host, owner) {
  const box = el("section", { className: "card year-card", ariaLabel: "Activity", hidden: true });
  const show = (a) => {
    const by = new Map();
    for (const r of a.repos) for (const [d, n] of r.days) by.set(d, (by.get(d) ?? 0) + n);
    const each = a.repos.map((r) => [r.name, sum(r.days, today() - 371)]).filter(([, n]) => n).sort((x, y) => y[1] - x[1]).slice(0, 5);
    box.hidden = !a.repos.length;
    box.replaceChildren(...yearCard([...by].sort((x, y) => x[0] - y[0])),
      ...each.map(([name, n]) => link(to.activity(owner, name), { className: "about-line" }, icon("repo", 15), el("span", { text: name }), el("span", { className: "note", text: plural(n, "commit") }))),
      ...(a.counting ? [el("p", { className: "note", text: "Counting" })] : a.elsewhere ? [el("p", { className: "note", text: `${plural(a.elsewhere, "repository", "repositories")}${owner === host.me() ? " not on this device yet" : ""} ${a.elsewhere === 1 ? "is" : "are"} not counted.` })] : []));
  };
  host.data.accountActivity(owner).then(whileCounting(box, () => host.data.accountActivity(owner, true), show)).catch(() => {}); // beside the repositories: left out if it cannot be read
  return box;
}

// a repository's year, what was asked and offered, and who wrote it
function activity(p, host, root) {
  repoPage(p, host, root, "activity", (main) => {
    const year = el("section", { className: "card year-card" }, loading());
    const talk = el("div", { className: "card rows-of" });
    const people = el("section", { className: "card year-card", hidden: true });
    main.append(el("div", { className: "tools" }, el("h1", { text: "Activity" })), year, talk, people);
    for (const [kind, label, place, at] of [["issue", "Issues", to.issues(p.owner, p.repo), 0], ["pull", "Pull requests", to.pulls(p.owner, p.repo), 1]]) {
      const row = el("div", { className: "about-line" }, link(place, { text: label }));
      row.style.order = String(at);
      talk.append(row);
      Promise.all(["open", "closed"].map((state) => host.data.issues(p.owner, p.repo, kind, state))).then(([open, closed]) => {
        const lately = [...open.items, ...closed.items].filter((t) => t.created * 1000 > Date.now() - 365 * 86400000).length;
        row.append(el("span", { className: "note", text: `${lately.toLocaleString("en-US")} opened in the last year · ${open.open.toLocaleString("en-US")} open · ${open.closed.toLocaleString("en-US")} closed` }));
      }).catch((e) => row.append(says(el("span", { className: "note" }), e)));
    }
    const show = (a) => {
      // a box of an older version says no days
      if (a.days) year.replaceChildren(...yearCard(a.days), ...(a.counting ? [el("p", { className: "note", text: "Counting" })] : []));
      else year.replaceChildren(nothing("The boxes that keep this repository do not count its days yet"));
      people.hidden = !a.contributors.length;
      people.replaceChildren(el("h2", {}, el("span", { text: "Contributors" }), el("span", { className: "count", text: String(a.total ?? a.contributors.length) })),
        ...a.contributors.slice(0, 100).map((c) => el("div", { className: "about-line" }, avatar(c.name, 24), el("span", { text: c.name }), el("span", { className: "note", text: plural(c.commits, "commit") }))));
    };
    host.data.activity(p.owner, p.repo).then(whileCounting(year, () => host.data.activity(p.owner, p.repo, true), show)).catch((e) => year.replaceChildren(wrong(e)));
  });
}

// beside a repository's files: what it is, its releases, what it is written
// in and who wrote it. A part with nothing to say is left out
function aboutSide(p, host, repo, ref) {
  const licence = el("div");
  const releases = el("section");
  const languages = el("section");
  const contributors = el("section");
  releases.hidden = languages.hidden = contributors.hidden = true;
  host.data.tree(p.owner, p.repo, ref, "").then((t) => {
    const named = t.entries.find((e) => e.kind === "file" && /^(licen[cs]e|copying)(\.(md|txt))?$/i.test(e.name));
    if (named) licence.append(link(to.blob(p.owner, p.repo, ref === repo.defaultBranch ? "" : ref, named.path), { className: "about-line" }, icon("file", 15), el("span", { text: "Licence" })));
  }).catch(() => {}); // an extra beside the files: left out if it cannot be read
  host.data.releases(p.owner, p.repo).then((list) => {
    if (!list?.length) return;
    releases.hidden = false;
    releases.append(el("h2", {}, link(to.releases(p.owner, p.repo), { text: "Releases" }), el("span", { className: "count", text: String(list.length) })),
      link(to.releases(p.owner, p.repo), { className: "about-line" }, icon("label", 15), el("span", { text: list[0].name || list[0].tag })));
  }).catch(() => {}); // an extra beside the files: left out if it cannot be read
  // a count still going shows what is kept and is asked for again
  const show = (a) => {
    languages.replaceChildren();
    contributors.replaceChildren();
    const all = (a?.languages ?? []).reduce((n, l) => n + l.bytes, 0);
    if (all) {
      // the five largest by name, the rest as one
      const top = a.languages.slice(0, 5).map((l) => [LANGUAGE_NAMES[l.name] ?? l.name, l.bytes]);
      const rest = all - top.reduce((n, [, b]) => n + b, 0);
      if (rest > 0) top.push(["Other", rest]);
      const part = (b) => `${(100 * b / all).toFixed(1)}%`;
      const bar = el("div", { className: "lang-bar", ariaHidden: "true" }, top.map(([, b], i) => {
        const s = el("span", { className: `lang-${i}` });
        s.style.width = part(b);
        return s;
      }));
      languages.hidden = false;
      languages.append(el("h2", { text: "Languages" }), bar,
        el("ul", { className: "lang-list" }, top.map(([name, b], i) => el("li", {}, el("span", { className: `dot lang-${i}` }), el("b", { text: name }), el("span", { text: part(b) })))));
    }
    if (a?.contributors?.length) {
      contributors.hidden = false;
      contributors.append(el("h2", {}, el("span", { text: "Contributors" }), el("span", { className: "count", text: String(a.contributors.length) })),
        ...a.contributors.slice(0, 10).map((c) => el("div", { className: "about-line" }, avatar(c.name, 24), el("span", { text: c.name }), el("span", { className: "note", text: plural(c.commits, "commit") }))),
        ...(host.web ? [] : [link(to.activity(p.owner, p.repo), { text: "Activity" })]),
        ...(a.cut ? [el("p", { className: "note", text: `Counted in the last ${a.commits.toLocaleString("en")} commits.` })] : []));
    }
  };
  host.data.about(p.owner, p.repo, ref).then(whileCounting(contributors, () => host.data.aboutNow(p.owner, p.repo, ref), show)).catch(() => {}); // an extra beside the files: left out if it cannot be read
  return el("aside", { className: "about-side", ariaLabel: "About" },
    el("section", {}, el("h2", { text: "About" }),
      el("p", { text: repo.description || "No description." }),
      repo.topics?.length ? el("div", { className: "topics" }, repo.topics.map((t) => link(to.search(t), { className: "glabel", text: t }))) : null,
      licence),
    releases, languages, contributors);
}

function emptyRepo(p, host, repo) {
  const address = host.web ? httpsOf(p, repo) : `commonty://${p.owner}/${p.repo}`;
  const lines = host.web ? [`git clone ${address}`] : [`git remote add origin ${address}`, `git push -u origin ${repo.defaultBranch || "main"}`];
  return el("div", { className: "card empty-repo" },
    el("b", { text: "Nothing here yet" }),
    host.web ? el("span", { text: "Its owner has not pushed to it yet." }) : el("span", { text: "Push to it from a repository on this computer:" }),
    host.web ? null : el("pre", { className: "push" }, el("code", { text: lines.join("\n") }), copyButton(lines.join("\n"), "Copy the commands")));
}

// where a README's links go: other files of the repository stay in these
// pages, the web's own addresses are links on the web and text in the app
function readmeLinks(p, host, ref, base) {
  return (url) => {
    const u = url.trim();
    if (/^(https?:\/\/|mailto:)/i.test(u)) return host.web ? u : null;
    if (/^[a-z][a-z0-9+.-]*:/i.test(u) || u.startsWith("//") || u.startsWith("#") || !u) return null;
    const [pathPart] = u.split(/[?#]/);
    let parts = (u.startsWith("/") ? [] : base.split("/").filter(Boolean));
    for (const s of pathPart.split("/")) {
      if (!s || s === ".") continue;
      if (s === "..") parts.pop(); else parts.push(s);
    }
    let target;
    try { target = parts.map(decodeURIComponent).join("/"); } catch { return null; }
    const href = pathPart.endsWith("/") || !target ? to.tree(p.owner, p.repo, p.ref, target) : to.blob(p.owner, p.repo, p.ref, target);
    return { make: (children) => link(href, {}, ...children) };
  };
}

// a README's pictures: the repository's own, where the host can show them;
// any other stays its words, so no page asks another site for anything
function readmeImages(p, host, ref, base) {
  if (!host.imageHref) return undefined;
  return (src, alt) => {
    const u = src.trim();
    if (!u || /^[a-z][a-z0-9+.-]*:/i.test(u) || u.startsWith("//")) return null;
    const parts = u.startsWith("/") ? [] : base.split("/").filter(Boolean);
    for (const s of u.split(/[?#]/)[0].split("/")) {
      if (!s || s === ".") continue;
      if (s === "..") parts.pop(); else parts.push(s);
    }
    let path;
    try { path = parts.map(decodeURIComponent).join("/"); } catch { return null; }
    return picture(host.imageHref(p.owner, p.repo, ref, path), alt);
  };
}

// a picture, or its words when it does not load
function picture(src, alt) {
  const img = el("img", { className: "pic", alt, loading: "lazy", onerror: () => img.replaceWith(alt), src });
  return img;
}

function readmeCard(p, host, ref, b) {
  const dir = b.path.includes("/") ? b.path.slice(0, b.path.lastIndexOf("/")) : "";
  const isMd = /\.(md|markdown)$/i.test(b.path) || !/\./.test(b.path.slice(b.path.lastIndexOf("/") + 1));
  const body = isMd ? el("div", { className: "md" }, markdown(b.text, { link: readmeLinks(p, host, ref, dir), image: readmeImages(p, host, ref, dir) })) : el("pre", { className: "plain", text: b.text });
  return el("div", { className: "card readme" },
    el("div", { className: "readme-head" }, icon("file", 16), el("span", { text: b.path.slice(b.path.lastIndexOf("/") + 1) })),
    el("div", { className: "readme-body" }, body));
}

function goToFile(p, host, ref) {
  const [find, input] = findField("Go to file", () => draw(), 220);
  const list = el("div", { className: "pitems" });
  const panel = el("div", { className: "pop files-pop", role: "listbox" }, list);
  panel.hidden = true;
  let all = null, shown = "";
  // while a large repository comes in, those known so far; asked again until all are
  const load = () => host.data.paths(p.owner, p.repo, ref).catch(() => all ?? []).then((paths) => {
    all = paths;
    if (!panel.hidden) draw();
    if (paths.more) setTimeout(() => { if (wrap.isConnected) load(); }, 1000);
  });
  let loading = false;
  const draw = () => {
    const q = input.value.trim().toLowerCase();
    panel.hidden = !q;
    if (!q) return;
    keepInView(panel);
    if (!all) {
      list.replaceChildren(el("span", { className: "none", text: "Loading…" }));
      if (!loading) { loading = true; load(); }
      return;
    }
    const hits = all.filter((x) => x.toLowerCase().includes(q)).slice(0, 12);
    // more of them that change nothing leave the row under the pointer alone
    const now = JSON.stringify([hits, !!all.more]);
    if (now === shown && list.isConnected && !list.querySelector(".none")) return;
    shown = now;
    list.replaceChildren(...hits.map((x) => link(to.blob(p.owner, p.repo, p.ref, x), { className: "item", role: "option" }, icon("file", 14), el("span", { className: "bn", text: x, title: x }))),
      ...(all.more && hits.length < 12 ? [el("span", { className: "none", text: "More files are loading…" })] : hits.length ? [] : [el("span", { className: "none", text: "No file matches" })]));
  };
  input.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { input.value = ""; draw(); }
    if (e.key === "Enter") panel.querySelector("a.item")?.click();
  });
  const wrap = el("div", { className: "pop-wrap" }, find, panel);
  document.addEventListener("pointerdown", function outside(e) {
    if (!wrap.isConnected) { document.removeEventListener("pointerdown", outside); return; }
    if (!wrap.contains(e.target)) panel.hidden = true;
  });
  return wrap;
}

const LANGS = { rs: "Rust", c: "C", h: "C", cc: "C++", cpp: "C++", hpp: "C++", nix: "Nix", yml: "YAML", yaml: "YAML", md: "Markdown", lean: "Lean",
  py: "Python", js: "JavaScript", mjs: "JavaScript", ts: "TypeScript", go: "Go", sh: "Shell", bash: "Shell", toml: "TOML", json: "JSON",
  html: "HTML", css: "CSS", rb: "Ruby", java: "Java", kt: "Kotlin", swift: "Swift", hs: "Haskell", lua: "Lua", sql: "SQL" };

function file(p, host, root) {
  root.classList.add("with-tree");
  repoPage(p, host, root, "code", (main, repo, ref) => {
    main.classList.add("file-main");
    const path = p.path;
    const parts = path.split("/");
    const opened = parts.slice(0, -1).map((_, i) => parts.slice(0, i + 1).join("/"));
    let allPaths = null;
    const tree = el("c-tree", {
      current: path, open: opened,
      href: (x) => to.blob(p.owner, p.repo, p.ref, x),
      load: (dir) => host.data.tree(p.owner, p.repo, ref, dir).then((t) => t.entries.map((e) => ({ name: e.name, path: e.path, dir: e.kind === "dir" }))),
      paths: { then: (ok, no) => (allPaths ??= host.data.paths(p.owner, p.repo, ref).then((all) => { if (all.more) allPaths = null; return all; })).then(ok, no) },
    });
    host.data.tree(p.owner, p.repo, ref, "").then((t) => { tree.items = t.entries.map((e) => ({ name: e.name, path: e.path, dir: e.kind === "dir" })); }).catch(() => {});
    const side = el("aside", { className: "tree-side" }, tree);
    const tools = el("div", { className: "tools" },
      branchPicker(p, host, repo, ref, (b) => to.blob(p.owner, p.repo, b, path)),
      crumbs(p, ref, path, true),
      host.screens?.blame ? linkBtn(to.blame(p.owner, p.repo, p.ref, path), "Blame", "person") : null,
      linkBtn(to.commits(p.owner, p.repo, p.ref, path), "History", "clock"));
    const bar = el("div", { className: "card last-card" }, el("div", { className: "last-bar" }, el("span", { className: "cmsg", text: "Loading…" })));
    const body = el("div", { className: "card" }, loading());
    const col = el("div", { className: "file-col" }, tools, bar, body);
    main.append(side, col);
    host.data.commits(p.owner, p.repo, ref, path, 1).then((l) => bar.replaceChildren(lastBar(p, l.commits?.[0]))).catch(() => bar.remove());
    host.data.blob(p.owner, p.repo, ref, path).then((b) => {
      const text = b.text !== null && b.text !== undefined && !b.binary;
      const plain = () => {
        if (!text) {
          const shown = host.imageHref && /\.(png|jpe?g|gif|webp|svg)$/i.test(path);
          return el("div", { className: "card opaque" }, shown ? picture(host.imageHref(p.owner, p.repo, ref, path), path.split("/").pop()) : icon("file", 34), el("span", { text: `${size(b.size)}, ${b.binary ? "not text" : "too big to show"}` }),
            host.rawHref ? el("a", { className: "gbtn", href: host.rawHref(p.owner, p.repo, ref, path), rel: "noreferrer", text: "Download" }) : null);
        }
        const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
        const view = el("c-code", { text: b.text, language: b.language ?? LANGS[ext] ?? "", raw: host.rawHref ? host.rawHref(p.owner, p.repo, ref, path) : undefined });
        return b.truncated ? el("div", {}, view, el("c-notice", { text: "Only the start of this file is shown." })) : view;
      };
      // a file with a viewer of its own (app/web/shared/preview), in a
      // repository of the member's own: the site's files are not read here
      body.replaceWith((p.owner === host.me?.() ? host.preview : null)?.({ id: b.id, name: path, size: b.size, text, plain, link: (at) => to.blob(p.owner, p.repo, ref, at), bytes: () => host.data.bytes(p.repo, b.commit ?? ref, path), shapes: () => host.data.bytes(p.repo, b.commit ?? ref, path, true) , beside: (at) => host.data.bytes(p.repo, b.commit ?? ref, at) }) ?? plain());
    }).catch((e) => body.replaceChildren(wrong(e)));
  });
}

function size(n) {
  const units = ["B", "KB", "MB", "GB"];
  let i = 0;
  n = n ?? 0;
  while (n >= 1000 && i < units.length - 1) { n /= 1000; i++; }
  return `${i ? n.toFixed(1) : n} ${units[i]}`;
}

function commits(p, host, root) {
  repoPage(p, host, root, "commits", (main, repo, ref) => {
    const [find, input] = findField("Search commits", () => draw(), 260);
    main.append(el("div", { className: "tools" },
      branchPicker(p, host, repo, ref, (b) => to.commits(p.owner, p.repo, b, p.path)),
      p.path ? el("span", { className: "history-of" }, "History for ", link(to.blob(p.owner, p.repo, p.ref, p.path), { className: "mono", text: p.path })) : null,
      el("span", { className: "grow" }), find));
    const list = el("div", { className: "groups" }, el("div", { className: "card" }, loading()));
    const more = el("div", { className: "more-row" });
    main.append(list, more);
    const all = [];
    let next = null;
    const draw = () => {
      const q = input.value.trim().toLowerCase();
      const shown = all.filter((c) => !q || `${c.summary} ${c.author?.name ?? ""} ${c.id}`.toLowerCase().includes(q));
      const groups = new Map();
      for (const c of shown) {
        const d = dayOf(c.committer?.time ?? c.author?.time);
        if (!groups.has(d)) groups.set(d, []);
        groups.get(d).push(c);
      }
      list.replaceChildren(...(shown.length ? [...groups].map(([d, cs]) => el("section", { className: "day" },
        el("h2", {}, icon("commit", 16), d),
        el("div", { className: "card" }, cs.map((c) => el("div", { className: "crow" },
          el("div", { className: "what" },
            link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary, title: c.summary }),
            el("span", { className: "by" }, avatar(c.author?.name ?? "?", 18), el("b", { text: c.author?.name ?? "" }), el("span", { text: ago(c.committer?.time ?? c.author?.time) }))),
          link(to.commit(p.owner, p.repo, c.id), { className: "id", text: short(c.id) }),
          copyButton(c.id, "Copy commit id"),
          link(to.tree(p.owner, p.repo, c.id, ""), { className: "sq", ariaLabel: `Browse files at ${short(c.id)}`, title: "Browse files" }, icon("code", 14)))))))
        : [el("div", { className: "card" }, nothing(all.length ? "No commit matches" : "No commits yet"))]));
      more.replaceChildren(next ? btn("Older commits", "", load, "more") : "");
    };
    const load = () => host.data.commits(p.owner, p.repo, ref, p.path, 30, next ?? undefined).then((l) => {
      all.push(...(l.commits ?? []));
      next = l.next ?? null;
      draw();
    }).catch((e) => list.replaceChildren(el("div", { className: "card" }, wrong(e))));
    load();
  });
}

function commit(p, host, root) {
  repoPage(p, host, root, "commits", (main) => {
    main.append(el("div", { className: "card" }, loading()));
    const checks = commitRuns(p, host);
    host.data.commit(p.owner, p.repo, p.id).then((d) => {
      const c = d.commit;
      const body = (c.message ?? "").split("\n").slice(1).join("\n").trim();
      const adds = d.files.reduce((n, f) => n + (f.additions ?? 0), 0);
      const dels = d.files.reduce((n, f) => n + (f.deletions ?? 0), 0);
      main.replaceChildren(
        el("div", { className: "card commit-card" },
          el("h1", {}, withNumbers(p, c.summary ?? "")),
          body ? el("pre", { className: "body" }, withNumbers(p, body)) : null,
          el("div", { className: "meta" }, avatar(c.author?.name ?? "?", 22), el("b", { text: c.author?.name ?? "" }),
            el("span", { className: "when", text: timeOf(c.author?.time) }),
            el("span", { className: "grow" }),
            el("span", { className: "word", text: "commit" }), el("span", { className: "id", text: short(c.id) }), copyButton(c.id, "Copy commit id"),
            linkBtn(to.tree(p.owner, p.repo, c.id, ""), "Browse files", "code"))),
        el("div", { className: "stats" }, el("b", { text: plural(d.files.length, "file changed", "files changed") }),
          el("span", { className: "adds", text: `+${adds}` }), el("span", { className: "dels", text: `−${dels}` })),
        checks,
        ...d.files.map((f) => {
          const plain = () => el("c-diff", { file: f }), at = (id, path, shapes) => () => host.data.bytes(p.repo, id, path, shapes);
          return (p.owner === host.me?.() ? host.changed : null)?.({ id: c.id, name: f.path, from: f.oldPath, text: !f.binary, plain,
            old: f.status === "added" || !c.parents?.[0] ? null : at(c.parents[0], f.oldPath ?? f.path), now: f.status === "deleted" ? null : at(c.id, f.path),
            shapes: { old: at(c.parents?.[0], f.oldPath ?? f.path, true), now: at(c.id, f.path, true) }, beside: (path, side) => at(side === "old" ? c.parents[0] : c.id, path)() }) ?? plain();
        }),
        ...(d.truncated ? [el("c-notice", { text: "More files changed than are shown here." })] : []));
    }).catch((e) => problem(e, main));
  });
}

// a run's workflow: its file as it was at the run's commit
function workflowName(p, run) {
  const props = { className: "wf mono", text: run.workflow, title: run.workflow };
  return run.commit && /\.ya?ml$/.test(run.workflow ?? "") ? link(to.blob(p.owner, p.repo, run.commit, run.workflow), props) : el("span", props);
}

// the runs of the commit being read, each with its workflow and the way to
// its outputs; nothing when it has none
function commitRuns(p, host) {
  const card = el("div", { className: "card rrows commit-runs", hidden: true });
  host.data.runs(p.owner, p.repo).then((all) => {
    const { going, latest, older } = standing(all, p.id);
    if (!going.length && !latest.length) return;
    card.hidden = false;
    const row = (run) => {
      const [word, tone] = run.live ? ["Running", "blue"] : CONCLUSION[run.conclusion] ?? [run.conclusion || "Unknown", "blue"];
      return el("div", { className: "rrow" }, el("span", { className: "head" }, el("c-badge", { text: word, tone }), el("b", { text: run.job }), workflowName(p, run),
        el("span", { className: "grow" }), link(to.actions(p.owner, p.repo), { text: "All runs" })));
    };
    card.replaceChildren(...[...going, ...latest].map(row), ...(older.length
      ? [el("details", { className: "older-runs" }, el("summary", { text: plural(older.length, "earlier attempt") }), ...older.map(row))] : []));
  }).catch(() => {}); // the runs are beside the commit: it reads whole without them
  return card;
}

function branches(p, host, root) {
  repoPage(p, host, root, "branches", (main, repo) => {
    const mine = !host.web && !host.readOnly && p.owner === host.me();
    const [find, input] = findField("Find a branch", () => draw(), 260);
    const form = el("form", { className: "card new-branch", hidden: true });
    const head = el("div", { className: "tools" }, el("h1", { text: "Branches" }), el("span", { className: "grow" }), find,
      mine ? btn("New branch", "plus", () => { form.hidden = !form.hidden; form.querySelector("input")?.focus(); }, "primary") : null);
    const list = el("div", { className: "card brows" }, loading());
    main.append(head, form, list);
    let all = [];
    let asking = null;
    const draw = () => {
      const q = input.value.trim().toLowerCase();
      const shown = all.filter((b) => b.name.toLowerCase().includes(q));
      list.replaceChildren(...(shown.length ? shown.map((b) => {
        const isDefault = b.name === repo.defaultBranch;
        const end = el("span", { className: "end" });
        if (mine && !isDefault) {
          if (asking === b.name) {
            end.append(el("span", { className: "ask", text: `Delete ${b.name}?` }),
              el("button", { type: "button", className: "gbtn", text: "Keep", onclick: () => { asking = null; draw(); } }),
              el("button", { type: "button", className: "gbtn danger", text: "Delete", onclick: async () => {
                try { await host.data.deleteBranch(p.repo, b.name); all = all.filter((x) => x !== b); host.toast(`Deleted ${b.name}`); }
                catch (e) { host.fail(e); }
                asking = null; draw();
              } }));
          } else {
            end.append(el("button", { type: "button", className: "del", ariaLabel: `Delete branch ${b.name}`, title: "Delete branch", onclick: () => { asking = b.name; draw(); } }, icon("trash", 16)));
          }
        }
        return el("div", { className: `brow${asking === b.name ? " asking" : ""}` },
          el("span", { className: "bname" }, link(to.tree(p.owner, p.repo, b.name, ""), { className: "mono", text: b.name }),
            isDefault ? el("c-badge", { text: "Default", tone: "blue" }) : null,
            b.conflictOf ? el("c-badge", { text: `Conflict with ${b.conflictOf}`, tone: "amber" }) : null),
          b.commit ? link(to.commit(p.owner, p.repo, b.commit.id), { className: "cmsg", text: b.commit.summary, title: b.commit.summary }) : el("span"),
          el("span", { className: "when", text: ago(b.commit?.committer?.time ?? b.commit?.author?.time) }),
          end);
      }) : [nothing(all.length ? "No branch matches" : "No branches yet")]));
    };
    if (mine) {
      const name = el("input", { ariaLabel: "Branch name", placeholder: "Branch name", autocomplete: "off", spellcheck: false });
      const from = el("c-select", { label: "From" });
      const said = el("span", { className: "said", role: "alert" });
      form.append(el("label", {}, el("span", { className: "label", text: "Name" }), name),
        from,
        el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Create branch" }),
          el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => { form.hidden = true; } })), said);
      form.onsubmit = async (e) => {
        e.preventDefault();
        const n = name.value.trim();
        if (!n) { said.textContent = "Give it a name"; return; }
        try {
          const b = await host.data.newBranch(p.repo, n, from.value);
          all.push(b);
          all.sort((a, z) => (a.name === repo.defaultBranch ? -1 : z.name === repo.defaultBranch ? 1 : a.name.localeCompare(z.name)));
          name.value = ""; said.textContent = ""; form.hidden = true;
          host.toast(`Created ${n}`);
          draw();
        } catch (err) { says(said, err); }
      };
      form.fillFrom = () => from.update({ options: all.map((b) => ({ value: b.name })), value: repo.defaultBranch });
    }
    host.data.branches(p.owner, p.repo).then((b) => {
      all = [...b].sort((a, z) => (a.name === repo.defaultBranch ? -1 : z.name === repo.defaultBranch ? 1 : (z.commit?.committer?.time ?? 0) - (a.commit?.committer?.time ?? 0)));
      form.fillFrom?.();
      draw();
    }).catch((e) => list.replaceChildren(wrong(e)));
  });
}

function tags(p, host, root) {
  repoPage(p, host, root, "tags", (main) => {
    const list = el("div", { className: "card" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { text: "Tags" })), list);
    host.data.tags(p.owner, p.repo).then((all) => {
      const at = (t, kind) => `/${enc(p.owner)}/${enc(p.repo)}/archive/${encPath(t)}.${kind}`;
      list.replaceChildren(...(all.length ? all.map((t) => el("div", { className: "brow tag" },
        el("span", { className: "bname" }, link(to.tree(p.owner, p.repo, t.name, ""), { className: "mono", text: t.name, title: t.name })),
        t.commit ? link(to.commit(p.owner, p.repo, t.commit.id), { className: "cmsg", text: t.commit.summary, title: t.commit.summary }) : el("span"),
        el("span", { className: "when", text: ago(t.commit?.committer?.time) }),
        el("span", { className: "end" }, !host.web ? null : ["zip", "tar.gz"].map((k) => el("a", { href: at(t.name, k), download: "", rel: "nofollow", text: k })))))
        : [nothing("No tags yet")]));
    }).catch((e) => problem(e, main));
  });
}

// A merged pull request's branch, to delete where the merge is read. Only
// while it stands at the revision that was merged (a later push is in no
// other place) and no open pull request goes into it or comes from it
function mergedBranch(p, host, t) {
  if (host.web || host.readOnly || p.owner !== host.me() || !t.merged || !t.head || t.headRepo) return null;
  const tip = (t.revisions ?? []).find((r) => r.n === t.merged.rev)?.head;
  const free = async () => {
    const [repo, all, open] = await Promise.all([host.data.repo(p.owner, p.repo), host.data.branches(p.owner, p.repo, true), host.data.issues(p.owner, p.repo, "pull", "open")]);
    return Boolean(tip) && t.head !== repo.defaultBranch && all.some((b) => b.name === t.head && b.commit?.id === tip)
      && !open.items.some((o) => o.base === t.head || (o.head === t.head && !o.headRepo));
  };
  const box = el("section", { className: "card tside", hidden: true });
  const gone = async () => {
    try {
      if (await free()) { await host.data.deleteBranch(p.repo, t.head); host.toast(`Deleted ${t.head}`); }
      else host.toast(`${t.head} was kept: it changed since the merge`);
      box.hidden = true;
    } catch (e) { host.fail(e); }
  };
  box.append(el("h2", { text: "Branch" }), el("span", { className: "mono", text: t.head }),
    el("c-button", { variant: "secondary", icon: "trash", label: "Delete branch",
      onclick: () => confirmPopup({ title: `Delete ${t.head}?`, text: `What is on it was merged into ${t.base}.`, yes: "Delete branch", onyes: gone }) }));
  free().then((yes) => { box.hidden = !yes; }).catch(() => {}); // the Branches page deletes it too
  return box;
}

// Two steps for anything that deletes: the button, then "Delete?" with Keep
function askDelete(label, what, act) {
  const end = el("span", { className: "end" });
  const idle = () => end.replaceChildren(el("button", { type: "button", className: "del", ariaLabel: `${label} ${what}`, title: label, onclick: asking }, icon("trash", 16)));
  const asking = () => end.replaceChildren(el("span", { className: "ask", text: `${label} ${what}?` }),
    el("button", { type: "button", className: "gbtn", text: "Keep", onclick: idle }),
    el("button", { type: "button", className: "gbtn danger", text: label, onclick: act }));
  idle();
  return end;
}

const CONCLUSION = { success: ["Passed", "green"], failure: ["Failed", "red"], cancelled: ["Cancelled", "grey"], skipped: ["Skipped", "grey"], neutral: ["Neutral", "grey"], timed_out: ["Timed out", "red"] };

// CI runs, newest first, each output read or saved; the member's own
// repository also lists its caches
function actions(p, host, root) {
  repoPage(p, host, root, "actions", (main) => {
    const mine = !host.web && !host.readOnly && p.owner === host.me();
    const list = el("div", { className: "card rrows" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { text: "Runs" })), list);
    main.insertBefore(approvals(p, host), list);
    let runs = [];
    const save = async (run, o) => {
      try { const r = await host.data.saveRun(p.repo, run.run, o.name); host.toast(`Saved to ${r.path}`); }
      catch (e) { host.fail(e); }
    };
    const draw = () => list.replaceChildren(...(runs.length ? runs.map((run) => {
      const commitLink = run.commit ? link(to.commit(p.owner, p.repo, run.commit), { className: "id", text: short(run.commit) }) : null;
      if (run.live) return liveRun(run, commitLink);
      const [word, tone] = CONCLUSION[run.conclusion] ?? [run.conclusion || "Unknown", "blue"];
      const took = run.finished > run.started ? `${Math.round((run.finished - run.started) / 60)} min` : "";
      const outs = (run.outputs ?? []).map((o) => fileOf(host, p, o, mine ? () => save(run, o) : null, { className: "out", text: `${o.name} · ${size(o.size)}` }));
      return el("div", { className: "rrow" },
        el("div", { className: "what" },
          el("span", { className: "head" }, el("c-badge", { text: word, tone }), el("b", { text: run.job }), workflowName(p, run)),
          el("span", { className: "by" }, commitLink,
            el("span", { text: ago(run.started) }), took ? el("span", { text: took }) : null),
          outs.length ? el("div", { className: "outs" }, ...outs) : null,
          ...(mine ? summaryOf(p, host, run) : [])),
        mine ? askDelete("Delete", "run", async () => {
          try { await host.data.deleteRun(p.repo, run.run); runs = runs.filter((x) => x !== run); host.toast("Run deleted"); draw(); }
          catch (e) { host.fail(e); }
        }) : null);
    }) : [nothing("No runs yet")]));
    const refresh = () => host.data.runs(p.owner, p.repo).then((r) => { runs = r; draw(); }).catch((e) => list.replaceChildren(wrong(e)));
    refresh();
    if (!mine) return;
    main.append(runCard(p, host, refresh));
    const caches = el("div", { className: "card rrows" }, loading());
    const head = el("div", { className: "tools" }, el("h1", { text: "Caches" }), el("span", { className: "grow" }));
    main.append(head, caches);
    let all = [];
    const drawCaches = () => {
      head.querySelector(".end")?.remove();
      if (all.length) head.append(askDelete("Delete", "every cache", async () => {
        try { await host.data.deleteCaches(p.repo); all = []; host.toast("Caches deleted"); drawCaches(); } catch (e) { host.fail(e); }
      }));
      caches.replaceChildren(...(all.length ? all.map((c) => el("div", { className: "rrow" },
        el("div", { className: "what" }, el("span", { className: "head" }, el("b", { className: "mono", text: c.key })),
          el("span", { className: "by" }, el("span", { className: "mono", text: c.scope.replace(/^refs\/(heads|tags)\//, "") }), el("span", { text: size(c.size) }), el("span", { text: ago(c.created) }))),
        askDelete("Delete", "cache", async () => {
          try { await host.data.deleteCaches(p.repo, c.key); all = all.filter((x) => x.key !== c.key); host.toast("Cache deleted"); drawCaches(); }
          catch (e) { host.fail(e); }
        }))) : [nothing("No caches")]));
    };
    host.data.caches(p.repo).then((c) => { all = c; drawCaches(); }).catch((e) => caches.replaceChildren(wrong(e)));
    pinnedActions(p, host, main);
  });
}

const SOURCE = { github: "GitHub copy", commonty: "Commonty", core: "Commonty core" };

// The actions the workflows use, each pinned to a commit; updates are looked
// for and taken one at a time, never by themselves
function pinnedActions(p, host, main) {
  const rows = el("div", { className: "card rrows" }, loading());
  const form = el("form", { className: "card new-branch", hidden: true });
  const look = btn("Look for updates", null, () => lookForUpdates());
  main.append(el("div", { className: "tools" }, el("h1", { text: "Actions" }), el("span", { className: "grow" }), look,
    btn("Pin an action", "plus", () => { form.hidden = !form.hidden; })), form, rows);
  let pins = [];
  let latest = {};
  const take = async (pin) => {
    try {
      const moved = await host.data.updateAction(p.repo, pin.uses, latest[pin.uses]);
      pins = pins.map((x) => (x.uses === moved.uses ? moved : x));
      delete latest[pin.uses];
      host.toast(`${pin.uses} updated`);
      draw();
    } catch (e) { host.fail(e); }
  };
  const draw = () => rows.replaceChildren(...(pins.length ? pins.map((pin) => {
    const [owner, name] = pin.at.split("/");
    return el("div", { className: "rrow" },
      el("div", { className: "what" },
        el("span", { className: "head" }, el("b", { className: "mono", text: pin.uses }), el("c-badge", { text: SOURCE[pin.source] ?? pin.source, tone: "grey" })),
        el("span", { className: "by" }, link(to.commit(owner, name, pin.commit), { className: "id", text: short(pin.commit) }),
          pin.source === "github" ? link(to.repo(owner, name), { className: "mono", text: pin.at }) : null)),
      latest[pin.uses] ? btn(`Update to ${short(latest[pin.uses])}`, null, () => take(pin), "primary") : null);
  }) : [nothing("No actions pinned yet")]));
  const lookForUpdates = async () => {
    look.disabled = true;
    try {
      const found = await host.data.actionUpdates(p.repo);
      latest = Object.fromEntries(found.map((u) => [u.uses, u.latest]));
      host.toast(found.length ? `${found.length} update${found.length === 1 ? "" : "s"}` : "Every action is up to date");
      draw();
    } catch (e) { host.fail(e); } finally { look.disabled = false; }
  };
  const uses = el("input", { ariaLabel: "Action", placeholder: "owner/repo@ref", autocomplete: "off", spellcheck: false, className: "mono" });
  const said = el("span", { className: "said", role: "alert" });
  form.append(el("label", {}, el("span", { className: "label", text: "Action" }), uses),
    el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Pin" }),
      el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => { form.hidden = true; } })), said);
  form.onsubmit = async (e) => {
    e.preventDefault();
    said.textContent = "";
    try {
      const pin = await host.data.addAction(p.repo, uses.value.trim());
      pins = [...pins.filter((x) => x.uses !== pin.uses), pin].sort((a, b) => a.uses.localeCompare(b.uses));
      form.hidden = true; uses.value = "";
      host.toast(`Pinned ${pin.uses}`);
      draw();
    } catch (err) { says(said, err); }
  };
  host.data.actions(p.repo).then((a) => { pins = a.pins; draw(); }).catch((e) => rows.replaceChildren(wrong(e)));
}

// Releases on tags: notes and files; the member's own repository makes one
// on a pushed tag (files go up with `commonty git release`)
function releases(p, host, root) {
  repoPage(p, host, root, "releases", (main) => {
    const mine = !host.web && !host.readOnly && p.owner === host.me();
    const form = el("form", { className: "card new-branch", hidden: true });
    main.append(el("div", { className: "tools" }, el("h1", { text: "Releases" }), el("span", { className: "grow" }),
      mine ? btn("New release", "plus", () => { form.hidden = !form.hidden; }, "primary") : null), form);
    const list = el("div", { className: "rels" }, el("div", { className: "card" }, loading()));
    main.append(list);
    let all = [];
    const save = async (rel, a) => {
      try { const r = await host.data.saveRelease(p.repo, rel.tag, a.name); host.toast(`Saved to ${r.path}`); }
      catch (e) { host.fail(e); }
    };
    const draw = () => list.replaceChildren(...(all.length ? all.map((rel) => el("section", { className: "card rel" },
      el("div", { className: "rel-head" },
        el("h2", { text: rel.name || rel.tag }),
        link(to.tree(p.owner, p.repo, rel.tag, ""), { className: "mono tag", text: rel.tag }),
        rel.prerelease ? el("c-badge", { text: "Pre-release", tone: "amber" }) : null,
        el("span", { className: "grow" }),
        el("span", { className: "when", text: ago(rel.created) }),
        mine ? askDelete("Delete", "release", async () => {
          try { await host.data.deleteRelease(p.repo, rel.tag); all = all.filter((x) => x !== rel); host.toast(`Deleted ${rel.tag}`); draw(); }
          catch (e) { host.fail(e); }
        }) : null),
      rel.notes ? el("div", { className: "notes" }, markdown(rel.notes)) : null,
      (rel.assets ?? []).length ? el("div", { className: "assets" }, ...(rel.assets ?? []).map((a) => el("div", { className: "asset" },
        icon("file", 16),
        fileOf(host, p, a, mine ? () => save(rel, a) : null),
        el("span", { className: "grow" }), el("span", { className: "size", text: size(a.size) })))) : null))
      : [el("div", { className: "card" }, nothing("No releases yet"))]));
    if (mine) {
      const tag = el("c-select", { label: "Tag" });
      const title = el("input", { ariaLabel: "Release name", placeholder: "Name", autocomplete: "off" });
      const notes = el("textarea", { ariaLabel: "Notes", placeholder: "What changed (Markdown)", rows: 6 });
      const pre = el("input", { type: "checkbox" });
      const said = el("span", { className: "said", role: "alert" });
      form.append(tag,
        el("label", {}, el("span", { className: "label", text: "Name" }), title),
        el("label", {}, el("span", { className: "label", text: "Notes" }), notes),
        el("label", { className: "check" }, pre, el("span", { text: "Pre-release" })),
        el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Publish release" }),
          el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => { form.hidden = true; } })), said);
      host.data.tags(p.owner, p.repo).then((t) => {
        tag.options = t.length ? t.map((x) => ({ value: x.name })) : [{ value: "", label: "Push a tag first" }];
      }).catch(() => {});
      form.onsubmit = async (e) => {
        e.preventDefault();
        if (!tag.value) { said.textContent = "Push a tag first"; return; }
        try {
          const r = await host.data.newRelease(p.repo, tag.value, title.value.trim(), notes.value, pre.checked);
          all = [r, ...all.filter((x) => x.tag !== r.tag)];
          form.hidden = true; said.textContent = ""; notes.value = ""; title.value = "";
          host.toast(`Published ${r.tag}`);
          draw();
        } catch (err) { says(said, err); }
      };
    }
    host.data.releases(p.owner, p.repo).then((r) => { all = r; draw(); }).catch((e) => list.replaceChildren(el("div", { className: "card" }, wrong(e))));
  });
}

// Packages: npm, PyPI, cargo and container registries in the repository,
// each package with its versions; published with `commonty git
// package-publish`, read by stock clients from the site when public
const KIND = { npm: "npm", pypi: "PyPI", cargo: "Cargo", oci: "Container" };
function installLine(origin, p, pkg, v) {
  const at = `${origin}/api/packages/${p.owner}/${p.repo}`;
  switch (pkg.kind) {
    case "npm": return `npm install ${pkg.name}@${v} --registry ${at}/npm/`;
    case "pypi": return `pip install --index-url ${at}/pypi/simple/ ${pkg.name}==${v}`;
    case "cargo": return `cargo add ${pkg.name}@${v} --registry ${p.owner}   # [registries.${p.owner}] index = "sparse+${at}/cargo/"`;
    default: return `docker pull ${new URL(origin).host}/${p.owner}/${p.repo}/${pkg.name}:${v}`;
  }
}
function packages(p, host, root) {
  repoPage(p, host, root, "packages", (main, repo) => {
    const mine = !host.web && !host.readOnly && p.owner === host.me();
    let origin = "";
    try { origin = new URL(httpsOf(p, repo)).origin; } catch { /* no site */ }
    main.append(el("div", { className: "tools" }, el("h1", { text: "Packages" })));
    const list = el("div", { className: "rels" }, el("div", { className: "card" }, loading()));
    main.append(list);
    let all = [];
    const save = async (v, f) => {
      try { const r = await host.data.savePackage(p.repo, v.kind, v.name, v.version, f.name); host.toast(`Saved to ${r.path}`); }
      catch (e) { host.fail(e); }
    };
    const draw = () => {
      const groups = new Map();
      for (const v of all) {
        const k = `${v.kind} ${v.name}`;
        if (!groups.has(k)) groups.set(k, { kind: v.kind, name: v.name, versions: [] });
        groups.get(k).versions.push(v);
      }
      list.replaceChildren(...(groups.size ? [...groups.values()].map((pkg) => el("section", { className: "card rel" },
        el("div", { className: "rel-head" },
          el("h2", { className: "mono", text: pkg.name }),
          el("c-badge", { text: KIND[pkg.kind] ?? pkg.kind }),
          el("span", { className: "grow" })),
        repo.public && origin ? el("code", { className: "install", text: installLine(origin, p, pkg, pkg.versions[0].version) }) : null,
        el("div", { className: "assets" }, ...pkg.versions.map((v) => el("div", { className: "asset version" },
          el("b", { className: "mono", text: v.version }),
          el("span", { className: "when", text: ago(v.published) }),
          el("span", { className: "files" }, ...(v.files ?? []).filter((f) => pkg.kind !== "oci").map((f) =>
            fileOf(host, p, f, mine ? () => save(v, f) : null))),
          el("span", { className: "grow" }),
          el("span", { className: "size", text: size((v.files ?? []).reduce((n, f) => n + f.size, 0)) }),
          mine ? askDelete("Delete", "version", async () => {
            try { await host.data.deletePackage(p.repo, v.kind, v.name, v.version); all = all.filter((x) => x !== v); host.toast(`Deleted ${v.name} ${v.version}`); draw(); }
            catch (e) { host.fail(e); }
          }) : null))))) : [el("div", { className: "card" }, nothing("No packages yet"))]));
    };
    host.data.packages(p.owner, p.repo).then((r) => { all = r; draw(); }).catch((e) => list.replaceChildren(el("div", { className: "card" }, wrong(e))));
  });
}

// The repository's own images (docs/design/images.md, the Git Images tab):
// every definition in .commonty/images at the branch shown, found by
// itself, used by the repository's own jobs as it is; Add to library is
// optional, for using one elsewhere
const OS_WORD = { nixos: "NixOS", ubuntu: "Ubuntu", windows: "Windows" };
const SEEN = { me: "Only me", organisation: "Organisation", public: "Public" };
function images(p, host, root) {
  repoPage(p, host, root, "images", (main, repo, ref) => {
    const list = el("div", { className: "rels" }, el("div", { className: "card" }, loading()));
    main.append(el("div", { className: "tools" }, el("h1", { text: "Images" }), el("span", { className: "grow" }),
      el("span", { className: "muted", text: `${ref} · .commonty/images` })), list);
    let found = null;
    const add = async (img, follow, visibility, btn) => {
      btn.disabled = true;
      try {
        await host.data.libraryAdd(p.repo, img.path, found.commit, follow ? ref : null, visibility);
        host.toast(`${img.name} is in your library`);
        load();
      } catch (e) { btn.disabled = false; host.fail(e); }
    };
    const update = async (e, btn) => {
      btn.disabled = true;
      try { await host.data.libraryUpdate(e.name, ref); host.toast(`${e.name} updated`); load(); }
      catch (x) { btn.disabled = false; host.fail(x); }
    };
    const adding = (img) => {
      const follow = el("input", { type: "checkbox", checked: true });
      const btn = el("button", { type: "button", className: "gbtn", text: "Add to library" });
      btn.onclick = () => add(img, follow.checked, "me", btn);
      return el("div", { className: "img-add" }, el("label", { className: "check" }, follow, `Follow ${ref}`), btn);
    };
    const draw = () => {
      const imgs = found?.images ?? [];
      const entries = found?.entries ?? [];
      if (!imgs.length) { list.replaceChildren(el("div", { className: "card" }, nothing("No images in .commonty/images"))); return; }
      list.replaceChildren(...imgs.map((img) => {
        if (img.error) {
          return el("section", { className: "card rel" }, el("div", { className: "rel-head" },
            el("h2", { className: "mono", text: img.path.split("/").pop() }), el("c-badge", { text: "Invalid", tone: "red" })),
          el("p", { className: "muted", text: img.error }));
        }
        const inLib = entries.filter((e) => e.source?.path === img.path);
        const builds = img.builds ?? [];
        return el("section", { className: "card rel" },
          el("div", { className: "rel-head" },
            el("h2", { className: "mono", text: img.name }),
            el("c-badge", { text: OS_WORD[img.os] ?? img.base }),
            ...img.uses.map((u) => el("c-badge", { text: u === "ci" ? "CI" : "Computers", tone: "grey" })),
            img.locked ? null : el("c-badge", { text: "Not locked", tone: "amber", title: "Each box fetches its own" }),
            el("span", { className: "grow" }),
            el("span", { className: "muted mono", text: img.path })),
          img.description ? el("p", { text: img.description }) : null,
          img.labels?.length ? el("p", { className: "muted" }, "runs-on: ", ...img.labels.map((l) => el("code", { text: l })), " or ", el("code", { text: `./${img.name}` })) : null,
          el("div", { className: "assets" }, ...(builds.length ? builds.map((b) => el("div", { className: "asset version" },
            el("b", { text: b.box }), el("span", { className: `state-word ${b.state}`, text: b.word ?? b.state }),
            b.stage ? el("span", { className: "muted", text: `stage ${b.stage} of ${b.stages}` }) : null,
            el("span", { className: "grow" }), b.reason ? el("span", { className: "muted", text: b.reason }) : null))
            : [el("div", { className: "asset" }, el("span", { className: "muted", text: "Not built on a box yet" }))])),
          inLib.length ? el("div", { className: "assets" }, ...inLib.map((e) => {
            const pinned = e.versions[0];
            const moved = pinned?.commit && pinned.commit !== found.commit;
            const btn = el("button", { type: "button", className: "gbtn", text: "Update" });
            btn.onclick = () => update(e, btn);
            return el("div", { className: "asset version" },
              el("b", { text: `In your library · v${pinned?.n ?? 1}` }),
              el("span", { className: "muted", text: `${SEEN[e.visibility]} · ${e.source.follow ? `following ${e.source.follow}` : `pinned ${pinned?.commit?.slice(0, 8) ?? ""}`}` }),
              el("span", { className: "grow" }),
              moved && img.version !== pinned.id ? el("c-badge", { text: `Newer commit on ${ref}`, tone: "amber" }) : null,
              moved && img.version !== pinned.id ? btn : null);
          })) : adding(img));
      }));
    };
    const load = () => host.data.images(p.repo, ref).then((r) => { found = r; draw(); })
      .catch((e) => list.replaceChildren(el("div", { className: "card" }, wrong(e))));
    load();
  });
}

// what is also said outside the app, each with its switch (app/git/src/tell.rs)
const POPS = [["mentions", "Mentions of you"], ["issues", "Issues"], ["pulls", "Pull requests"], ["releases", "Releases"], ["pushes", "Pushes"], ["runs", "Failed runs"], ["stars", "Stars"]];
// the account's Git settings: its keys first
const ACCOUNT = [["keys", "Keys"], ["notifications", "Notifications"]];

function keys(p, host, root) {
  const main = el("main", { className: "git-page settings-main" });
  root.append(main);
  main.append(sideNav(ACCOUNT, p.section, to.account));
  if (p.section === "keys") keysPage(host, main);
  else main.append(el("div", { className: "settings-page" }, el("h1", { text: "Notifications" }), host.popUps?.(POPS) ?? null, heard(host)));
}

const sideNav = (sections, on, at) => el("nav", { className: "settings-side", ariaLabel: "Settings" }, sections.map(([key, label]) =>
  link(at(key), { text: label, className: key === "danger" ? "danger" : "", ariaCurrent: on === key ? "page" : null })));

// what is heard from a repository, saved as it is chosen
function hearing(title, host, owner, name) {
  const pick = el("c-select", { label: `Hear of ${name}`, bare: true, size: "small", disabled: true, options: HEARD });
  const which = el("div", { className: "which", hidden: true });
  let kept = "";
  const show = (word) => {
    pick.value = levelOf(word);
    which.hidden = levelOf(word) !== "custom";
    which.replaceChildren(...(which.hidden ? [] : [kindsOf(word, keep)]));
  };
  const { row, save } = setting(title, pick, () => show(kept));
  function keep(word) { save(async () => { await host.data.watch(owner, name, word); kept = word; }); }
  row.append(which);
  pick.addEventListener("change", () => { const word = pick.value; show(word); keep(word); });
  host.data.watch(owner, name).then((w) => { kept = w.level; pick.update({ disabled: false }); show(kept); }).catch((e) => says(row.querySelector(".said"), e));
  return row;
}

// the account's repositories, each with what is heard of it
function heard(host) {
  const card = el("div", { className: "card" }, loading());
  host.data.mine().then((all) => {
    const names = all.map((r) => r.name).sort((a, b) => a.localeCompare(b));
    card.replaceChildren(...(names.length ? names.map((n) => hearing(link(to.repo(host.me(), n), { text: n }), host, host.me(), n)) : [nothing("No repositories yet")]));
  }).catch((e) => card.replaceChildren(wrong(e)));
  return card;
}

// a repository's settings: a section each, listed beside it. A change is
// saved where it is made, and says so there
const SECTIONS = [["general", "General"], ["access", "Access"], ["rules", "Branch and tag rules"], ["actions", "Actions"], ["keys", "Deploy keys"], ["notifications", "Notifications"], ["danger", "Danger zone"]];

// one setting: what it is, what saves it, and "Saved" beside it for a while
// A setting on its own row, saved where it is changed. Saves go one after
// another and only the newest waiting one is sent, so the last change wins.
// After a failure `refused` puts back what the repository still has; without
// it the typed text stays, marked as not saved
function setting(title, control, refused) {
  const saved = el("span", { className: "saved", role: "status" });
  const said = el("span", { className: "said", role: "alert" });
  const row = el("div", { className: "setting" }, el("h3", {}, title), saved, control, said);
  let timer = 0, newest = 0, last = Promise.resolve();
  const mark = (text) => { clearTimeout(timer); saved.textContent = text; saved.classList.toggle("unsaved", text === "Not saved"); };
  const save = (change) => {
    const mine = ++newest;
    said.textContent = "";
    mark("");
    last = last.then(async () => {
      if (mine !== newest) return;
      try {
        await change();
        if (mine !== newest) return;
        mark("Saved");
        timer = setTimeout(() => mark(""), 3000);
      } catch (e) {
        if (mine !== newest) return;
        if (refused) refused(); else mark("Not saved");
        says(said, e);
      }
    });
    return last;
  };
  return { row, save };
}

const TOPIC = /^[a-z0-9-]+$/;

// A move that stopped as some comments cannot be read now (talk.rs, WITHOUT):
// whether to go on without them is the owner's to say. True when asked
const askWithout = (e, yes, onyes) => {
  if (!String(e?.message ?? e).includes("or go on without what is missing")) return false;
  confirmPopup({ title: "Some comments cannot be read now", yes, onyes,
    text: "A box does not answer, or a comment it lists is on none of them. Try again when every box is back, and nothing is lost. If you go on now, comments that are missing are gone for good." });
  return true;
};

function general(p, host, repo, root) {
  const name = el("c-field", { label: "Repository name", bare: true, value: repo.name });
  const rename = el("c-button", { variant: "secondary", label: "Rename" });
  const named = setting("Name", el("span", { className: "with" }, name, rename));
  rename.onclick = () => {
    const n = name.value.trim();
    if (n === repo.name || rename.disabled) return;
    rename.disabled = true;
    named.save(async () => {
      const bad = nameProblem(n);
      if (bad) throw bad;
      const go = async (without) => {
        await host.data.rename(p.repo, n, without);
        host.toast(`Renamed to ${n}`);
        host.go(to.settings(p.owner, n));
      };
      try { await go(false); } catch (e) {
        askWithout(e, "Rename without them", () => go(true).catch((e2) => { host.fail(e2); throw e2; }));
        throw e;
      }
    }).finally(() => { rename.disabled = false; });
  };
  const about = el("c-field", { label: "Description", bare: true, value: repo.description ?? "", maxlength: 350 });
  const described = setting("Description", about);
  about.onchange = () => {
    const text = about.value.trim();
    described.save(async () => {
      await host.data.describe(p.repo, { description: text });
      root.querySelector("c-repohead")?.update({ about: text });
    });
  };
  const topics = el("c-field", { label: "Topics", bare: true, value: (repo.topics ?? []).join(", "), placeholder: "garden, sensors" });
  const tagged = setting("Topics", topics);
  topics.onchange = () => tagged.save(async () => {
    const list = [...new Set(topics.value.toLowerCase().split(/[,\s]+/).filter(Boolean))];
    if (list.length > 20 || !list.every((t) => TOPIC.test(t))) throw "At most 20 topics, of letters, digits and -";
    await host.data.describe(p.repo, { topics: list });
    topics.value = list.join(", ");
  });
  const branch = el("c-select", { label: "Default branch", bare: true, size: "small", value: repo.defaultBranch,
    options: [{ value: repo.defaultBranch, label: repo.defaultBranch }] });
  let kept = repo.defaultBranch;
  const based = setting("Default branch", branch, () => { branch.value = kept; });
  branch.addEventListener("change", () => {
    const name = branch.value;
    based.save(async () => {
      await host.data.describe(p.repo, { defaultBranch: name });
      kept = name;
    });
  });
  host.data.branches(p.owner, p.repo, true).then((all) => {
    if (all.length) branch.update({ options: all.map((b) => ({ value: b.name, label: b.name })), value: branch.value });
  }).catch(() => {}); // the list then holds the one branch it has
  return [el("div", { className: "card" }, named.row, described.row, tagged.row, based.row)];
}

function access(p, host, repo) {
  const full = `${p.owner}/${p.repo}`;
  const change = async (open, without = false) => {
    flip.disabled = true;
    try {
      const r = await host.data.setPublic(p.repo, open, without);
      host.toast(r.public ? "Now public" : "Now private. Copies already fetched stay where they are.");
      host.go(to.settings(p.owner, p.repo, "access"));
    } catch (e) {
      flip.disabled = false;
      if (without || !askWithout(e, "Make private without them", () => change(open, true))) host.fail(e);
    }
  };
  const flip = el("c-button", { variant: "secondary", icon: repo.public ? "lock" : "globe", label: repo.public ? "Make private" : "Make public",
    onclick: () => (repo.public ? change(false) : confirmPopup({ title: `Make ${full} public?`, yes: "Make public", onyes: () => change(true),
      text: `The whole history of ${full} becomes public, with its releases, packages, large files, build caches and check results: anyone can read and fetch them, and what was fetched cannot be taken back. Earlier CI runs stay private. Issues and pull requests written so far are not carried over: they are hidden while it is public.` })) });
  return [el("div", { className: "card" }, el("div", { className: "setting" }, el("h3", { text: "Who can see it" }), vis(repo.public), flip))];
}

function danger(p, host, repo) {
  const full = `${p.owner}/${p.repo}`;
  const typed = el("c-field", { label: "Type the repository name", bare: true });
  const gone = el("c-button", { variant: "danger", label: repo.public ? "Delete forever" : "Delete", disabled: true, onclick: async () => {
    if (typed.value.trim() !== full) return;
    gone.disabled = true;
    try {
      const r = await host.data.remove(p.repo);
      const left = [r?.waiting && `${r.waiting} of ${r.boxes} boxes have not answered yet: each removes it when it does.`,
        r?.finished === false && "Removing it is not finished: it goes on at your next look."].filter(Boolean).join(" ");
      host.toast(left ? `${full} is no longer listed. ${left}` : `Deleted ${full}`);
      host.go(to.home());
    }
    catch (e) { host.fail(e); gone.disabled = false; }
  } });
  typed.addEventListener("input", () => { gone.disabled = typed.value.trim() !== full; });
  const confirm = el("div", { className: "confirm", hidden: true },
    el("label", {}, el("span", { className: "label", text: repo.public ? `Type ${full} to delete it and all its history` : `Type ${full} to delete it` }), typed),
    repo.public ? "" : el("p", { className: "note", text: "It leaves the list and can no longer be opened. Its earlier versions stay on your boxes, encrypted." }),
    el("div", { className: "buttons" }, gone, el("c-button", { variant: "secondary", label: "Keep it", onclick: () => { confirm.hidden = true; ask.hidden = false; typed.value = ""; gone.disabled = true; } })));
  const ask = el("c-button", { variant: "danger", icon: "trash", label: "Delete", onclick: () => { confirm.hidden = false; ask.hidden = true; typed.focus(); } });
  return [el("section", { className: "card set danger-zone" }, el("div", { className: "grow-row" }, el("h2", { text: "Delete this repository" }), ask), confirm)];
}

function settings(p, host, root) {
  if (p.owner !== host.me()) { problem("Not found", root); return; }
  const sections = SECTIONS.filter(([key]) => !host.org || ["general", "notifications", "danger"].includes(key));
  const section = sections.some(([key]) => key === p.section) ? p.section : "general";
  repoPage(p, host, root, "settings", (main, repo) => {
    main.classList.add("settings-main");
    const bodies = {
      general: () => general(p, host, repo, root),
      access: () => access(p, host, repo),
      rules: () => [rulesPage(host, p.repo)],
      actions: () => ciSettings(p, host),
      keys: () => [deployKeys(host, p.repo, to.keys())],
      notifications: () => [el("div", { className: "card" }, hearing("What you hear of", host, p.owner, p.repo))],
      danger: () => danger(p, host, repo),
    };
    main.append(
      sideNav(sections, section, (key) => to.settings(p.owner, p.repo, key)),
      el("div", { className: "settings-page" }, el("h1", { text: sections.find(([key]) => key === section)[1] }), bodies[section]()));
  });
}

// ---- issues and pull requests (docs/design/git.md, Collaboration)

const STATE = { open: ["Open", "green"], closed: ["Closed", "grey"], merged: ["Merged", "blue"] };
const VERDICT = { approve: ["Approved", "green"], changes: ["Changes requested", "red"], comment: ["Commented", "grey"] };

function stateIcon(t) {
  return el("span", { className: `st st-${t.state}` }, icon(t.kind === "pull" ? (t.state === "merged" ? "merge" : "pull") : "issue", 18));
}

// another member's repository whose owner this app could not check against
// the names log: shown, never written to
const unverified = () => el("c-badge", { className: "unverified", text: "Owner not verified", tone: "amber", icon: "warn" });

function labelChips(labels, remove) {
  return labels.map((l) => el("span", { className: "glabel" }, el("span", { text: l }),
    remove ? el("button", { type: "button", className: "x", ariaLabel: `Remove label ${l}`, title: "Remove", onclick: () => remove(l) }, icon("x", 12)) : null));
}

// a repository's issues or pull requests, open or closed, newest first
function threads(p, host, root) {
  const pull = p.kind === "pull";
  repoPage(p, host, root, pull ? "pulls" : "issues", (main) => {
    const [find, input] = findField(pull ? "Find a pull request" : "Find an issue", () => draw(), 260);
    const canNew = pull ? !host.readOnly : true;
    const states = el("nav", { className: "states" });
    const newOne = canNew ? linkBtn(pull ? to.newPull(p.owner, p.repo) : to.newIssue(p.owner, p.repo), pull ? "New pull request" : "New issue", "plus", "primary") : null;
    const tools = el("div", { className: "tools" }, states, el("span", { className: "grow" }), find, newOne);
    main.append(tools);
    const list = el("div", { className: "card trows" }, loading());
    const more = el("div", { className: "more-row" });
    main.append(list, more);
    let got = { open: 0, closed: 0, items: [] };
    const draw = () => {
      const at = (state) => (pull ? to.pulls : to.issues)(p.owner, p.repo, state);
      states.replaceChildren(
        link(at("open"), { className: "state", ariaCurrent: p.state === "open" ? "page" : null }, icon(pull ? "pull" : "issue", 16), el("span", { text: `${got.open.toLocaleString("en-US")} Open` })),
        link(at("closed"), { className: "state", ariaCurrent: p.state === "closed" ? "page" : null }, icon("check", 16), el("span", { text: `${got.closed.toLocaleString("en-US")} Closed` })));
      const q = input.value.trim().toLowerCase();
      const shown = got.items.filter((t) => !q || `#${t.number} ${t.title} ${t.author} ${t.labels.join(" ")}`.toLowerCase().includes(q));
      list.replaceChildren(...(shown.length ? shown.map((t) => el("div", { className: "trow" },
        stateIcon(t),
        el("div", { className: "what" },
          el("span", { className: "head" },
            link((pull ? to.pull : to.issue)(p.owner, p.repo, t.number), { className: "ttitle", text: t.title }),
            t.draft ? el("c-badge", { text: "Draft", tone: "grey" }) : null,
            ...labelChips(t.labels)),
          el("span", { className: "by" }, el("span", {}, `#${t.number} opened ${ago(t.created)} by `, person(t.author)),
            pull && t.head ? el("span", { className: "mono", text: `${t.head} → ${t.base}` }) : null)),
        t.comments ? el("span", { className: "ncomments", title: plural(t.comments, "comment") }, icon("reply", 14), el("span", { text: String(t.comments) })) : el("span")))
        : [nothing(q ? "Nothing matches" : p.state === "open" ? (pull ? "No open pull requests" : "No open issues") : (pull ? "No closed pull requests" : "No closed issues"))]));
    };
    host.data.issues(p.owner, p.repo, p.kind, p.state).then((r) => {
      got = r;
      if (r.canOpen === false) newOne?.remove();
      if (r.verified === false) { newOne?.remove(); tools.append(unverified()); }
      draw();
      // the site answers a page at a time
      const next = (page) => more.replaceChildren(page <= (r.pages ?? 1) ? btn("Older", "", () => host.data.issues(p.owner, p.repo, p.kind, p.state, page).then((m) => {
        got = { ...got, items: [...got.items, ...m.items] };
        draw();
        next(page + 1);
      }).catch(host.fail), "more") : "");
      next(2);
    }).catch((e) => list.replaceChildren(wrong(e)));
  });
}

function newIssue(p, host, root) {
  repoPage(p, host, root, "issues", (main) => {
    const title = el("input", { id: "issue-title", ariaLabel: "Title", placeholder: "Title", autocomplete: "off", maxLength: 256 });
    const body = el("textarea", { id: "issue-body", ariaLabel: "Description", placeholder: "Description (Markdown)", rows: 10 });
    const said = el("span", { className: "said", role: "alert" });
    const go = el("button", { type: "submit", className: "gbtn primary big", text: "Open issue" });
    main.append(el("form", { className: "card talk-form", onsubmit: async (e) => {
      e.preventDefault();
      if (!title.value.trim()) { said.textContent = "Give it a title"; title.focus(); return; }
      go.disabled = true;
      try {
        const r = await host.data.newIssue(p.owner, p.repo, title.value.trim(), body.value);
        host.go(to.issue(p.owner, p.repo, r.number));
      } catch (err) { says(said, err); go.disabled = false; }
    } }, el("h1", { text: "New issue" }), title, body, said,
      el("div", { className: "buttons" }, go, linkBtn(to.issues(p.owner, p.repo), "Cancel", "", "big"))));
    title.focus();
  });
}

// a pull request to someone else's repository starts in one's own fork of it
function fromFork(p, host, root) {
  repoPage(p, host, root, "pulls", (main, repo) => {
    const forks = el("div", { className: "talk-form" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { text: "New pull request" }), el("span", { className: "grow" }), linkBtn(to.pulls(p.owner, p.repo), "Cancel", "")),
      el("section", { className: "card talk-form" }, forks));
    host.data.mine().then((all) => {
      const its = all.filter((r) => r.forkOf?.toLowerCase() === `${p.owner}/${p.repo}`.toLowerCase());
      forks.replaceChildren(...(its.length
        ? [el("p", { text: "Open it from your fork:" }), ...its.map((r) => link(to.newPull(r.owner, r.name), { className: "about-line" }, icon("fork", 16), el("span", { text: `${r.owner}/${r.name}` })))]
        : [el("p", { text: `Fork ${p.owner}/${repo.name}, push a branch to your fork, and open it from there.` }), forkBox(p, host, repo) ?? ""]));
    }).catch((e) => forks.replaceChildren(wrong(e)));
  });
}

function newPull(p, host, root) {
  if (p.owner !== host.me()) { fromFork(p, host, root); return; }
  repoPage(p, host, root, "pulls", (main, repo) => {
    const base = el("c-select", { id: "pull-base", label: "Into" });
    const head = el("c-select", { id: "pull-head", label: "From" });
    const title = el("input", { id: "pull-title", ariaLabel: "Title", placeholder: "Title", autocomplete: "off", maxLength: 256 });
    const body = el("textarea", { id: "pull-body", ariaLabel: "Description", placeholder: "Description (Markdown)", rows: 10 });
    const draft = el("input", { type: "checkbox" });
    const said = el("span", { className: "said", role: "alert" });
    const go = el("button", { type: "submit", className: "gbtn primary big", text: "Open pull request" });
    // a fork's pull request goes into its original by default (git.md, Forks)
    const [fo, fr] = (repo.forkOf ?? "").split("/");
    const target = repo.forkOf ? el("c-select", { id: "pull-target", label: "Repository", value: "original",
      options: [{ value: "original", label: repo.forkOf }, { value: "here", label: `${p.owner}/${repo.name}` }] }) : null;
    const intoOriginal = () => target?.value === "original";
    let named = false;
    title.addEventListener("input", () => { named = true; });
    const fill = () => { if (!named && head.value) title.value = head.value.replace(/[-_/]+/g, " ").replace(/^./, (c) => c.toUpperCase()); };
    head.addEventListener("change", fill);
    main.append(el("form", { className: "card talk-form", onsubmit: async (e) => {
      e.preventDefault();
      if (!intoOriginal() && base.value === head.value) { said.textContent = "Pick two different branches"; return; }
      if (!title.value.trim()) { said.textContent = "Give it a title"; title.focus(); return; }
      go.disabled = true;
      try {
        if (intoOriginal()) {
          const r = await host.data.newForkPull(p.repo, title.value.trim(), body.value, base.value, head.value, draft.checked);
          host.go(to.pull(r.owner, r.repo, r.number));
        } else {
          const r = await host.data.newPull(p.repo, title.value.trim(), body.value, base.value, head.value, draft.checked);
          host.go(to.pull(p.owner, p.repo, r.number));
        }
      } catch (err) { says(said, err); go.disabled = false; }
    } }, el("h1", { text: "New pull request" }),
      el("div", { className: "compare" }, icon("pull", 16),
        target, base, el("span", { className: "arrow", text: "←" }), head),
      title, body,
      el("label", { className: "check" }, draft, el("span", { text: "Draft" })),
      said,
      el("div", { className: "buttons" }, go, linkBtn(to.pulls(p.owner, p.repo), "Cancel", "", "big"))));
    // the branches to merge into: this repository's, or the original's
    const bases = () => (intoOriginal() ? host.data.branches(fo, fr, true) : host.data.branches(p.owner, p.repo, true)).then((bs) => {
      const names = bs.map((b) => b.name);
      const into = names.includes(repo.defaultBranch) ? repo.defaultBranch : names[0];
      base.update({ options: names.map((n) => ({ value: n })), value: into });
    }).catch((e) => { says(said, e); });
    target?.addEventListener("change", bases);
    Promise.all([host.data.branches(p.owner, p.repo, true), bases()]).then(([bs]) => {
      const names = bs.map((b) => b.name);
      const from = p.head && names.includes(p.head) ? p.head : names.find((n) => n !== repo.defaultBranch) ?? repo.defaultBranch;
      head.update({ options: names.map((n) => ({ value: n })), value: from });
      fill();
    }).catch((e) => { says(said, e); });
  });
}

// One issue or pull request: its conversation in order, and for a pull
// request its revisions, reviews, checks, stack and what merging needs
function thread(p, host, root) {
  const pull = p.kind === "pull";
  repoPage(p, host, root, pull ? "pulls" : "issues", (main) => {
    main.classList.add("thread-main");
    main.append(el("div", { className: "card" }, loading()));
    const load = () => host.data.issue(p.owner, p.repo, p.number).then((t) => {
      if ((t.kind === "pull") !== pull) { (host.redirect ?? host.go)((t.kind === "pull" ? to.pull : to.issue)(p.owner, p.repo, p.number)); return; }
      draw(t);
    }).catch((e) => problem(e, main));
    const act = async (what, done) => {
      try { await what(); if (done) host.toast(done); await load(); }
      catch (e) { host.fail(e); }
    };
    const set = (field, value, key, done) => act(() => host.data.setIssue(p.owner, p.repo, p.number, field, value, key), done);

    // the site shows the changes under the conversation (site/public.js)
    const tabbed = pull && !host.threadBelow;
    let change = null;
    const bell = threadWatch(p, host);
    const tabs = (t) => el("c-tabs", { active: p.files ? "files" : "talk", tabs: [
      { key: "talk", label: "Conversation", href: to.pull(p.owner, p.repo, p.number) },
      ...((t.revisions ?? []).length ? [{ key: "files", label: "Files", href: to.pullFiles(p.owner, p.repo, p.number) }] : [])] });

    const draw = (t) => {
      const me = (host.person ?? host.me)();
      const canTalk = t.verified !== false && t.canTalk !== false && (!t.locked || t.canManage);
      const canEdit = t.canTalk !== false && (t.mine || t.canManage);
      const [word, tone] = STATE[t.state] ?? STATE.open;

      const heading = el("h1", {}, el("span", { className: "ttl", text: t.title }), el("span", { className: "num", text: ` #${t.number}` }));
      const head = el("div", { className: "thead" }, heading, el("span", { className: "grow" }),
        canEdit ? btn("Edit", "", () => {
          const input = el("input", { className: "retitle", value: t.title, ariaLabel: "Title", maxLength: 256 });
          heading.replaceWith(el("form", { className: "retitle-form", onsubmit: (e) => { e.preventDefault(); if (input.value.trim() && input.value.trim() !== t.title) set("title", input.value.trim()); else draw(t); } },
            input, el("button", { type: "submit", className: "gbtn primary", text: "Save" }), el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => draw(t) })));
          input.focus();
        }, "edit-title") : null,
        pull || t.verified === false || t.canTalk === false ? null : linkBtn(to.newIssue(p.owner, p.repo), "New issue", "", ""));

      const status = el("div", { className: "tstatus" },
        el("c-badge", { text: word, tone }), t.draft ? el("c-badge", { text: "Draft", tone: "grey" }) : null,
        t.locked ? el("c-badge", { text: "Locked", tone: "amber", icon: "lock" }) : null,
        t.verified === false ? unverified() : null,
        el("span", {}, person(t.author), ` opened this ${ago(t.created)}`),
        pull && t.head ? el("span", { className: "branches" }, "· ",
          t.headRepo
            ? link(to.tree(t.headRepo.split("/")[0], t.headRepo.split("/")[1], t.head, ""), { className: "mono", text: `${t.headRepo}:${t.head}` })
            : link(to.tree(p.owner, p.repo, t.head, ""), { className: "mono", text: t.head }), " into ",
          link(to.tree(p.owner, p.repo, t.base, ""), { className: "mono", text: t.base })) : null,
        el("span", { className: "grow" }), bell);

      const labels = el("div", { className: "tlabels" }, ...labelChips(t.labels, t.canManage ? (l) => set("label", "off", l, `Removed ${l}`) : null));
      if (t.canManage) {
        const name = el("input", { className: "add-label", ariaLabel: "Add a label", placeholder: "Add a label", autocomplete: "off", maxLength: 50 });
        labels.append(el("form", { className: "label-form", onsubmit: (e) => { e.preventDefault(); const l = name.value.trim(); if (l && !t.labels.includes(l)) set("label", "on", l, `Added ${l}`); } }, name));
      }

      // the conversation: the description, comments, reviews, revisions and the merge, in time order
      const events = [{ time: t.created, card: comment({ id: null, author: t.author, time: t.created, text: t.body, edited: t.edited, hidden: 0 }, true) }];
      for (const c of t.comments ?? []) events.push({ time: c.time, card: comment(c, false) });
      for (const r of t.reviews ?? []) events.push({ time: r.time, card: review(r) });
      for (const r of t.revisions ?? []) {
        events.push({ time: r.time, card: el("div", { className: "tevent" }, icon("commit", 16),
          el("span", {}, person(r.by), r.n === 1 ? " opened revision 1 at " : ` pushed revision ${r.n}: `,
            link(to.commit(...(t.headRepo?.split("/") ?? [p.owner, p.repo]), r.head), { className: "mono id", text: short(r.head) })), el("span", { className: "when", text: ago(r.time) })) });
      }
      if (t.merged) {
        events.push({ time: t.merged.time, card: el("div", { className: "tevent merged" }, icon("merge", 16),
          el("span", {}, person(t.merged.by), " merged ", link(to.commit(p.owner, p.repo, t.merged.commit), { className: "mono id", text: short(t.merged.commit) }), ` into ${t.base}`),
          el("span", { className: "when", text: ago(t.merged.time) })) });
      }
      events.sort((a, b) => a.time - b.time);

      function comment(c, first) {
        const card = el("div", { className: `tcomment${first ? " first" : ""}` });
        const mine = first ? t.mine : Boolean(me) && c.author === me;
        const top = el("div", { className: "chead" }, avatar(c.author, 22), person(c.author),
          el("span", { className: "when", text: `${first ? "opened" : "commented"} ${ago(c.time)}` }),
          c.edited ? el("span", { className: "when", text: "· edited" }) : null,
          c.line?.path && !p.files ? (tabbed ? link(to.pullFiles(p.owner, p.repo, p.number, c.line.path), { className: "mono where", text: `${c.line.path}:${c.line.line} · revision ${c.line.rev}` }) : el("span", { className: "mono where", text: `${c.line.path}:${c.line.line} · revision ${c.line.rev}` })) : null,
          el("span", { className: "grow" }));
        if (c.hidden === 2) return el("div", { className: "tcomment gone" }, el("span", { text: `${c.author}'s comment was deleted` }));
        const text = el("div", { className: "cbody" }, c.text.trim() ? markdown(c.text) : el("span", { className: "none", text: "No description" }));
        if (c.hidden === 1) text.replaceChildren(el("span", { className: "none", text: "Hidden by the owner" }));
        if (mine && c.hidden !== 1) top.append(btn("Edit", "", () => {
          const area = el("textarea", { ariaLabel: "Edit", rows: 6, value: c.text });
          text.replaceChildren(el("form", { className: "edit-form", onsubmit: (e) => { e.preventDefault(); if (first) set("body", area.value); else set("edit", area.value, c.id); } },
            area, el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Save" }), el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => draw(t) }))));
          area.focus();
        }, "small"));
        if (!first && t.canManage && c.hidden === 0) {
          top.append(btn("Hide", "", () => set("hide", "", c.id, "Hidden"), "small"),
            ...(!mine && t.canDelete === false ? [] : [askDelete("Delete", "comment", () => set("delete", "", c.id, "Comment deleted"))]));
        }
        card.append(top, text);
        return card;
      }

      function review(r) {
        const [vw, vt] = VERDICT[r.verdict] ?? VERDICT.comment;
        return el("div", { className: "tcomment review" },
          el("div", { className: "chead" }, avatar(r.author, 22), person(r.author), el("c-badge", { text: vw, tone: vt }),
            el("span", { className: "when", text: `on revision ${r.rev} · ${ago(r.time)}` }),
            r.current ? null : el("c-badge", { text: "Outdated", tone: "grey" }),
            r.dismissed ? el("c-badge", { text: "Dismissed", tone: "grey" }) : null),
          r.text.trim() ? el("div", { className: "cbody" }, markdown(r.text)) : null);
      }

      if (p.files && tabbed) {
        const body = el("div", { className: "tfiles" }, loading());
        main.replaceChildren(head, status, labels, tabs(t), body);
        const show = (d) => {
          change = d;
          body.replaceChildren(pullFiles({ p, host, t, d, comment, act, at: (f) => to.pullFiles(p.owner, p.repo, p.number, f),
            bytes: (id, path, shapes) => () => host.data.bytes(p.repo, id, path, shapes) }));
        };
        const newest = t.revisions?.at(-1)?.head;
        if (change && change.head === newest) show(change);
        else host.data.pullDiff(p.owner, p.repo, p.number).then(show).catch((e) => body.replaceChildren(el("div", { className: "card" }, wrong(e))));
        return;
      }

      const side = [];
      if (pull) {
        if ((t.stack ?? []).length > 1) {
          side.push(el("section", { className: "card tside stack" }, el("h2", { text: "Stack" }),
            ...t.stack.slice().reverse().map((n) => n === t.number
              ? el("span", { className: "here", text: `#${n}` })
              : link(to.pull(p.owner, p.repo, n), { text: `#${n}` })),
            t.below ? el("span", { className: "note", text: `Merges after #${t.below}` }) : null));
        }
        const checks = t.checks ?? [];
        side.push(el("section", { className: "card tside checks" }, el("h2", { text: "Checks" }),
          ...(checks.length ? checks.map((k) => {
            const [cw, ct] = CONCLUSION[k.conclusion] ?? [k.conclusion ? String(k.conclusion) : "Running", "blue"];
            return el("div", { className: "check-row" }, el("c-badge", { text: cw, tone: ct }), el("b", { text: k.name }), el("span", { className: "mono wf", text: k.workflow }));
          }) : [el("span", { className: "note", text: "No checks on this revision" })])));
        if (t.merge && !host.readOnly) {
          const method = el("c-select", { label: "How to merge", bare: true, size: "small", options: [
            { value: "merge", label: "Merge commit" }, { value: "squash", label: "Squash and merge" }, { value: "rebase", label: "Rebase and merge" }] });
          const said = el("span", { className: "said", role: "alert" });
          const go = el("button", { type: "button", className: "gbtn primary", text: "Merge", disabled: !t.merge.ready || Boolean(t.below) || t.draft, onclick: async () => {
            go.disabled = true;
            try { await host.data.merge(p.repo, p.number, method.value); host.toast(`Merged #${p.number}`); await load(); }
            catch (e) { says(said, e); go.disabled = false; }
          } });
          side.push(el("section", { className: `card tside merge ${t.merge.ready ? "ready" : "blocked"}` },
            el("h2", { text: t.merge.ready ? "Ready to merge" : "Not ready to merge" }),
            ...(t.merge.why ?? []).map((w) => el("span", { className: "why", text: w })),
            t.below ? el("span", { className: "why", text: `#${t.below} below it merges first` }) : null,
            t.draft ? el("span", { className: "why", text: "A draft does not merge" }) : null,
            el("div", { className: "row" }, method, go), said));
        }
      }

      const branch = pull ? mergedBranch(p, host, t) : null;
      if (branch) side.push(branch);

      // what can be said and done next
      const ends = [];
      if (host.threadEnd) ends.push(...host.threadEnd(p, t));
      else if (t.state !== "merged" && t.verified !== false && t.canTalk !== false) {
        const area = el("textarea", { id: "comment-text", ariaLabel: "Comment", placeholder: canTalk ? "Leave a comment (Markdown)" : "This conversation is locked", rows: 5, disabled: !canTalk });
        const said = el("span", { className: "said", role: "alert" });
        const buttons = el("div", { className: "buttons" });
        if (canTalk) buttons.append(el("button", { type: "submit", className: "gbtn primary", text: "Comment" }));
        if (canEdit) {
          if (t.state === "open") {
            if (pull) buttons.append(btn("Close", "", () => set("state", "done", "", "Closed")));
            else buttons.append(btn("Close as done", "check", () => set("state", "done", "", "Closed")), btn("Close as not planned", "", () => set("state", "notPlanned", "", "Closed")));
          } else buttons.append(btn("Reopen", "", () => set("state", "open", "", "Reopened")));
          if (pull && t.state === "open" && t.mine) buttons.append(btn(t.draft ? "Ready for review" : "Mark as draft", "", () => set("draft", t.draft ? "off" : "on")));
        }
        if (t.canManage) buttons.append(btn(t.locked ? "Unlock" : "Lock", "lock", () => set("lock", t.locked ? "off" : "on", "", t.locked ? "Unlocked" : "Locked")));
        ends.push(el("form", { className: "card talk-box", onsubmit: (e) => {
          e.preventDefault();
          if (!area.value.trim()) { said.textContent = "Say something first"; return; }
          act(() => host.data.comment(p.owner, p.repo, p.number, area.value), "Commented");
        } }, avatar(me, 28), el("div", { className: "talk-col" }, area, said, buttons)));
      }
      if (!host.threadEnd && pull && t.state === "open" && !t.mine && t.verified !== false && t.canTalk !== false && (t.revisions ?? []).length) {
        const text = el("textarea", { ariaLabel: "Review", placeholder: "What you think (Markdown)", rows: 4 });
        let verdict = "comment";
        const choices = el("div", { className: "verdicts" }, ...[["approve", "Approve"], ["changes", "Request changes"], ["comment", "Comment"]].map(([v, label]) =>
          el("label", { className: "check" }, el("input", { type: "radio", name: "verdict", value: v, checked: v === verdict, onchange: () => { verdict = v; } }), el("span", { text: label }))));
        ends.push(el("form", { className: "card review-box", onsubmit: (e) => {
          e.preventDefault();
          act(() => host.data.review(p.owner, p.repo, p.number, verdict, text.value), "Review sent");
        } }, el("h2", { text: `Review revision ${t.revisions.length}` }), text, choices,
          el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Send review" }))));
      }

      if (host.threadSide) side.push(...host.threadSide(p, t));
      main.replaceChildren(head, status, labels, ...(tabbed ? [tabs(t)] : []),
        el("div", { className: `tbody${side.length ? " with-side" : ""}` },
          el("div", { className: "timeline" }, ...events.map((e) => e.card), ...ends),
          side.length ? el("div", { className: "tsides" }, ...side) : null), ...(host.threadBelow?.(p, t) ?? []));
    };
    load();
  });
}

// ---- where the data comes from

// a repository's card, kept a few seconds so moving between its tabs is
// instant; an empty repository's never (a push may come any moment), and
// anything that changes a repository forgets them all
const cards = new Map();
function cached(key, get) {
  const hit = cards.get(key);
  if (hit && Date.now() - hit.at < 20000) return hit.value;
  const value = get();
  cards.set(key, { at: Date.now(), value });
  value.then((r) => { if (!r?.branches) cards.delete(key); }, () => cards.delete(key));
  return value;
}
const changes = (p) => p.finally(() => cards.clear());

// Reads drawn from what was read before, at once, and read again behind
// them: a page switches instantly and is drawn again in place when an
// answer changed (docs/design/git.md, Pages)
function kept(onChange) {
  const all = new Map();
  let queued = false;
  const changed = () => {
    if (queued) return;
    queued = true;
    setTimeout(() => { queued = false; onChange?.(); }, 0);
  };
  const fetch = (key, get) => {
    const e = all.get(key) ?? { at: 0 };
    if (e.flight) return e.flight;
    all.set(key, e);
    e.stale = false;
    e.flight = get().then((v) => {
      const had = "value" in e;
      const same = had && JSON.stringify(e.value) === JSON.stringify(v);
      e.value = v;
      e.at = Date.now();
      e.flight = null;
      if (had && !same) changed();
      return v;
    }, (err) => {
      e.flight = null;
      if (!("value" in e)) all.delete(key);
      throw err;
    });
    return e.flight;
  };
  return {
    changed,
    // the kept answer at once (read again if older than `again` ms), or the
    // read. Read again only when the person opens a page with the window in
    // front, never when a page is drawn again for an answer that changed:
    // an answer that changes each time (a time in it) would read again and
    // again, a repository's talk from the site every few seconds
    // (2026-12-10); what was made stale is read again whenever it is drawn
    read(key, get, again = 3000) {
      const e = all.get(key);
      if (e && "value" in e) {
        if (e.stale || (!quiet() && Date.now() - e.at > again)) fetch(key, get).catch(() => {});
        return Promise.resolve(e.value);
      }
      return fetch(key, get);
    },
    // the same for what is opened to pick from (a popup, a form's choices),
    // which a page drawn again would close: an answer older than `again` is
    // read again and waited for
    readFresh(key, get, again = 3000) {
      const e = all.get(key);
      if (e && "value" in e && Date.now() - e.at <= again) return Promise.resolve(e.value);
      return fetch(key, get);
    },
    peek: (key) => all.get(key)?.value,
    put(key, value) { all.set(key, { value, at: Date.now() }); },
    drop(key) { all.delete(key); },
    clear() { all.clear(); },
    // everything under a prefix read again the next time it is drawn
    stale(prefix = "") { for (const [k, e] of all) if (k.startsWith(prefix)) { e.at = 0; e.stale = true; } },
  };
}

// Another member's year: the days of their public repositories, the newest 20,
// four asked at a time. A repository whose boxes do not count days yet, or
// that cannot be read now, is among those not counted
const MOST_YEARS = 20;
async function theirDays(list, about) {
  const all = list.filter((r) => r.public).sort(byUpdated);
  const waiting = all.slice(0, MOST_YEARS);
  const repos = [];
  await Promise.all(Array.from({ length: 4 }, async () => {
    for (let r = waiting.shift(); r; r = waiting.shift()) {
      const a = await about(r.name).catch(() => null); // the card counts it among those not counted
      if (a?.days) repos.push({ name: r.name, days: a.days });
    }
  }));
  repos.sort((a, b) => (a.name < b.name ? -1 : 1)); // not as the answers came
  return { repos, elsewhere: all.length - repos.length };
}

// The site: its own API, same origin
export function webData() {
  const get = async (path, query = {}) => {
    const r = await fetch(`/api/v1/${path}${qs(query)}`, { credentials: "omit", headers: { Accept: "application/json" } });
    let body = null;
    try { body = await r.json(); } catch { /* not JSON */ }
    if (!r.ok) throw new Error(body?.error ?? (r.status === 404 ? "Not found" : `The site answered ${r.status}`));
    return body;
  };
  return publicData(get);
}

// read through a GET of the API, wherever it is made
function publicData(get) {
  const R = (o, r) => `repos/${enc(o)}/${enc(r)}`;
  return {
    repo: (o, r) => cached(`${o}/${r}`, () => get(R(o, r))),
    branches: (o, r) => get(`${R(o, r)}/branches`),
    tree: (o, r, ref, path) => get(`${R(o, r)}/tree`, { ref, path }),
    blob: (o, r, ref, path) => get(`${R(o, r)}/blob`, { ref, path }),
    readme: (o, r, ref) => get(`${R(o, r)}/readme`, { ref }).catch((e) => (/not found/i.test(String(e)) ? null : Promise.reject(e))),
    commits: (o, r, ref, path, limit, after) => get(`${R(o, r)}/commits`, { ref, path, limit, after }),
    commit: (o, r, id) => get(`${R(o, r)}/commit/${enc(id)}`),
    last: (o, r, ref, path) => get(`${R(o, r)}/last`, { ref, path }),
    paths: (o, r, ref) => get(`${R(o, r)}/paths`, { ref }),
    // the site's API counts no languages or contributors
    about: async () => null,
    aboutNow: async () => null,
    tags: (o, r) => get(`${R(o, r)}/tags`),
    runs: (o, r) => get(`${R(o, r)}/runs`).then((x) => x.runs ?? []),
    releases: (o, r) => get(`${R(o, r)}/releases`).then((x) => x.releases ?? []),
    packages: (o, r) => get(`${R(o, r)}/packages`).then((x) => x.packages ?? []),
    home: () => get("home"),
    issues: (o, r, kind, state, page) => get(`${R(o, r)}/issues`, { kind, state, page }),
    issue: (o, r, number) => get(`${R(o, r)}/issues/${number}`),
    pullDiff: (o, r, number) => get(`${R(o, r)}/issues/${number}/diff`),
    blame: (o, r, ref, path) => get(`${R(o, r)}/blame`, { ref, path }),
    contributors: (o, r) => get(`${R(o, r)}/contributors`),
    userRepos: (o) => get(`users/${enc(o)}/repos`),
    recent: () => get("search/repos", { q: "" }).then(withFacets),
    userStars: (o) => get(`users/${enc(o)}/stars`),
    searchRepos: (q, page, sort) => get("search/repos", { q, page, sort }).then(withFacets),
    searchCode: (q, page) => get("search/code", { q, page }).then(withFacets),
  };
}

// counts by owner and language, from the hits when the answer has none
function withFacets(r) {
  if (r.facets) return r;
  const owners = {};
  const languages = {};
  for (const h of r.hits ?? []) {
    owners[h.owner] = (owners[h.owner] ?? 0) + 1;
    const l = h.language ?? LANGS[(h.path ?? "").slice((h.path ?? "").lastIndexOf(".") + 1).toLowerCase()];
    if (l) languages[l] = (languages[l] ?? 0) + 1;
  }
  return { ...r, facets: { owners, languages } };
}

// The app: the member's own repositories from the app's `git` command,
// private ones included; other members' public ones from the site, which
// the app reads for the page (the window talks to nothing else)
const LOOK_EVERY = 30 * 1000;
// set while a page is drawn again for an answer that changed; quiet too while
// the window is hidden
let redrawing = false;
const quiet = () => redrawing || document.hidden;
export function redrawn(draw) {
  redrawing = true;
  try { return draw(); } finally { redrawing = false; }
}

export function appData(call, me, onChange) {
  const k = kept(onChange);
  const at = (o, r, what, ...args) => `${o}/${r}\n${what}\n${JSON.stringify(args)}`;
  // a fresh look behind the kept card: the copy brought up to what the
  // device has, and a sync asked for behind it (`synced` when it brought
  // something), once in a while; when anything moved, every page of the
  // repository is read again behind what it shows
  const looked = new Map();
  // only when the person opens a page with the window in front, at most
  // every 30 seconds a repository: never when a page is drawn again for
  // an answer that changed, which would loop (2026-12-09: an idle window
  // read storage every few seconds)
  const mayLook = (key) => !quiet() && Date.now() - (looked.get(key) ?? 0) >= LOOK_EVERY;
  const freshLook = (o, r) => {
    if (o !== me() || !mayLook(r)) return;
    looked.set(r, Date.now());
    refresh(o, r);
  };
  const refresh = (o, r, moved = false) => call({ do: "refresh", repo: r }).then((card) => {
    const key = at(o, r, "repo");
    const before = k.peek(key);
    k.put(key, card);
    if (moved || JSON.stringify(before) !== JSON.stringify(card)) { k.stale(`${o}/${r}\n`); k.changed(); }
  }).catch(() => {});
  // a write: what it touched is read again
  const wrote = (p) => p.finally(() => { cards.clear(); k.stale(); });
  const pub = publicData((path, query = {}) => call({ do: "public", path, query: Object.fromEntries(Object.entries(query).filter(([, v]) => v !== undefined && v !== null && v !== "").map(([k, v]) => [k, String(v)])) }));
  const own = (o) => o === me();
  const ahead = new Set(); // whose tabs were read ahead
  const mineDays = (now) => (now ? k.readFresh : k.read)("\nactivity", () => call({ do: "activity" }).then((a) => ({ ...a, counting: a.repos.some((r) => r.counting) })), now ? 0 : undefined);
  const pick = (o, mineFn, theirs) => (own(o) ? mineFn() : theirs());
  const whose = (o) => (own(o) ? null : o);
  const merge = (a, b) => {
    const seen = new Set();
    const hits = [];
    for (const h of [...(a.hits ?? []), ...(b.hits ?? [])]) {
      const k = `${h.owner}/${h.repo ?? h.name}/${h.path ?? ""}`;
      if (seen.has(k)) continue;
      seen.add(k);
      hits.push(h);
    }
    const dupes = (a.hits ?? []).length + (b.hits ?? []).length - hits.length;
    return withFacets({ total: (a.total ?? 0) + (b.total ?? 0) - dupes, page: a.page ?? 1, hits });
  };
  const empty = { total: 0, page: 1, hits: [] };
  const lookAtList = () => call({ do: "refresh" }).then((l) => {
    const before = k.peek("\nrepos");
    k.put("\nrepos", l);
    if (JSON.stringify(before) !== JSON.stringify(l)) k.changed();
  }).catch(() => {});
  return {
    // a push, commit or new repository through this app: what is kept of it
    // and the list are read again when next drawn, now if shown
    moved: (r) => { k.stale(`${me()}/${r}\n`); k.stale("\nrepos"); looked.delete(r); looked.delete(""); k.changed(); },
    // everything kept dropped, as after a restart
    forget: () => { k.clear(); cards.clear(); looked.clear(); ahead.clear(); },
    mine: () => {
      const list = k.read("\nrepos", () => call({ do: "repos" }));
      if (mayLook("")) {
        looked.set("", Date.now());
        lookAtList();
      }
      return list;
    },
    // a sync that ran behind the window brought something of Git: what was
    // looked at last read again from the device, and drawn when it is
    synced: () => {
      const now = Date.now();
      const open = [...looked].filter(([, t]) => now - t < 10 * 60 * 1000).sort((a, b) => b[1] - a[1]).slice(0, 2).map(([r]) => r);
      looked.clear();
      k.stale();
      for (const r of open) {
        looked.set(r, now);
        if (r) refresh(me(), r, true); else lookAtList();
      }
    },
    repo: (o, r) => {
      const v = k.read(at(o, r, "repo"), () => pick(o, () => call({ do: "repo", repo: r }), () => pub.repo(o, r)));
      freshLook(o, r);
      return v;
    },
    branches: (o, r, fresh) => (fresh ? k.readFresh : k.read)(at(o, r, "branches"), () => pick(o, () => call({ do: "branches", repo: r }), () => pub.branches(o, r))),
    tree: (o, r, ref, path) => k.read(at(o, r, "tree", ref, path), () => pick(o, () => call({ do: "tree", repo: r, ref: ref || null, path: path || null }), () => pub.tree(o, r, ref, path))),
    blob: (o, r, ref, path) => k.read(at(o, r, "blob", ref, path), () => pick(o, () => call({ do: "blob", repo: r, ref: ref || null, path }), () => pub.blob(o, r, ref, path))),
    // a file of the member's own for a viewer, once: kept by none
    bytes: (r, ref, path, shapes) => pieces((from) => call({ do: "bytes", repo: r, ref: ref || null, path, from, ...(shapes ? { shapes } : {}) })),
    readme: (o, r, ref) => k.read(at(o, r, "readme", ref), () => pick(o, () => call({ do: "readme", repo: r, ref: ref || null }), () => pub.readme(o, r, ref))),
    commits: (o, r, ref, path, limit, after) => k.read(at(o, r, "commits", ref, path, limit, after), () => pick(o, () => call({ do: "commits", repo: r, ref: ref || null, path: path || null, limit: limit ?? null, after: after ?? null }),
      () => pub.commits(o, r, ref, path, limit, after))),
    commit: (o, r, id) => k.read(at(o, r, "commit", id), () => pick(o, () => call({ do: "commit", repo: r, id }), () => pub.commit(o, r, id)), Infinity),
    last: (o, r, ref, path) => k.read(at(o, r, "last", ref, path), () => pick(o, () => call({ do: "last", repo: r, ref: ref || null, path: path || null }), () => pub.last(o, r, ref, path))),
    about: (o, r, ref) => pick(o, () => k.read(at(o, r, "about", ref), () => call({ do: "about", repo: r, ref: ref || null })), () => Promise.resolve(null)),
    // past what is kept here: for a count still going
    aboutNow: (o, r, ref) => pick(o, () => call({ do: "about", repo: r, ref: ref || null }).then((v) => { k.put(at(o, r, "about", ref), v); return v; }), () => Promise.resolve(null)),
    // a repository's days and people; `now` past what is kept here
    activity(o, r, now) {
      return own(o) ? (now ? this.aboutNow(o, r, "") : this.about(o, r, "")) : k.read(at(o, r, "contributors"), () => pub.contributors(o, r));
    },
    accountActivity(o, now) {
      return own(o) ? mineDays(now) : k.read(`${o}\nactivity`, async () => theirDays(await this.userRepos(o), (r) => this.activity(o, r)), 60000);
    },
    // while a large repository comes in, those known so far, marked `more`
    // and not kept: the next ask brings more
    paths: (o, r, ref) => {
      const key = at(o, r, "paths", ref), get = () => pick(o, () => call({ do: "paths", repo: r, ref: ref || null }), () => pub.paths(o, r, ref));
      if (k.peek(key)) return k.read(key, get);
      return get().then((got) => {
        if (got.more) return Object.assign(got.paths, { more: true });
        k.put(key, got);
        return got;
      });
    },
    userRepos: (o) => pick(o, () => k.read("\nrepos", () => call({ do: "repos" })), () => k.read(`${o}\nuserRepos`, () => pub.userRepos(o))),
    recent: () => pub.recent().catch(() => empty),
    searchRepos: (q, page, sort) => Promise.all([call({ do: "search", q, page: page ?? 1 }), pub.searchRepos(q, page, sort).catch(() => empty)]).then(([a, b]) => {
      // one's own come from this device, which knows no stars but the site's
      const stars = new Map((b.hits ?? []).map((h) => [`${h.owner}/${h.name}`, h.stars]));
      const r = merge({ ...a, hits: (a.hits ?? []).map((h) => ({ ...h, stars: stars.get(`${h.owner}/${h.name}`) ?? h.stars })) }, b);
      return sort === "stars" ? { ...r, hits: [...r.hits].sort((x, y) => (y.stars ?? 0) - (x.stars ?? 0)) } : r;
    }),
    userStars: (o) => pub.userStars(o),
    siteRepos: (o) => pub.userRepos(o),
    // the person's star on a repository, given or taken back with `on`
    star: (o, r, on) => call({ do: "star", owner: whose(o), repo: r, on: on ?? null }),
    // what they starred, and the two settings about stars
    stars: ({ show, tell } = {}) => call({ do: "stars", show: show ?? null, tell: tell ?? null }),
    searchCode: (q, page) => Promise.all([call({ do: "searchCode", q, page: page ?? 1 }), pub.searchCode(q, page).catch(() => empty)]).then(([a, b]) => merge(a, b)),
    // shown at once as saving; the boxes' answers come behind it, and a
    // refusal takes it away again (the page says why)
    create: (name, description, isPublic) => {
      const key = at(me(), name, "repo");
      k.put(key, { owner: me(), name, description, topics: [], defaultBranch: "main", public: isPublic, updated: Math.floor(Date.now() / 1000),
        branches: 0, tags: 0, commits: 0, cloneUrl: `commonty://${me()}/${name}`, conflicts: [], saving: true });
      k.changed();
      return wrote(call({ do: "create", repo: name, description, public: isPublic })).then((card) => {
        k.put(key, card);
        looked.set(name, Date.now());
        k.changed();
        return card;
      }, (e) => { k.drop(key); k.changed(); throw e; });
    },
    rename: (r, toName, loseMissing = false) => wrote(call({ do: "rename", repo: r, to: toName, loseMissing })),
    // gone from every list at once, not drawn from what was kept
    remove: (r) => wrote(call({ do: "delete", repo: r })).then((v) => { k.drop("\nrepos"); k.stale(`${me()}/${r}\n`); return v; }),
    setPublic: (r, isPublic, loseMissing = false) => wrote(call({ do: "visibility", repo: r, public: isPublic, loseMissing })),
    rulesets: (r) => call({ do: "rulesets", repo: r }),
    rulesetSave: (r, set) => wrote(call({ do: "rulesetSave", repo: r, set })),
    rulesetDelete: (r, name) => wrote(call({ do: "rulesetDelete", repo: r, name })),
    // the description, the topics and the default branch: what is named
    describe: (r, what) => wrote(call({ do: "describe", repo: r, ...what })),
    newBranch: (r, name, from) => wrote(call({ do: "newBranch", repo: r, name, from })),
    deleteBranch: (r, name) => wrote(call({ do: "deleteBranch", repo: r, name })),
    tags: (o, r) => k.read(at(o, r, "tags"), () => pick(o, () => call({ do: "tags", repo: r }), () => pub.tags(o, r))),
    runs: (o, r) => k.read(at(o, r, "runs"), () => pick(o, () => call({ do: "runs", repo: r }), () => pub.runs(o, r))),
    releases: (o, r) => k.read(at(o, r, "releases"), () => pick(o, () => call({ do: "releases", repo: r }), () => pub.releases(o, r))),
    packages: (o, r) => k.read(at(o, r, "packages"), () => pick(o, () => call({ do: "packages", repo: r }), () => pub.packages(o, r))),
    deletePackage: (r, kind, name, version) => wrote(call({ do: "packageDelete", repo: r, kind, name, version })),
    savePackage: (r, kind, name, version, file) => call({ do: "packageSave", repo: r, kind, name, version, file }),
    caches: (r) => k.read(at(me(), r, "caches"), () => call({ do: "caches", repo: r })),
    images: (r, ref) => k.read(at(me(), r, "images", ref ?? ""), () => call({ do: "images", repo: r, ref: ref || null })),
    libraryAdd: (r, path, commit, follow, visibility) => wrote(call({ do: "libraryAdd", repo: r, path, ref: commit, follow, visibility })),
    libraryUpdate: (name, ref) => wrote(call({ do: "libraryUpdate", name, ref: ref || null })),
    // what the repository's other tabs show, read behind the one open, so
    // moving to them is instant; what one tab alone shows is read ahead once,
    // and again by that tab
    prefetch(o, r, ref) {
      const quiet = (p) => p.catch(() => {});
      for (const get of [() => this.branches(o, r), () => this.tags(o, r), () => this.runs(o, r), () => this.releases(o, r), () => this.issues(o, r, "issue", "open"), () => this.issues(o, r, "pull", "open"),
        () => this.tree(o, r, ref, ""), () => this.commits(o, r, ref, "", 1), () => this.readme(o, r, ref), () => this.commits(o, r, ref, "", 30)]) quiet(get());
      const once = { packages: () => this.packages(o, r), activity: () => this.activity(o, r), closed: () => this.issues(o, r, "issue", "closed"), closedPulls: () => this.issues(o, r, "pull", "closed"),
        ...(own(o) ? { images: () => this.images(r, ref), caches: () => this.caches(r), actions: () => this.actions(r) } : {}) };
      for (const [what, get] of Object.entries(once)) {
        const key = `${o}/${r}\n${what}`;
        if (ahead.has(key)) continue;
        ahead.add(key);
        // not answered, as before a first push: read again with the next page
        get().catch(() => ahead.delete(key));
      }
    },
    newForkPull: (r, title, body, base, head, draft) => wrote(call({ do: "newForkPull", repo: r, title, body, base, head, draft })),
    notifications: () => call({ do: "notifications" }),
    readNotifications: (upto) => call({ do: "notificationsRead", upto }),
    watch: (o, r, level) => call({ do: "watch", owner: whose(o), repo: r, level: level ?? null }),
    watchThread: (o, r, number, level) => call({ do: "watch", owner: whose(o), repo: r, number, level: level ?? null }),
    fork: (o, r, name) => wrote(call({ do: "fork", owner: o, repo: r, name: name || null })),
    ...ciData(call, wrote),
    deleteRun: (r, run) => wrote(call({ do: "runDelete", repo: r, run })),
    saveRun: (r, run, name) => call({ do: "runSave", repo: r, run, name }),
    newRelease: (r, tag, name, notes, prerelease) => wrote(call({ do: "releaseNew", repo: r, tag, name, notes, prerelease })),
    deleteRelease: (r, tag) => wrote(call({ do: "releaseDelete", repo: r, tag })),
    archive: (r, ref, format) => call({ do: "archive", repo: r, ref: ref || null, format }),
    savePublic: (o, r, oid, name) => call({ do: "publicSave", owner: o, repo: r, oid, name }),
    saveRelease: (r, tag, name) => call({ do: "releaseSave", repo: r, tag, name }),
    deleteCaches: (r, key) => wrote(call({ do: "cacheDelete", repo: r, key: key ?? null })),
    actions: (r) => k.read(at(me(), r, "actions"), () => call({ do: "actions", repo: r })),
    actionUpdates: (r) => call({ do: "actionUpdates", repo: r }),
    updateAction: (r, uses, toCommit) => wrote(call({ do: "actionUpdate", repo: r, uses, to: toCommit })),
    addAction: (r, uses) => wrote(call({ do: "actionAdd", repo: r, uses })),
    // issues and pull requests: on someone else's repository the owner is named
    issues: (o, r, kind, state) => k.read(at(o, r, "issues", kind, state), () => call({ do: "issues", owner: whose(o), repo: r, kind, state })),
    issue: (o, r, number) => k.read(at(o, r, "issue", number), () => call({ do: "issue", owner: whose(o), repo: r, number })),
    newIssue: (o, r, title, body) => wrote(call({ do: "newIssue", owner: whose(o), repo: r, title, body })),
    newPull: (r, title, body, base, head, draft) => wrote(call({ do: "newPull", repo: r, title, body, base, head, draft })),
    comment: (o, r, number, text) => wrote(call({ do: "comment", owner: whose(o), repo: r, number, text })),
    setIssue: (o, r, number, field, value, key) => wrote(call({ do: "setIssue", owner: whose(o), repo: r, number, field, key: key ?? "", value })),
    pullDiff: (o, r, number) => k.read(at(o, r, "pullDiff", number), () => pick(o, () => call({ do: "pullDiff", repo: r, number }), () => pub.pullDiff(o, r, number))),
    // on a line of the change ({ path, line, old, text }), or an answer ({ reply, text })
    lineComment: (o, r, number, what) => wrote(call({ do: "lineComment", owner: whose(o), repo: r, number, ...what })),
    review: (o, r, number, verdict, text) => wrote(call({ do: "review", owner: whose(o), repo: r, number, verdict, text })),
    merge: (r, number, method) => wrote(call({ do: "merge", repo: r, number, method })),
  };
}

// what the site's own screens (site/public.js) are made of
export { avatar, btn, copyButton, httpsOf, lang, linkBtn, loading, nothing, plural, problem, repoPage, short, starCount, wrong };
