// Git: repositories, drawn the same in the app (the member's own, private
// ones included, from the app's `git` command) and on git.commonty.org
// (public ones, from the site's API). Every place is an address
// (docs/design/git.md, Pages); `host` says where the data comes from and
// how to move to another address. Everything a repository holds is shown as
// text: file names, messages, code and diffs; its README through
// kit/markdown.js, which never reads markup
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";
import "../../kit/badge.js";
import "../../kit/repohead.js";
import "../../kit/tree.js";
import "../../kit/code.js";
import "../../kit/diff.js";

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
  profile: (o) => `/${enc(o)}`,
  repo: (o, r) => `/${enc(o)}/${enc(r)}`,
  tree: (o, r, ref, path) => (path ? `/${enc(o)}/${enc(r)}/tree/${encPath(path)}${qs({ ref })}` : `/${enc(o)}/${enc(r)}${qs({ ref })}`),
  blob: (o, r, ref, path) => `/${enc(o)}/${enc(r)}/blob/${encPath(path)}${qs({ ref })}`,
  commits: (o, r, ref, path) => `/${enc(o)}/${enc(r)}/commits${qs({ ref, path })}`,
  commit: (o, r, id) => `/${enc(o)}/${enc(r)}/commit/${enc(id)}`,
  branches: (o, r) => `/${enc(o)}/${enc(r)}/branches`,
  settings: (o, r) => `/${enc(o)}/${enc(r)}/settings`,
  actions: (o, r) => `/${enc(o)}/${enc(r)}/actions`,
  releases: (o, r) => `/${enc(o)}/${enc(r)}/releases`,
  packages: (o, r) => `/${enc(o)}/${enc(r)}/packages`,
};

// an address as the screen it names
export function parse(href) {
  let url;
  try { url = new URL(href, "https://git.invalid"); } catch { return { view: "missing" }; }
  let segs;
  try { segs = url.pathname.split("/").filter(Boolean).map(decodeURIComponent); } catch { return { view: "missing" }; }
  const q = url.searchParams;
  if (!segs.length) return { view: "home" };
  if (segs[0] === "search" && segs.length === 1) {
    return { view: "search", q: q.get("q") ?? "", type: q.get("type") === "code" ? "code" : "repos", owner: q.get("owner") ?? "", lang: q.get("lang") ?? "" };
  }
  if (segs[0] === "new" && segs.length === 1) return { view: "new" };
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
    case "commits": return { view: "commits", ...base, path: q.get("path") ?? "" };
    case "commit": return segs.length === 4 ? { view: "commit", ...base, id: segs[3] } : { view: "missing" };
    case "branches": return segs.length === 3 ? { view: "branches", ...base } : { view: "missing" };
    case "settings": return segs.length === 3 ? { view: "settings", ...base } : { view: "missing" };
    case "actions": return segs.length === 3 ? { view: "actions", ...base } : { view: "missing" };
    case "releases": return segs.length === 3 ? { view: "releases", ...base } : { view: "missing" };
    case "packages": return segs.length === 3 ? { view: "packages", ...base } : { view: "missing" };
    default: return { view: "missing" };
  }
}

// the address one step up, for a phone's back arrow
export function up(href) {
  const p = parse(href);
  switch (p.view) {
    case "home": case "missing": return null;
    case "search": case "new": case "profile": return to.home();
    case "code": {
      if (!p.path) return to.profile(p.owner);
      const cut = p.path.lastIndexOf("/");
      return to.tree(p.owner, p.repo, p.ref, cut > 0 ? p.path.slice(0, cut) : "");
    }
    case "file": {
      const cut = p.path.lastIndexOf("/");
      return to.tree(p.owner, p.repo, p.ref, cut > 0 ? p.path.slice(0, cut) : "");
    }
    case "commit": return to.commits(p.owner, p.repo);
    default: return to.repo(p.owner, p.repo);
  }
}

