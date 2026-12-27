// Links on an issue and a project (docs/design/projects.md, Integrations):
// pull requests, branches, repositories, Git issues, pages and files, each
// shown by its title only to those who can open it, and the pickers that
// make them. Drawn from the last answer, asked again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { currentSpace, pickSpace } from "../../space.js";
import { to as gitTo } from "../git/git.js";
import { act, addLine, field } from "./parts.js";
import { PROJECT_ICONS } from "./symbols.js";

let ctx = null; // { ask, picker, draw, refresh, fail, toast, go, openSite, has }
const issueLinks = new Map();
const projectLinks = new Map();
// a lock: what was read goes
export function forget() { issueLinks.clear(); projectLinks.clear(); }

export function init(c) { ctx = c; }

export async function load(place) {
  if (place.kind === "issue") issueLinks.set(place.id, await ctx.ask({ do: "issueLinks", id: place.id }));
  if (place.kind === "project") projectLinks.set(place.project, await ctx.ask({ do: "projectLinks", id: place.project }));
}

const ICON = { repo: "repo", branch: "branch", pull: "pull", gitIssue: "issue", page: "file", file: "clip", photo: "photos", web: "globe" };
const STATE = { open: "Open", draft: "Draft", review: "In review", merged: "Merged", closed: "Closed" };
const TONE = { open: "blue", review: "blue", merged: "green" };
const stateBadge = (s) => el("c-badge", { className: "st", tone: TONE[s] ?? "grey", text: STATE[s] ?? s });
const writes = (r) => ["write", "manage", "owner"].includes(r);
const manages = (r) => ["manage", "owner"].includes(r);

// where a web page is, in short: what one with no title is called
const host = (url) => { try { const u = new URL(url); return u.host.replace(/^www\./, "") + (u.pathname === "/" ? "" : u.pathname); } catch { return url; } };
const inGit = (name, path) => { const [owner, ...repo] = name.split("/"); own("git", { to: path(owner, repo.join("/")) })(); };
// a place of the person's own, whichever space is picked
const own = (...to) => async () => { if (currentSpace()?.id) await pickSpace(null); ctx.go(...to); };

// what a press on a link opens, where the app has a place for it
function opener(l) {
  if (!l.open || l.id === "new") return null;
  if (l.kind === "web") return () => ctx.openSite(l.url);
  if (l.kind === "page") return own("pages", { page: l.ref });
  if (l.kind === "file" && l.ref) return own("file", { name: l.title });
  if (l.kind === "photo" && l.ref) return own("photo", { id: l.ref, view: "timeline" });
  if (l.kind === "repo") return () => inGit(l.title, gitTo.repo);
  if (l.kind === "pull") return () => inGit(l.repo, (o, r) => gitTo.pull(o, r, l.number));
  if (l.kind === "gitIssue") return () => inGit(l.repo, (o, r) => gitTo.issue(o, r, l.number));
  return null;
}

// what can be done to a link, behind one symbol
function tools(l, title, project) {
  const gone = async () => {
    for (const m of [issueLinks, projectLinks]) for (const v of m.values()) v.links = v.links.filter((x) => x.id !== l.id);
    ctx.draw();
    try { await ctx.ask(l.kind === "web" ? { do: "resource", project, id: l.id, deleted: true } : { do: "unlink", id: l.id }); } catch (e) { ctx.fail(e); }
    ctx.refresh();
  };
  const items = [...(l.kind === "web" ? [{ label: "Change", icon: "pen", onpick: () => webPage(project, l) }] : []), { label: "Remove", icon: "trash", danger: true, onpick: gone }];
  // (inside a chip, which the kit has not; the menu is read when it is asked for)
  const b = el("button", { type: "button", className: "x", ariaLabel: `More for ${title}`, title: "More", ariaHasPopup: "menu", ariaExpanded: "false", onclick: () => import("../../kit/menu.js").then(({ menu }) => {
    if (!b.isConnected) return;
    b.ariaExpanded = "true";
    menu(b, items, { label: title, onclose: () => { b.ariaExpanded = "false"; } });
  }, ctx.fail) }, icon("more", 14));
  return b;
}

function chip(l, canEdit, project) {
  const title = l.number && l.open ? `${l.repo ? `${l.repo}#${l.number}` : `#${l.number}`} ${l.title}` : l.kind === "file" && l.open ? l.title.split("/").pop() : l.title || host(l.url);
  const open = opener(l);
  return el("span", { className: `pj-linkchip${l.open ? "" : " shut"}`, dataset: { kind: l.kind, id: l.id }, title: l.url ?? (l.branch ? `${title} (${l.branch})` : title) },
    icon(PROJECT_ICONS.includes(l.icon) ? l.icon : ICON[l.kind] ?? "clip", 14),
    open ? el("button", { type: "button", className: "open", title: l.url ?? title, onclick: open }, el("span", { className: "title", text: title })) : // inside a chip, which the kit has not
      el("span", { className: "title", text: title }),
    l.kind === "web" && l.title ? el("span", { className: "host", text: host(l.url).split("/")[0] }) : null,
    l.state ? stateBadge(l.state) : null,
    l.kind === "pull" && canEdit
      ? act(l.closes ? "closes" : "links", async () => { l.closes = !l.closes; ctx.draw(); try { await ctx.ask({ do: "setCloses", id: l.id, closes: l.closes }); } catch (e) { ctx.fail(e); } ctx.refresh(); }, { variant: "quiet", cls: "closes", title: "Whether merging closes the issue" })
      : (l.kind === "pull" && l.closes ? el("span", { className: "closes", text: "closes" }) : null),
    canEdit && (l.kind !== "web" || l.id !== "new") ? tools(l, title, project) : null);
}

