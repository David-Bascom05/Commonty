// Links on an issue and a project (docs/design/projects.md, Integrations):
// pull requests, branches, repositories, Git issues, pages and files, each
// shown by its title only to those who can open it, and the pickers that
// make them. Drawn from the last answer, asked again behind
"use strict";

import { el, icon } from "../../shared/kit/dom.js";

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
const writes = (r) => ["write", "manage", "owner"].includes(r);
const manages = (r) => ["manage", "owner"].includes(r);

function chip(l, canEdit) {
  const title = l.number && l.open ? `${l.repo ? `${l.repo}#${l.number}` : `#${l.number}`} ${l.title}` : l.title;
  return el("span", { className: `pj-linkchip${l.open ? "" : " shut"}`, dataset: { kind: l.kind, id: l.id }, title: l.branch ? `${title} (${l.branch})` : title },
    icon(ICON[l.kind] ?? "clip", 14),
    el("span", { className: "title", text: title }),
    l.state ? el("span", { className: `st s-${l.state}`, text: STATE[l.state] ?? l.state }) : null,
    l.kind === "pull" && canEdit
      ? el("button", { type: "button", className: `closes${l.closes ? " on" : ""}`, ariaPressed: String(l.closes), text: l.closes ? "closes" : "links",
        title: "Whether merging closes the issue",
        onclick: async () => { l.closes = !l.closes; ctx.draw(); try { await ctx.ask({ do: "setCloses", id: l.id, closes: l.closes }); } catch (e) { ctx.fail(e); } ctx.refresh(); } })
      : (l.kind === "pull" && l.closes ? el("span", { className: "closes", text: "closes" }) : null),
    canEdit ? el("button", { type: "button", className: "x", ariaLabel: "Remove link", onclick: async () => {
      for (const m of [issueLinks, projectLinks]) for (const v of m.values()) v.links = v.links.filter((x) => x.id !== l.id);
      ctx.draw();
      try { await ctx.ask({ do: "unlink", id: l.id }); } catch (e) { ctx.fail(e); }
      ctx.refresh();
    } }, icon("x", 10)) : null);
}

async function add(a) {
  try { await ctx.ask({ do: "link", ...a }); ctx.toast("Linked"); } catch (e) { ctx.fail(e); }
  ctx.refresh();
}

export async function linkPull(issue) {
  let ans;
  try { ans = await ctx.ask({ do: "gitPulls", issue }); } catch (e) { ctx.fail(e); return; }
  if (!ans.pulls.length) { ctx.toast("Link a repository first: its pull requests show here"); return; }
  ctx.picker("Link pull request", ans.pulls.map((p, i) => ({ value: i, label: `${p.repoName}#${p.number} ${p.title}`, mark: icon("pull", 14) })), {
    onpick: (i) => {
      const p = ans.pulls[i];
      setTimeout(() => ctx.picker(`${p.repoName}#${p.number}, when it merges`, [{ value: true, label: "Close the issue" }, { value: false, label: "Only link it" }], {
        onpick: (closes) => add({ from: { on: "issue", id: issue }, to: { kind: "pull", repo: p.repo, pull: p.number }, closes }),
      }), 0);
    },
  });
}

async function linkRepo(from, team) {
  let ans;
  try { ans = await ctx.ask({ do: "gitRepos" }); } catch (e) { ctx.fail(e); return; }
  if (!ans.repos.length) { ctx.toast("No repositories you can read"); return; }
  ctx.picker("Link repository", ans.repos.map((r) => ({ value: r.id, label: r.name, mark: icon("repo", 14) })), {
    onpick: (repo) => add({ from, team, to: { kind: "repo", repo } }),
  });
}