export function title(href) {
  const p = parse(href);
  switch (p.view) {
    case "home": return "Git";
    case "search": return p.q ? `${p.q}: search` : "Search";
    case "new": return "New repository";
    case "profile": return p.owner;
    case "missing": return "Not found";
    case "file": return `${p.path.slice(p.path.lastIndexOf("/") + 1)} in ${p.owner}/${p.repo}`;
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

function findField(placeholder, oninput, width) {
  const input = el("input", { type: "search", ariaLabel: placeholder, placeholder, autocomplete: "off", oninput });
  const l = el("label", { className: "gfind" }, icon("search", 14), input);
  if (width) l.style.setProperty("--w", `${width}px`);
  return [l, input];
}

const loading = () => el("div", { className: "empty", text: "Loading…" });
const nothing = (text) => el("div", { className: "empty", text });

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

// a popup under a button: opens and closes with it, closes on a click
// outside or Escape
function popup(button, panel) {
  const wrap = el("div", { className: "pop-wrap" }, button, panel);
  panel.hidden = true;
  const close = () => { panel.hidden = true; button.ariaExpanded = "false"; };
  const open = () => {
    for (const other of document.querySelectorAll(".pop-wrap .pop:not([hidden])")) other.dispatchEvent(new Event("close"));
    panel.hidden = false;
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

function problem(e, root) {
  const text = String(e?.message ?? e);
  root.replaceChildren(el("div", { className: "git-page narrow" }, el("div", { className: "card notfound" },
    icon("warn", 34), el("b", { text: /not found|no such|404/i.test(text) ? "Not found" : "This did not load" }), el("span", { text }))));
}

// ---- the screens

export function render(href, host) {
  const p = parse(href);
  const root = el("div", { className: "git" });
  root.addEventListener("go", (e) => { e.stopPropagation(); host.go(e.detail); });
  const views = { home, search, profile, new: newRepo, code, file, commits, commit, branches, settings, actions, releases, packages };
  const view = views[p.view];
  if (!view || ((host.web || host.readOnly) && (p.view === "new" || p.view === "settings"))) {
    problem("Not found", root);
    return root;
  }
  try { view(p, host, root); } catch (e) { problem(e, root); }
  return root;
}

function repoRow(r, showOwner) {
  return el("div", { className: "repo-row" },
    el("div", { className: "top" }, link(to.repo(r.owner, r.name), { className: "rname", text: showOwner ? `${r.owner}/${r.name}` : r.name }), vis(r.public)),
    r.description ? el("p", { text: r.description }) : null,
    el("div", { className: "meta" }, lang(r.language), r.updated ? el("span", { text: `Updated ${ago(r.updated)}` }) : null));
}

function repoList(list, showOwner, empty) {
  const card = el("div", { className: "card repos" });
  card.replaceChildren(...(list.length ? list.map((r) => repoRow(r, showOwner)) : [nothing(empty)]));
  return card;
}

const byUpdated = (a, b) => (b.updated ?? 0) - (a.updated ?? 0);

function home(p, host, root) {
  let list = [];
  const [find, input] = findField("Find a repository", () => redraw(), 240);
  const section = el("section", { className: "main-col" },
    el("div", { className: "head" }, el("h1", { text: host.web ? "Public repositories" : "Your repositories" }), find,
      host.web || host.readOnly ? null : linkBtn(to.newRepo(), "New", "plus", "primary")),
    el("div", { className: "card" }, loading()));
  // the list redraws in place
  const redraw = () => {
    const q = input.value.trim().toLowerCase();
    const shown = list.filter((r) => !q || `${r.owner}/${r.name} ${r.description ?? ""}`.toLowerCase().includes(q));
    section.lastChild.replaceWith(repoList(shown, host.web, q ? "No repository matches" : host.web ? "No public repositories yet" : "No repositories yet"));
  };
  if (host.web) {
    root.append(el("main", { className: "git-page git-home web" }, section));
    host.data.recent().then((hits) => { list = hits.hits ?? []; redraw(); }).catch((e) => problem(e, root));
    return;
  }
  const members = el("div", { className: "card members" }, loading());
  root.append(el("main", { className: "git-page git-home" }, section,
    el("aside", { className: "side-col" }, el("h2", { text: "From members" }), members)));
  host.data.mine().then((l) => { list = [...l].sort(byUpdated); redraw(); }).catch((e) => { section.lastChild.replaceWith(el("div", { className: "card" }, nothing(String(e)))); });
  host.data.recent().then((hits) => {
    const theirs = (hits.hits ?? []).filter((r) => r.owner !== host.me()).slice(0, 8);
    members.replaceChildren(...(theirs.length ? theirs.map((r) => link(to.repo(r.owner, r.name), { className: "member-row" },
      avatar(r.owner, 28),
      el("span", { className: "what" },
        el("span", { className: "rname", text: `${r.owner}/${r.name}` }),
        r.description ? el("span", { className: "desc", text: r.description }) : null,
        el("span", { className: "meta" }, lang(r.language), el("span", { text: ago(r.updated) })))))
      : [nothing("No public repositories from members yet")]));
  }).catch(() => members.replaceChildren(nothing("Members' repositories did not load")));
}

function search(p, host, root) {
  const q = p.q.trim();
  const type = p.type;
  const filters = { owner: p.owner, lang: p.lang };
  const full = [q, filters.owner && `owner:${filters.owner}`, filters.lang && `lang:${/\s/.test(filters.lang) ? `"${filters.lang}"` : filters.lang}`].filter(Boolean).join(" ");
  const counts = { repos: el("span", { className: "n" }), code: el("span", { className: "n" }) };
  const tab = (key, label, iconName) => link(to.search(q, key, filters), { className: "kind", ariaCurrent: key === type ? "page" : undefined },
    icon(iconName, 16), el("span", { className: "label", text: label }), counts[key]);
  const owners = el("div", { className: "facet" });
  const langs = el("div", { className: "facet" });
  const heading = el("h1", { text: q ? `Searching for “${q}”…` : "Search" });
  const results = el("div", { className: "results-col" }, loading());
  const more = el("div");
  root.append(el("main", { className: "git-page git-search" },
    el("aside", { className: "filters" },
      el("nav", { className: "kinds", ariaLabel: "Result type" }, tab("repos", "Repositories", "repo"), tab("code", "Code", "code")),
      owners, langs),
    el("section", { className: "main-col" }, heading, results, more)));
  if (!q) {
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
  const plain = host.data.searchRepos(q, 1);
  const plainCode = host.data.searchCode(q, 1);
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
    heading.textContent = type === "code" ? `${plural(total, "code result")} for “${q}”` : `${plural(total, "repository", "repositories")} for “${q}”`;
    shown.push(...(r.hits ?? []));
    if (type === "code") {
      results.replaceChildren(...(shown.length ? shown.map((h) => codeHit(h)) : [el("div", { className: "card" }, nothing("No code matches"))]));
    } else {
      results.replaceChildren(shown.length ? repoList(shown, true, "") : el("div", { className: "card" }, nothing("No repository matches")));
    }
    more.replaceChildren(shown.length < total && (r.hits ?? []).length
      ? btn("More results", "", () => { page++; get().then(draw).catch(host.fail); }, "more") : "");
  };
  const get = () => (type === "code" ? host.data.searchCode(full, page) : host.data.searchRepos(full, page));
  (full === q ? (type === "code" ? plainCode : plain) : get()).then(draw).catch((e) => {
    heading.textContent = `Search for “${q}”`;
    results.replaceChildren(el("div", { className: "card" }, nothing(String(e))));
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
      link(to.repo(h.owner, h.repo), { className: "rname", text: `${h.owner}/${h.repo}` }),
      el("span", { className: "slash", text: "/" }),
      link(to.blob(h.owner, h.repo, h.ref, h.path), { className: "path", text: h.path })),
    el("div", { className: "hit-lines" }, (h.lines ?? []).map((l) => el("div", { className: "hl" },
      el("span", { className: "n", text: String(l.number) }), el("span", { className: "t" }, ...marked(l.text, l.ranges))))));
}

function profile(p, host, root) {
  const owner = p.owner;
  const count = el("span", { className: "count", text: "" });
  let list = [];
  const [find, input] = findField("Find a repository", () => redraw(), 260);
  const section = el("section", { className: "main-col" },
    el("div", { className: "head" }, el("h2", { text: "Repositories" }), find), el("div", { className: "card" }, loading()));
  const redraw = () => {
    const q = input.value.trim().toLowerCase();
    const shown = list.filter((r) => !q || `${r.name} ${r.description ?? ""}`.toLowerCase().includes(q));
    section.lastChild.replaceWith(repoList(shown, false, q ? "No repository matches" : "No public repositories yet"));
  };
  root.append(el("main", { className: "git-page git-profile" },
    el("aside", { className: "who" }, avatar(owner, 120), el("h1", { text: owner }), count),
    section));
  host.data.userRepos(owner).then((l) => {
    list = l.filter((r) => r.public).sort(byUpdated);
    count.textContent = plural(list.length, "public repository", "public repositories");
    redraw();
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
  const me = host.me();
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
    choice(false, "Private", "Only you. Opens in the Commonty app.", "lock"),
    choice(true, "Public", "Anyone on the internet can browse and clone it.", "globe"));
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
    const made = host.data.create(n, about.value.trim(), pub);
    host.go(to.repo(me, n));
    made.then(() => host.toast(`Created ${me}/${n}`), (err) => {
      host.fail(`${me}/${n} was not created: ${err}`);
      host.go(to.newRepo());
    });
  } },
    el("h1", { text: "New repository" }),
    el("div", { className: "owner-name" },
      el("label", {}, el("span", { className: "label", text: "Owner" }), el("span", { className: "owner-box" }, avatar(me, 22), me)),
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
      { key: "commits", label: "Commits", href: to.commits(p.owner, p.repo, p.ref) },
      { key: "branches", label: "Branches", href: to.branches(p.owner, p.repo) },
      { key: "releases", label: "Releases", href: to.releases(p.owner, p.repo) },
      { key: "packages", label: "Packages", href: to.packages(p.owner, p.repo) },
      { key: "actions", label: "Actions", href: to.actions(p.owner, p.repo) },
      ...(host.web || host.readOnly || p.owner !== host.me() ? [] : [{ key: "settings", label: "Settings", href: to.settings(p.owner, p.repo) }]),
    ] });
  const main = el("main", { className: "git-page repo-main" }, loading());
  root.append(head, main);
  host.data.repo(p.owner, p.repo).then((r) => {
    // asked in another case: the address its owner gave it, as GitHub does
    if (r.name && r.name !== p.repo && r.name.toLowerCase() === p.repo.toLowerCase()) {
      const at = canonical(location.pathname + location.search, p, r.name);
      if (at) { (host.redirect ?? host.go)(at); return; }
    }
    head.update({ about: r.description ?? "", public: r.public });
    const ref = p.ref || r.defaultBranch;
    main.replaceChildren();
    if (r.saving) main.append(el("div", { className: "saving" }, el("c-badge", { text: "Saving to your boxes", tone: "amber", icon: "clock" })));
    fill(main, r, ref);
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
      el("span", { className: "tick" }, n === ref ? icon("check", 14) : null), el("span", { className: "bn", text: n })))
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

function cloneBox(p, host, repo) {
  const button = el("button", { type: "button", className: "gbtn primary", ariaHasPopup: "dialog" }, icon("code", 16), el("span", { text: "Clone" }), icon("down", 14));
  const https = httpsOf(p, repo);
  const ways = [];
  // commonty:// is the owner's own address, read and write (git.md, Decided)
  if (!host.web && p.owner === host.me()) ways.push(["Commonty app", `commonty://${p.owner}/${p.repo}`]);
  if (repo.public) ways.push(["HTTPS", https]);
  const panel = el("div", { className: "pop clone-pop", role: "dialog", ariaLabel: "Clone" }, el("b", { text: "Clone" }),
    ...ways.map(([label, url]) => el("div", { className: "way" }, el("span", { className: "wl", text: label }),
      el("div", { className: "url" }, el("span", { className: "u", text: url }), copyButton(url, `Copy ${label} address`)))));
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
    link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary }),
    el("span", { className: "id", text: short(c.id) }),
    el("span", { className: "when", text: ago(c.committer?.time ?? c.author?.time) }),
    extra);
}