// the link among the others at once, saved behind
async function add(a, shown) {
  const v = a.from.on === "issue" ? issueLinks.get(a.from.id) : projectLinks.get(a.from.id);
  v?.links.push({ id: "new", open: true, kind: a.to.kind, closes: a.closes, ...shown });
  ctx.draw();
  try { await ctx.ask({ do: "link", ...a }); ctx.toast("Linked"); } catch (e) { ctx.fail(e); }
  ctx.refresh();
}

export function linkPull(issue) {
  ctx.picker("Link pull request", ctx.ask({ do: "gitPulls", issue }).then((ans) => ans.pulls.map((p) => ({ value: p, label: `${p.repoName}#${p.number} ${p.title}`, mark: icon("pull", 14) }))), {
    none: "Link a repository first: its pull requests show here",
    onpick: (p) => {
      setTimeout(() => ctx.picker(`${p.repoName}#${p.number}, when it merges`, [{ value: true, label: "Close the issue" }, { value: false, label: "Only link it" }], {
        onpick: (closes) => add({ from: { on: "issue", id: issue }, to: { kind: "pull", repo: p.repo, pull: p.number }, closes }, { title: p.title, repo: p.repoName, number: p.number }),
      }), 0);
    },
  });
}

function linkRepo(from, team) {
  ctx.picker("Link repository", ctx.ask({ do: "gitRepos" }).then((ans) => ans.repos.map((r) => ({ value: r, label: r.name, mark: icon("repo", 14) }))), {
    none: "No repositories you can read",
    onpick: (r) => add({ from, team, to: { kind: "repo", repo: r.id } }, { title: r.name }),
  });
}

function linkGitIssue(issue) {
  ctx.picker("Link Git issue", ctx.ask({ do: "gitIssues", issue }).then((ans) => ans.issues.map((g) => ({ value: g, label: `${g.repoName}#${g.number} ${g.title}`, mark: icon("issue", 14) }))), {
    none: "Link a repository first: its issues show here",
    onpick: (g) => add({ from: { on: "issue", id: issue }, to: { kind: "gitIssue", repo: g.repo, number: g.number } }, { title: g.title, repo: g.repoName, number: g.number }),
  });
}

function linkLibrary(from) {
  ctx.picker("Link a page or file", (text) => ctx.ask({ do: "library", text }).then((ans) => ans.items.map((x) => ({ value: x, label: x.title, mark: icon(ICON[x.kind] ?? "clip", 14) }))), {
    none: "Nothing in Pages, Files or Photos to link",
    onpick: (x) => add({ from, to: x.kind === "page" ? { kind: "page", page: x.id } : { kind: "file", file: x.id, photo: x.kind === "photo" } }, { kind: x.kind, title: x.title, ref: x.id }),
  });
}

// what this app can link: beside a web page with a project
const any = () => { const h = ctx.has(); return h.git || h.library; };

// a web page kept with a project, or one changed; refused: what was typed is
// in the window again
function webPage(project, was = {}) {
  const url = field("Address", { type: "url", value: was.url ?? "", placeholder: "https://", autofocus: true }), title = field("Title", { value: was.title ?? "" });
  // its symbol, beside its title; one this app has not stays as it is
  let sign = PROJECT_ICONS.includes(was.icon) ? was.icon : "globe";
  const mark = el("c-iconbutton", { className: "pj-link-icon", icon: sign, label: "Symbol", variant: "edge", onclick: () => import("../../kit/picker.js").then(({ picker }) => picker(mark, { label: "Symbol", value: sign, items: PROJECT_ICONS.map((n) => ({ value: n, label: n[0].toUpperCase() + n.slice(1), icon: n })), onpick: (n) => { sign = n; mark.icon = n; } }), ctx.fail) });
  const save = async () => {
    const at = url.value.trim();
    if (!at) { url.focus(); return; }
    const l = { url: /^[a-z][a-z0-9+.-]*:/iu.test(at) ? at : `https://${at}`, title: title.value.trim(), ...(sign === (was.icon || "globe") || (was.icon && sign === "globe" && !PROJECT_ICONS.includes(was.icon)) ? {} : { icon: sign }) };
    p.close();
    const v = projectLinks.get(project), held = v.links.find((x) => x.id === was.id);
    if (held) Object.assign(held, l); else v.links.unshift({ id: "new", kind: "web", open: true, ...l });
    ctx.draw();
    try { await ctx.ask({ do: "resource", project, id: was.id, ...l }); } catch (e) { ctx.fail(e); webPage(project, { ...was, ...l }); }
    ctx.refresh();
  };
  const p = popup({ title: was.id ? "Change link" : "Web page", className: "small", body: el("div", { className: "pj-form", onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); save(); } } }, url, el("div", { className: "pj-link-name" }, mark, title)),
    foot: el("c-button", { label: was.id ? "Save" : "Add", onclick: save }) });
}