async function linkGitIssue(issue) {
  let ans;
  try { ans = await ctx.ask({ do: "gitIssues", issue }); } catch (e) { ctx.fail(e); return; }
  if (!ans.issues.length) { ctx.toast("Link a repository first: its issues show here"); return; }
  ctx.picker("Link Git issue", ans.issues.map((g, i) => ({ value: i, label: `${g.repoName}#${g.number} ${g.title}`, mark: icon("issue", 14) })), {
    onpick: (i) => add({ from: { on: "issue", id: issue }, to: { kind: "gitIssue", repo: ans.issues[i].repo, number: ans.issues[i].number } }),
  });
}

async function linkLibrary(from) {
  let ans;
  try { ans = await ctx.ask({ do: "library" }); } catch (e) { ctx.fail(e); return; }
  if (!ans.items.length) { ctx.toast("Nothing in Pages, Files or Photos to link"); return; }
  ctx.picker("Link a page or file", ans.items.map((x) => ({ value: x, label: x.title, mark: icon(ICON[x.kind] ?? "clip", 14) })), {
    onpick: (x) => add({ from, to: x.kind === "page" ? { kind: "page", page: x.id } : { kind: "file", file: x.id, photo: x.kind === "photo" } }),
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
export function issueButtons(issue) {
  const v = issueLinks.get(issue);
  if (!v) return [];
  return [
    el("button", { type: "button", className: `pj-follow${v.subscribed ? " on" : ""}`, ariaPressed: String(v.subscribed), title: "Notifications for this issue",
      onclick: () => toggleSubscribe(issue) }, icon("bell", 14), el("span", { text: v.subscribed ? "Subscribed" : "Subscribe" })),
    el("button", { type: "button", className: `pj-follow${v.muted ? " on" : ""}`, ariaPressed: String(v.muted),
      onclick: () => { v.muted = !v.muted; ctx.draw(); ctx.ask({ do: "mute", scope: { on: "issue", id: issue }, on: v.muted }).catch(ctx.fail); } },
    icon("mute", 14), el("span", { text: v.muted ? "Muted" : "Mute" })),
  ];
}

export function issueSection(issue, team) {
  const v = issueLinks.get(issue);
  const sec = el("section", { className: "pj-subs pj-links" }, el("h3", { text: "Links" }));
  if (!v) return sec;
  const can = writes(v.rung);
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, can)),
    can ? el("button", { type: "button", className: "pj-addline", onclick: () => linkMenu({ on: "issue", id: issue }, team, v.rung) }, icon("plus", 14), el("span", { text: "Link" })) : null));
  return sec;
}

export function projectSection(project, team) {
  const v = projectLinks.get(project);
  const sec = el("section", { className: "pj-miles pj-links" }, el("h3", { text: "Repositories and pages" }));
  if (!v) return sec;
  sec.append(el("div", { className: "pj-linkchips" }, ...v.links.map((l) => chip(l, l.kind === "repo" ? manages(v.rung) : writes(v.rung))),
    writes(v.rung) ? el("button", { type: "button", className: "pj-addline", onclick: () => linkMenu({ on: "project", id: project }, team, v.rung) }, icon("plus", 14), el("span", { text: "Link" })) : null));
  if (v.pulls.length) {
    sec.append(el("h3", { text: "Pull requests" }), ...v.pulls.map((p) => el("div", { className: "pj-mile pj-pull", dataset: { kind: "pull" }, title: `${p.repo}#${p.number} ${p.title}` },
      el("span", { className: "name", text: `${p.repo}#${p.number} ${p.title}` }), el("span", { className: `pj-pr st s-${p.state}`, text: STATE[p.state] ?? p.state }))));
  }
  sec.append(el("button", { type: "button", className: `pj-follow${v.subscribed ? " on" : ""}`, ariaPressed: String(v.subscribed),
    onclick: () => { v.subscribed = !v.subscribed; ctx.draw(); ctx.ask({ do: "subscribeProject", project, on: v.subscribed }).catch(ctx.fail); } },
  icon("bell", 14), el("span", { text: v.subscribed ? "Following updates" : "Follow updates" })));
  return sec;
}