function code(p, host, root) {
  repoPage(p, host, root, "code", (main, repo, ref) => {
    const path = p.path;
    const tools = el("div", { className: "tools" }, branchPicker(p, host, repo, ref, (b) => to.tree(p.owner, p.repo, b, path)));
    if (path) tools.append(crumbs(p, ref, path));
    else tools.append(link(to.branches(p.owner, p.repo), { className: "count-link" }, icon("branch", 15), el("span", { text: plural(repo.branches ?? 0, "branch", "branches") })));
    tools.append(el("span", { className: "grow" }), goToFile(p, host, ref), cloneBox(p, host, repo));
    const files = el("div", { className: "card tree-card" }, loading());
    const readme = el("div");
    main.append(tools, files, readme);
    if (!repo.commits && !repo.branches) { files.replaceWith(emptyRepo(p, host, repo)); return; }
    Promise.all([host.data.tree(p.owner, p.repo, ref, path), host.data.commits(p.owner, p.repo, ref, path, 1)]).then(([tree, log]) => {
      const head = log.commits?.[0];
      const lasts = new Map();
      const rows = tree.entries.map((e) => {
        const msg = el("span", { className: "cmsg" });
        const when = el("span", { className: "when" });
        lasts.set(e.name, [msg, when]);
        const target = e.kind === "dir" ? to.tree(p.owner, p.repo, p.ref, e.path) : to.blob(p.owner, p.repo, p.ref, e.path);
        return el("div", { className: "frow" },
          link(target, { className: "fname" }, icon(e.kind === "dir" ? "folder" : "file", 16), el("span", { text: e.name })),
          msg, when);
      });
      if (path) {
        const cut = path.lastIndexOf("/");
        rows.unshift(el("div", { className: "frow" }, link(to.tree(p.owner, p.repo, p.ref, cut > 0 ? path.slice(0, cut) : ""), { className: "fname up", ariaLabel: "Up one folder" }, icon("folder", 16), el("span", { text: ".." })), el("span"), el("span")));
      }
      files.replaceChildren(lastBar(p, head, link(to.commits(p.owner, p.repo, p.ref, path), { className: "count-link" }, icon("clock", 15),
        el("span", { text: path ? "History" : plural(repo.commits ?? 0, "commit") }))), ...rows);
      host.data.last(p.owner, p.repo, ref, path).then((last) => {
        for (const [name, [msg, when]] of lasts) {
          const c = last?.[name];
          if (!c) continue;
          msg.replaceWith(link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary }));
          when.textContent = ago(c.committer?.time ?? c.author?.time);
        }
      }).catch(() => {});
      const named = tree.entries.find((e) => e.kind === "file" && /^readme(\.(md|markdown|txt))?$/i.test(e.name));
      const getting = path ? (named ? host.data.blob(p.owner, p.repo, ref, named.path) : Promise.resolve(null)) : host.data.readme(p.owner, p.repo, ref);
      getting.then((b) => { if (b && b.text !== null && b.text !== undefined) readme.replaceWith(readmeCard(p, host, ref, b)); }).catch(() => {});
    }).catch((e) => files.replaceChildren(nothing(String(e))));
  });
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