// one Link button: what to link first, then which
function linkMenu(from, team, rung) {
  const issue = from.on === "issue" ? from.id : null, { git, library } = ctx.has();
  const opts = [
    issue ? null : { value: "web", label: "Web page", mark: icon("globe", 14) },
    issue && git ? { value: "pull", label: "Pull request", mark: icon("pull", 14) } : null,
    git && (issue ? writes(rung) : manages(rung)) ? { value: "repo", label: "Repository", mark: icon("repo", 14) } : null,
    issue && git ? { value: "gitIssue", label: "Git issue", mark: icon("issue", 14) } : null,
    library ? { value: "library", label: "Page, file or photo", mark: icon("file", 14) } : null,
  ].filter(Boolean);
  const run = { web: () => webPage(from.id), pull: () => linkPull(issue), repo: () => linkRepo(from, team), gitIssue: () => linkGitIssue(issue), library: () => linkLibrary(from) };
  if (opts.length === 1) { run[opts[0].value](); return; }
  ctx.picker("Link", opts, { onpick: (v) => setTimeout(run[v], 0) });
}

export function openLinkMenu(issue, team) {
  const v = issueLinks.get(issue);
  if (v && writes(v.rung) && any()) linkMenu({ on: "issue", id: issue }, team, v.rung);
}

export function toggleSubscribe(issue) {
  const v = issueLinks.get(issue);
  if (!v) return;
  v.subscribed = !v.subscribed;
  ctx.draw();
  ctx.ask({ do: "subscribe", issue, on: v.subscribed }).then(() => ctx.toast(v.subscribed ? "Subscribed" : "Unsubscribed"), ctx.fail);
}

const small = (name, label, pressed, onclick) => el("c-iconbutton", { className: "pj-follow", icon: name, label, pressed: Boolean(pressed), size: "small", onclick });

// in the issue's head: follow and mute, the person's own
export function issueButtons(issue) {
  const v = issueLinks.get(issue);
  if (!v) return [];
  return [
    small("bell", v.subscribed ? "Subscribed" : "Subscribe", v.subscribed, () => toggleSubscribe(issue)),
    small("mute", v.muted ? "Muted" : "Mute", v.muted, () => { v.muted = !v.muted; ctx.draw(); ctx.ask({ do: "mute", scope: { on: "issue", id: issue }, on: v.muted }).catch(ctx.fail); }),
  ];
}

export function issueSection(issue, team) {
  const v = issueLinks.get(issue);
  const sec = el("section", { className: "pj-subs pj-links" }, el("h3", { text: "Links" }));
  if (!v) return sec;
  const can = writes(v.rung);
  if (!v.links.length && !any()) return null;
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, can)),
    can && any() ? addLine("Link", () => linkMenu({ on: "issue", id: issue }, team, v.rung)) : null));
  return sec;
}

// what is kept with a project: web pages, and what is linked in the other apps
export function projectSection(project, team) {
  const v = projectLinks.get(project);
  const sec = el("section", { className: "pj-links pj-resources" }, el("h2", { text: "Resources" }));
  if (!v) return sec;
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, l.kind === "repo" ? manages(v.rung) : writes(v.rung), project)),
    writes(v.rung) ? addLine("Link", () => linkMenu({ on: "project", id: project }, team, v.rung)) : null));
  if (v.pulls.length) {
    sec.append(el("h3", { text: "Pull requests" }), ...v.pulls.map((p) => el("button", { type: "button", className: "pj-mile pj-pull", dataset: { kind: "pull" }, title: `${p.repo}#${p.number} ${p.title}`, onclick: () => inGit(p.repo, (o, r) => gitTo.pull(o, r, p.number)) }, // a row of the page, as a milestone's
      icon("pull", 16), el("span", { className: "name", text: `${p.repo}#${p.number} ${p.title}` }), stateBadge(p.state))));
  }
  return sec;
}

// in the project's bar: its updates followed or not
export function projectFollow(project) {
  const v = projectLinks.get(project);
  return v ? small("bell", v.subscribed ? "Following updates" : "Follow updates", v.subscribed, () => { v.subscribed = !v.subscribed; ctx.draw(); ctx.ask({ do: "subscribeProject", project, on: v.subscribed }).catch(ctx.fail); }) : null;
}
