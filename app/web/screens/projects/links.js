// Links on an issue and a project (docs/design/projects.md, Integrations):
// pull requests, branches, repositories, Git issues, pages and files, each
// shown by its title only to those who can open it, and the pickers that
// make them. Drawn from the last answer, asked again behind
"use strict";

import { el, icon } from "../../kit/dom.js";
import { act, addLine } from "./parts.js";

let ctx = null; // { ask, picker, draw, refresh, fail, toast }
const issueLinks = new Map();
const projectLinks = new Map();
// a lock: what was read goes
export function forget() { issueLinks.clear(); projectLinks.clear(); }

export function init(c) { ctx = c; }

export async function load(place) {
  if (place.kind === "issue") issueLinks.set(place.id, await ctx.ask({ do: "issueLinks", id: place.id }));
  if (place.kind === "project") projectLinks.set(place.project, await ctx.ask({ do: "projectLinks", id: place.project }));
}

const ICON = { repo: "repo", branch: "branch", pull: "pull", gitIssue: "issue", page: "file", file: "clip", photo: "photos" };
const STATE = { open: "Open", draft: "Draft", review: "In review", merged: "Merged", closed: "Closed" };
const TONE = { open: "blue", review: "blue", merged: "green" };
const stateBadge = (s) => el("c-badge", { className: "st", tone: TONE[s] ?? "grey", text: STATE[s] ?? s });
const writes = (r) => ["write", "manage", "owner"].includes(r);
const manages = (r) => ["manage", "owner"].includes(r);

function chip(l, canEdit) {
  const title = l.number && l.open ? `${l.repo ? `${l.repo}#${l.number}` : `#${l.number}`} ${l.title}` : l.title;
  return el("span", { className: `pj-linkchip${l.open ? "" : " shut"}`, dataset: { kind: l.kind, id: l.id }, title: l.branch ? `${title} (${l.branch})` : title },
    icon(ICON[l.kind] ?? "clip", 14),
    el("span", { className: "title", text: title }),
    l.state ? stateBadge(l.state) : null,
    l.kind === "pull" && canEdit
      ? act(l.closes ? "closes" : "links", async () => { l.closes = !l.closes; ctx.draw(); try { await ctx.ask({ do: "setCloses", id: l.id, closes: l.closes }); } catch (e) { ctx.fail(e); } ctx.refresh(); }, { variant: "quiet", cls: "closes", title: "Whether merging closes the issue" })
      : (l.kind === "pull" && l.closes ? el("span", { className: "closes", text: "closes" }) : null),
    canEdit ? el("button", { type: "button", className: "x", ariaLabel: "Remove link", onclick: async () => {
      for (const m of [issueLinks, projectLinks]) for (const v of m.values()) v.links = v.links.filter((x) => x.id !== l.id);
      ctx.draw();
      try { await ctx.ask({ do: "unlink", id: l.id }); } catch (e) { ctx.fail(e); }
      ctx.refresh();
    } }, icon("x", 10)) : null);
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
  ctx.picker("Link a page or file", ctx.ask({ do: "library" }).then((ans) => ans.items.map((x) => ({ value: x, label: x.title, mark: icon(ICON[x.kind] ?? "clip", 14) }))), {
    none: "Nothing in Pages, Files or Photos to link",
    onpick: (x) => add({ from, to: x.kind === "page" ? { kind: "page", page: x.id } : { kind: "file", file: x.id, photo: x.kind === "photo" } }, { title: x.title }),
  });
}

// one Link button: what to link first, then which
function linkMenu(from, team, rung) {
  const issue = from.on === "issue" ? from.id : null;
  const opts = [
    issue ? { value: "pull", label: "Pull request", mark: icon("pull", 14) } : null,
    (issue ? writes(rung) : manages(rung)) ? { value: "repo", label: "Repository", mark: icon("repo", 14) } : null,
    issue ? { value: "gitIssue", label: "Git issue", mark: icon("issue", 14) } : null,
    { value: "library", label: "Page, file or photo", mark: icon("file", 14) },
  ].filter(Boolean);
  ctx.picker("Link", opts, {
    onpick: (v) => setTimeout(() => ({ pull: () => linkPull(issue), repo: () => linkRepo(from, team), gitIssue: () => linkGitIssue(issue), library: () => linkLibrary(from) })[v](), 0),
  });
}

export function openLinkMenu(issue, team) {
  const v = issueLinks.get(issue);
  if (v && writes(v.rung)) linkMenu({ on: "issue", id: issue }, team, v.rung);
}

export function toggleSubscribe(issue) {
  const v = issueLinks.get(issue);
  if (!v) return;
  v.subscribed = !v.subscribed;
  ctx.draw();
  ctx.ask({ do: "subscribe", issue, on: v.subscribed }).then(() => ctx.toast(v.subscribed ? "Subscribed" : "Unsubscribed"), ctx.fail);
}

// in the issue's head: follow and mute, the person's own
function mute(issue, v) {
  v.muted = !v.muted;
  ctx.draw();
  ctx.ask({ do: "mute", scope: { on: "issue", id: issue }, on: v.muted }).catch(ctx.fail);
}

// the same two in the issue's menu, all there is of them on a phone
export function issueMenu(issue) {
  const v = issueLinks.get(issue);
  return v ? [{ label: v.subscribed ? "Unsubscribe" : "Subscribe", onpick: () => toggleSubscribe(issue) }, { label: v.muted ? "Unmute" : "Mute", onpick: () => mute(issue, v) }] : [];
}

export function issueButtons(issue) {
  const v = issueLinks.get(issue);
  if (!v) return [];
  return [
    act(v.subscribed ? "Subscribed" : "Subscribe", () => toggleSubscribe(issue), { ic: "bell", cls: "pj-follow", title: "Notifications for this issue" }),
    act(v.muted ? "Muted" : "Mute", () => mute(issue, v), { ic: "mute", cls: "pj-follow" }),
  ];
}

export function issueSection(issue, team) {
  const v = issueLinks.get(issue);
  const sec = el("section", { className: "pj-subs pj-links" }, el("h3", { text: "Links" }));
  if (!v) return sec;
  const can = writes(v.rung);
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, can)),
    can ? addLine("Link", () => linkMenu({ on: "issue", id: issue }, team, v.rung)) : null));
  return sec;
}

export function projectSection(project, team) {
  const v = projectLinks.get(project);
  const sec = el("section", { className: "pj-miles pj-links" }, el("h3", { text: "Repositories and pages" }));
  if (!v) return sec;
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, l.kind === "repo" ? manages(v.rung) : writes(v.rung))),
    writes(v.rung) ? addLine("Link", () => linkMenu({ on: "project", id: project }, team, v.rung)) : null));
  if (v.pulls.length) {
    sec.append(el("h3", { text: "Pull requests" }), ...v.pulls.map((p) => el("div", { className: "pj-mile pj-pull", dataset: { kind: "pull" }, title: `${p.repo}#${p.number} ${p.title}` },
      el("span", { className: "name", text: `${p.repo}#${p.number} ${p.title}` }), stateBadge(p.state))));
  }
  sec.append(act(v.subscribed ? "Following updates" : "Follow updates", () => { v.subscribed = !v.subscribed; ctx.draw(); ctx.ask({ do: "subscribeProject", project, on: v.subscribed }).catch(ctx.fail); }, { ic: "bell", cls: "pj-follow" }));
  return sec;
}