function readmeCard(p, host, ref, b) {
  const dir = b.path.includes("/") ? b.path.slice(0, b.path.lastIndexOf("/")) : "";
  const isMd = /\.(md|markdown)$/i.test(b.path) || !/\./.test(b.path.slice(b.path.lastIndexOf("/") + 1));
  const body = isMd ? el("div", { className: "md" }, markdown(b.text, { link: readmeLinks(p, host, ref, dir) })) : el("pre", { className: "plain", text: b.text });
  return el("div", { className: "card readme" },
    el("div", { className: "readme-head" }, icon("file", 16), el("span", { text: b.path.slice(b.path.lastIndexOf("/") + 1) })),
    el("div", { className: "readme-body" }, body));
}

function goToFile(p, host, ref) {
  const [find, input] = findField("Go to file", () => draw(), 220);
  const list = el("div", { className: "pitems" });
  const panel = el("div", { className: "pop files-pop", role: "listbox" }, list);
  panel.hidden = true;
  let all = null;
  const draw = () => {
    const q = input.value.trim().toLowerCase();
    panel.hidden = !q;
    if (!q) return;
    if (!all) {
      list.replaceChildren(el("span", { className: "none", text: "Loading…" }));
      all = host.data.paths(p.owner, p.repo, ref).catch(() => []);
    }
    all.then((paths) => {
      if (input.value.trim().toLowerCase() !== q) return;
      const hits = paths.filter((x) => x.toLowerCase().includes(q)).slice(0, 12);
      list.replaceChildren(...(hits.length ? hits.map((x) => link(to.blob(p.owner, p.repo, p.ref, x), { className: "item", role: "option" }, icon("file", 14), el("span", { className: "bn", text: x })))
        : [el("span", { className: "none", text: "No file matches" })]));
    });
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
      paths: { then: (ok, no) => (allPaths ??= host.data.paths(p.owner, p.repo, ref)).then(ok, no) },
    });
    host.data.tree(p.owner, p.repo, ref, "").then((t) => { tree.items = t.entries.map((e) => ({ name: e.name, path: e.path, dir: e.kind === "dir" })); }).catch(() => {});
    const side = el("aside", { className: "tree-side" }, tree);
    const tools = el("div", { className: "tools" },
      branchPicker(p, host, repo, ref, (b) => to.blob(p.owner, p.repo, b, path)),
      crumbs(p, ref, path, true),
      linkBtn(to.commits(p.owner, p.repo, p.ref, path), "History", "clock"));
    const bar = el("div", { className: "card last-card" }, el("div", { className: "last-bar" }, el("span", { className: "cmsg", text: "Loading…" })));
    const body = el("div", { className: "card" }, loading());
    const col = el("div", { className: "file-col" }, tools, bar, body);
    main.append(side, col);
    host.data.commits(p.owner, p.repo, ref, path, 1).then((l) => bar.replaceChildren(lastBar(p, l.commits?.[0]))).catch(() => bar.remove());
    host.data.blob(p.owner, p.repo, ref, path).then((b) => {
      if (b.text === null || b.text === undefined || b.binary) {
        body.replaceWith(el("div", { className: "card opaque" }, icon("file", 34), el("span", { text: `${size(b.size)}, ${b.binary ? "not text" : "too big to show"}` }),
          host.rawHref ? el("a", { className: "gbtn", href: host.rawHref(p.owner, p.repo, ref, path), rel: "noreferrer", text: "Download" }) : null));
        return;
      }
      const ext = path.slice(path.lastIndexOf(".") + 1).toLowerCase();
      const view = el("c-code", { text: b.text, language: b.language ?? LANGS[ext] ?? "", raw: host.rawHref ? host.rawHref(p.owner, p.repo, ref, path) : undefined });
      body.replaceWith(view);
      if (b.truncated) view.after(el("c-notice", { text: "Only the start of this file is shown." }));
    }).catch((e) => body.replaceChildren(nothing(String(e))));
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
            link(to.commit(p.owner, p.repo, c.id), { className: "cmsg", text: c.summary }),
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
    }).catch((e) => list.replaceChildren(el("div", { className: "card" }, nothing(String(e)))));
    load();
  });
}

function commit(p, host, root) {
  repoPage(p, host, root, "commits", (main) => {
    main.append(el("div", { className: "card" }, loading()));
    host.data.commit(p.owner, p.repo, p.id).then((d) => {
      const c = d.commit;
      const body = (c.message ?? "").split("\n").slice(1).join("\n").trim();
      const adds = d.files.reduce((n, f) => n + (f.additions ?? 0), 0);
      const dels = d.files.reduce((n, f) => n + (f.deletions ?? 0), 0);
      main.replaceChildren(
        el("div", { className: "card commit-card" },
          el("h1", { text: c.summary }),
          body ? el("pre", { className: "body", text: body }) : null,
          el("div", { className: "meta" }, avatar(c.author?.name ?? "?", 22), el("b", { text: c.author?.name ?? "" }),
            el("span", { className: "when", text: timeOf(c.author?.time) }),
            el("span", { className: "grow" }),
            el("span", { className: "word", text: "commit" }), el("span", { className: "id", text: short(c.id) }), copyButton(c.id, "Copy commit id"),
            linkBtn(to.tree(p.owner, p.repo, c.id, ""), "Browse files", "code"))),
        el("div", { className: "stats" }, el("b", { text: plural(d.files.length, "file changed", "files changed") }),
          el("span", { className: "adds", text: `+${adds}` }), el("span", { className: "dels", text: `−${dels}` })),
        ...d.files.map((f) => el("c-diff", { file: f })),
        ...(d.truncated ? [el("c-notice", { text: "More files changed than are shown here." })] : []));
    }).catch((e) => problem(e, root));
  });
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
          b.commit ? link(to.commit(p.owner, p.repo, b.commit.id), { className: "cmsg", text: b.commit.summary }) : el("span"),
          el("span", { className: "when", text: ago(b.commit?.committer?.time ?? b.commit?.author?.time) }),
          end);
      }) : [nothing(all.length ? "No branch matches" : "No branches yet")]));
    };
    if (mine) {
      const name = el("input", { ariaLabel: "Branch name", placeholder: "Branch name", autocomplete: "off", spellcheck: false });
      const from = el("select", { ariaLabel: "From" });
      const said = el("span", { className: "said", role: "alert" });
      form.append(el("label", {}, el("span", { className: "label", text: "Name" }), name),
        el("label", {}, el("span", { className: "label", text: "From" }), from),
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
        } catch (err) { said.textContent = String(err); }
      };
      form.fillFrom = () => from.replaceChildren(...all.map((b) => el("option", { value: b.name, text: b.name, selected: b.name === repo.defaultBranch })));
    }
    host.data.branches(p.owner, p.repo).then((b) => {
      all = [...b].sort((a, z) => (a.name === repo.defaultBranch ? -1 : z.name === repo.defaultBranch ? 1 : (z.commit?.committer?.time ?? 0) - (a.commit?.committer?.time ?? 0)));
      form.fillFrom?.();
      draw();
    }).catch((e) => list.replaceChildren(nothing(String(e))));
  });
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

const CONCLUSION = { success: ["Passed", "green"], failure: ["Failed", "red"], cancelled: ["Cancelled", "grey"], skipped: ["Skipped", "grey"], timed_out: ["Timed out", "red"] };

// CI runs, newest first, each output read or saved; the member's own
// repository also lists its caches
function actions(p, host, root) {
  repoPage(p, host, root, "actions", (main) => {
    const mine = !host.web && !host.readOnly && p.owner === host.me();
    const list = el("div", { className: "card rrows" }, loading());
    main.append(el("div", { className: "tools" }, el("h1", { text: "Runs" })), list);
    let runs = [];
    const save = async (run, o) => {
      try { const r = await host.data.saveRun(p.repo, run.run, o.name); host.toast(`Saved to ${r.path}`); }
      catch (e) { host.fail(e); }
    };
    const draw = () => list.replaceChildren(...(runs.length ? runs.map((run) => {
      const [word, tone] = CONCLUSION[run.conclusion] ?? [run.conclusion || "Unknown", "blue"];
      const took = run.finished > run.started ? `${Math.round((run.finished - run.started) / 60)} min` : "";
      const outs = (run.outputs ?? []).map((o) => (o.url
        ? el("a", { className: "out", href: o.url, download: o.name.split("/").pop(), text: `${o.name} · ${size(o.size)}` })
        : mine ? el("button", { type: "button", className: "out", text: `${o.name} · ${size(o.size)}`, onclick: () => save(run, o) })
          : el("span", { className: "out", text: `${o.name} · ${size(o.size)}` })));
      return el("div", { className: "rrow" },
        el("div", { className: "what" },
          el("span", { className: "head" }, el("c-badge", { text: word, tone }), el("b", { text: run.job }), el("span", { className: "wf mono", text: run.workflow })),
          el("span", { className: "by" }, run.commit ? link(to.commit(p.owner, p.repo, run.commit), { className: "id", text: short(run.commit) }) : null,
            el("span", { text: ago(run.started) }), took ? el("span", { text: took }) : null),
          outs.length ? el("div", { className: "outs" }, ...outs) : null),
        mine ? askDelete("Delete", "run", async () => {
          try { await host.data.deleteRun(p.repo, run.run); runs = runs.filter((x) => x !== run); host.toast("Run deleted"); draw(); }
          catch (e) { host.fail(e); }
        }) : null);
    }) : [nothing("No runs yet")]));
    host.data.runs(p.owner, p.repo).then((r) => { runs = r; draw(); }).catch((e) => list.replaceChildren(nothing(String(e))));
    if (!mine) return;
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
    host.data.caches(p.repo).then((c) => { all = c; drawCaches(); }).catch((e) => caches.replaceChildren(nothing(String(e))));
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
    } catch (err) { said.textContent = String(err); }
  };
  host.data.actions(p.repo).then((a) => { pins = a.pins; draw(); }).catch((e) => rows.replaceChildren(nothing(String(e))));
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
        a.url ? el("a", { href: a.url, download: a.name, text: a.name })
          : mine ? el("button", { type: "button", className: "linkish", text: a.name, onclick: () => save(rel, a) })
            : el("span", { text: a.name }),
        el("span", { className: "grow" }), el("span", { className: "size", text: size(a.size) })))) : null))
      : [el("div", { className: "card" }, nothing("No releases yet"))]));
    if (mine) {
      const tag = el("select", { ariaLabel: "Tag" });
      const title = el("input", { ariaLabel: "Release name", placeholder: "Name", autocomplete: "off" });
      const notes = el("textarea", { ariaLabel: "Notes", placeholder: "What changed (Markdown)", rows: 6 });
      const pre = el("input", { type: "checkbox" });
      const said = el("span", { className: "said", role: "alert" });
      form.append(el("label", {}, el("span", { className: "label", text: "Tag" }), tag),
        el("label", {}, el("span", { className: "label", text: "Name" }), title),
        el("label", {}, el("span", { className: "label", text: "Notes" }), notes),
        el("label", { className: "check" }, pre, el("span", { text: "Pre-release" })),
        el("div", { className: "buttons" }, el("button", { type: "submit", className: "gbtn primary", text: "Publish release" }),
          el("button", { type: "button", className: "gbtn", text: "Cancel", onclick: () => { form.hidden = true; } })), said);
      host.data.tags(p.owner, p.repo).then((t) => {
        tag.replaceChildren(...(t.length ? t.map((x) => el("option", { value: x.name, text: x.name })) : [el("option", { value: "", text: "Push a tag first" })]));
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
        } catch (err) { said.textContent = String(err); }
      };
    }
    host.data.releases(p.owner, p.repo).then((r) => { all = r; draw(); }).catch((e) => list.replaceChildren(el("div", { className: "card" }, nothing(String(e)))));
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
            f.url ? el("a", { href: f.url, download: f.name, text: f.name })
              : mine ? el("button", { type: "button", className: "linkish", text: f.name, onclick: () => save(v, f) })
                : el("span", { text: f.name }))),
          el("span", { className: "grow" }),
          el("span", { className: "size", text: size((v.files ?? []).reduce((n, f) => n + f.size, 0)) }),
          mine ? askDelete("Delete", "version", async () => {
            try { await host.data.deletePackage(p.repo, v.kind, v.name, v.version); all = all.filter((x) => x !== v); host.toast(`Deleted ${v.name} ${v.version}`); draw(); }
            catch (e) { host.fail(e); }
          }) : null))))) : [el("div", { className: "card" }, nothing("No packages yet"))]));
    };
    host.data.packages(p.owner, p.repo).then((r) => { all = r; draw(); }).catch((e) => list.replaceChildren(el("div", { className: "card" }, nothing(String(e)))));
  });
}

function settings(p, host, root) {
  if (p.owner !== host.me()) { problem("Not found", root); return; }
  repoPage(p, host, root, "settings", (main, repo) => {
    main.classList.add("settings-main");
    const name = el("input", { ariaLabel: "Repository name", value: repo.name, autocomplete: "off", spellcheck: false });
    const nameSaid = el("span", { className: "said", role: "alert" });
    const rename = el("button", { type: "button", className: "gbtn big", text: "Rename", onclick: async () => {
      const n = name.value.trim();
      if (n === repo.name) return;
      const bad = nameProblem(n);
      nameSaid.textContent = bad;
      if (bad) return;
      rename.disabled = true;
      try { await host.data.rename(p.repo, n); host.toast(`Renamed to ${n}`); host.go(to.settings(p.owner, n)); }
      catch (e) { nameSaid.textContent = String(e); rename.disabled = false; }
    } });
    const flip = el("button", { type: "button", className: "gbtn big", onclick: async () => {
      flip.disabled = true;
      try {
        const r = await host.data.setPublic(p.repo, !repo.public);
        host.toast(r.public ? "Now public" : "Now private");
        host.go(to.settings(p.owner, p.repo));
      } catch (e) { host.fail(e); flip.disabled = false; }
    } }, icon(repo.public ? "lock" : "globe", 16), el("span", { text: repo.public ? "Make private" : "Make public" }));
    const full = `${p.owner}/${p.repo}`;
    const typed = el("input", { ariaLabel: "Type the repository name", autocomplete: "off", spellcheck: false });
    const gone = el("button", { type: "button", className: "gbtn danger-fill big", text: "Delete forever", disabled: true, onclick: async () => {
      if (typed.value.trim() !== full) return;
      gone.disabled = true;
      try { await host.data.remove(p.repo); host.toast(`Deleted ${full}`); host.go(to.home()); }
      catch (e) { host.fail(e); gone.disabled = false; }
    } });
    typed.addEventListener("input", () => { gone.disabled = typed.value.trim() !== full; });
    const confirm = el("div", { className: "confirm", hidden: true },
      el("label", {}, el("span", { className: "label", text: `Type ${full} to delete it and all its history` }), typed),
      el("div", { className: "buttons" }, gone, el("button", { type: "button", className: "gbtn big", text: "Keep it", onclick: () => { confirm.hidden = true; ask.hidden = false; typed.value = ""; gone.disabled = true; } })));
    const ask = el("button", { type: "button", className: "gbtn big danger", onclick: () => { confirm.hidden = false; ask.hidden = true; typed.focus(); } }, icon("trash", 16), el("span", { text: "Delete" }));
    main.append(
      el("section", { className: "card set" }, el("h2", { text: "Name" }), el("div", { className: "row" }, name, rename), nameSaid),
      el("section", { className: "card set inline" }, el("div", { className: "grow-row" }, el("h2", { text: "Who can see it" }), vis(repo.public)), flip),
      el("section", { className: "card set danger-zone" }, el("div", { className: "grow-row" }, el("h2", { text: "Delete this repository" }), ask), confirm));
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
    // the kept answer at once (read again if older than `again` ms), or the read
    read(key, get, again = 3000) {
      const e = all.get(key);
      if (e && "value" in e) {
        if (Date.now() - e.at > again) fetch(key, get).catch(() => {});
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
    // everything under a prefix read again the next time it is drawn
    stale(prefix = "") { for (const [k, e] of all) if (k.startsWith(prefix)) e.at = 0; },
  };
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
    tags: (o, r) => get(`${R(o, r)}/tags`),
    runs: (o, r) => get(`${R(o, r)}/runs`).then((x) => x.runs ?? []),
    releases: (o, r) => get(`${R(o, r)}/releases`).then((x) => x.releases ?? []),
    packages: (o, r) => get(`${R(o, r)}/packages`).then((x) => x.packages ?? []),
    userRepos: (o) => get(`users/${enc(o)}/repos`),
    recent: () => get("search/repos", { q: "" }).then(withFacets),
    searchRepos: (q, page) => get("search/repos", { q, page }).then(withFacets),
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
export function appData(call, me, onChange) {
  const k = kept(onChange);
  const at = (o, r, what, ...args) => `${o}/${r}\n${what}\n${JSON.stringify(args)}`;
  // a fresh look behind the kept card: storage synced and the copy brought
  // up to date, once in a while; when anything moved, every page of the
  // repository is read again behind what it shows
  const looked = new Map();
  const freshLook = (o, r) => {
    if (o !== me() || Date.now() - (looked.get(r) ?? 0) < 30000) return;
    looked.set(r, Date.now());
    call({ do: "refresh", repo: r }).then((card) => {
      const key = at(o, r, "repo");
      const before = k.peek(key);
      k.put(key, card);
      if (JSON.stringify(before) !== JSON.stringify(card)) { k.stale(`${o}/${r}\n`); k.changed(); }
    }).catch(() => {});
  };
  // a write: what it touched is read again
  const wrote = (p) => p.finally(() => { cards.clear(); k.stale(); });
  const pub = publicData((path, query = {}) => call({ do: "public", path, query: Object.fromEntries(Object.entries(query).filter(([, v]) => v !== undefined && v !== null && v !== "").map(([k, v]) => [k, String(v)])) }));
  const own = (o) => o === me();
  const pick = (o, mineFn, theirs) => (own(o) ? mineFn() : theirs());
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
  return {
    mine: () => {
      const list = k.read("\nrepos", () => call({ do: "repos" }));
      if (Date.now() - (looked.get("") ?? 0) > 30000) {
        looked.set("", Date.now());
        call({ do: "refresh" }).then((l) => {
          const before = k.peek("\nrepos");
          k.put("\nrepos", l);
          if (JSON.stringify(before) !== JSON.stringify(l)) k.changed();
        }).catch(() => {});
      }
      return list;
    },
    repo: (o, r) => {
      const v = k.read(at(o, r, "repo"), () => pick(o, () => call({ do: "repo", repo: r }), () => pub.repo(o, r)));
      freshLook(o, r);
      return v;
    },
    branches: (o, r, fresh) => (fresh ? k.readFresh : k.read)(at(o, r, "branches"), () => pick(o, () => call({ do: "branches", repo: r }), () => pub.branches(o, r))),
    tree: (o, r, ref, path) => k.read(at(o, r, "tree", ref, path), () => pick(o, () => call({ do: "tree", repo: r, ref: ref || null, path: path || null }), () => pub.tree(o, r, ref, path))),
    blob: (o, r, ref, path) => k.read(at(o, r, "blob", ref, path), () => pick(o, () => call({ do: "blob", repo: r, ref: ref || null, path }), () => pub.blob(o, r, ref, path))),
    readme: (o, r, ref) => k.read(at(o, r, "readme", ref), () => pick(o, () => call({ do: "readme", repo: r, ref: ref || null }), () => pub.readme(o, r, ref))),
    commits: (o, r, ref, path, limit, after) => k.read(at(o, r, "commits", ref, path, limit, after), () => pick(o, () => call({ do: "commits", repo: r, ref: ref || null, path: path || null, limit: limit ?? null, after: after ?? null }),
      () => pub.commits(o, r, ref, path, limit, after))),
    commit: (o, r, id) => k.read(at(o, r, "commit", id), () => pick(o, () => call({ do: "commit", repo: r, id }), () => pub.commit(o, r, id)), Infinity),
    last: (o, r, ref, path) => k.read(at(o, r, "last", ref, path), () => pick(o, () => call({ do: "last", repo: r, ref: ref || null, path: path || null }), () => pub.last(o, r, ref, path))),
    paths: (o, r, ref) => k.read(at(o, r, "paths", ref), () => pick(o, () => call({ do: "paths", repo: r, ref: ref || null }), () => pub.paths(o, r, ref))),
    userRepos: (o) => pick(o, () => k.read("\nrepos", () => call({ do: "repos" })), () => k.read(`${o}\nuserRepos`, () => pub.userRepos(o))),
    recent: () => pub.recent().catch(() => empty),
    searchRepos: (q, page) => Promise.all([call({ do: "search", q, page: page ?? 1 }), pub.searchRepos(q, page).catch(() => empty)]).then(([a, b]) => merge(a, b)),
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
    rename: (r, toName) => wrote(call({ do: "rename", repo: r, to: toName })),
    // gone from every list at once, not drawn from what was kept
    remove: (r) => wrote(call({ do: "delete", repo: r })).then((v) => { k.drop("\nrepos"); k.stale(`${me()}/${r}\n`); return v; }),
    setPublic: (r, isPublic) => wrote(call({ do: "visibility", repo: r, public: isPublic })),
    newBranch: (r, name, from) => wrote(call({ do: "newBranch", repo: r, name, from })),
    deleteBranch: (r, name) => wrote(call({ do: "deleteBranch", repo: r, name })),
    tags: (o, r) => k.read(at(o, r, "tags"), () => pick(o, () => call({ do: "tags", repo: r }), () => pub.tags(o, r))),
    runs: (o, r) => k.read(at(o, r, "runs"), () => pick(o, () => call({ do: "runs", repo: r }), () => pub.runs(o, r))),
    releases: (o, r) => k.read(at(o, r, "releases"), () => pick(o, () => call({ do: "releases", repo: r }), () => pub.releases(o, r))),
    packages: (o, r) => k.read(at(o, r, "packages"), () => pick(o, () => call({ do: "packages", repo: r }), () => pub.packages(o, r))),
    deletePackage: (r, kind, name, version) => wrote(call({ do: "packageDelete", repo: r, kind, name, version })),
    savePackage: (r, kind, name, version, file) => call({ do: "packageSave", repo: r, kind, name, version, file }),
    caches: (r) => k.read(at(me(), r, "caches"), () => call({ do: "caches", repo: r })),
    // what the repository's other tabs show, read behind the one open, so
    // moving to them is instant
    prefetch(o, r, ref) {
      const quiet = (p) => p.catch(() => {});
      for (const get of [() => this.branches(o, r), () => this.tags(o, r), () => this.runs(o, r), () => this.releases(o, r),
        () => this.tree(o, r, ref, ""), () => this.commits(o, r, ref, "", 1), () => this.readme(o, r, ref), () => this.commits(o, r, ref, "", 30)]) quiet(get());
    },
    deleteRun: (r, run) => wrote(call({ do: "runDelete", repo: r, run })),
    saveRun: (r, run, name) => call({ do: "runSave", repo: r, run, name }),
    newRelease: (r, tag, name, notes, prerelease) => wrote(call({ do: "releaseNew", repo: r, tag, name, notes, prerelease })),
    deleteRelease: (r, tag) => wrote(call({ do: "releaseDelete", repo: r, tag })),
    saveRelease: (r, tag, name) => call({ do: "releaseSave", repo: r, tag, name }),
    deleteCaches: (r, key) => wrote(call({ do: "cacheDelete", repo: r, key: key ?? null })),
    actions: (r) => call({ do: "actions", repo: r }),
    actionUpdates: (r) => call({ do: "actionUpdates", repo: r }),
    updateAction: (r, uses, toCommit) => wrote(call({ do: "actionUpdate", repo: r, uses, to: toCommit })),
    addAction: (r, uses) => wrote(call({ do: "actionAdd", repo: r, uses })),
  };
}
