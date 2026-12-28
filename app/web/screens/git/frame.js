// The row every Git page has under the header: back to where one came from,
// the repositories, one's own profile, notifications, settings, and a jump to a
// repository, a file or a page (docs/design/git.md, Pages)
"use strict";

import { el, icon, link } from "../../kit/dom.js";
import "../../kit/button.js";
import { popup } from "../../kit/popup.js";

const MOST_HITS = 12;

// what the person hears of, shown as it comes
export function hear(host, show, failed) {
  if (host.heard) host.heard(show, failed); else host.data.notifications().then(show, failed);
}

// `places` is git.js's `to`, and `view` the page's parsed address
export function frameRow(view, host, places, parent) {
  const own = !host.web && !host.readOnly;
  // the site's own front page is no list: its list is the search with no words
  const list = host.web ? places.search("") : places.home();
  const listed = host.web ? view.view === "search" && !view.q : view.view === "home";
  const at = (name) => (view.view === name ? "page" : null);
  const unread = el("span", { className: "count", hidden: true });
  const self = host.web ? "" : host.self?.() ?? host.me();
  const back = host.back && (host.canBack?.() || parent) ? el("c-button", { label: "Back", icon: "back", variant: "quiet", size: "small", className: "back", onclick: () => host.back() }) : null;
  const row = el("nav", { className: "git-row", ariaLabel: "Git" }, back,
    link(list, { ariaLabel: "Repositories", title: "Repositories", className: "place", ariaCurrent: listed ? "page" : null }, icon("repo", 16), el("span", { text: "Repositories" })),
    host.web ? null : link(places.profile(self), { ariaLabel: "Profile", title: "Profile", className: "place", ariaCurrent: view.view === "profile" && view.owner === self ? "page" : null }, icon("person", 16), el("span", { text: "Profile" })),
    host.web ? null : link(places.notifications(), { ariaLabel: "Notifications", title: "Notifications", className: "place bell", ariaCurrent: at("notifications") }, icon("bell", 16), el("span", { text: "Notifications" }), unread),
    own ? link(places.keys(), { ariaLabel: "Settings", title: "Settings", className: "place", ariaCurrent: at("keys") }, icon("gear", 16), el("span", { text: "Settings" })) : null,
    el("span", { className: "grow" }),
    el("button", { type: "button", className: "gbtn quiet jump", ariaLabel: "Jump to", ariaHasPopup: "dialog", onclick: () => jump(view, host, places) }, // the kit has no button that shows its shortcut
      icon("search", 14), el("span", { text: "Jump to" }), el("kbd", { text: "Ctrl K" })));
  if (!host.web) {
    const count = (n) => { unread.textContent = n.unread > 99 ? "99+" : String(n.unread); unread.hidden = !n.unread; };
    const look = () => hear(host, count, () => {}); // only a count; the Notifications page says what failed
    look();
    // the app's live change feed rings it again (app.js, commonty-bell)
    const again = () => (unread.isConnected ? look() : window.removeEventListener("commonty-bell", again));
    window.addEventListener("commonty-bell", again);
  }
  return row;
}

// the pages that can be jumped to from here, as [label, address]
function pages(view, host, places) {
  const own = !host.web && !host.readOnly;
  const all = [["Repositories", host.web ? places.search("") : places.home()]];
  if (!host.web) all.push(["Profile", places.profile(host.self?.() ?? host.me())], ["Notifications", places.notifications()]);
  if (own) all.push(["Keys", places.keys()], ["Git settings: Notifications", places.account("notifications")], ["New repository", places.newRepo()]);
  const { owner: o, repo: r } = view;
  if (!r) return all;
  const tabs = [["Code", places.repo(o, r)], ["Commits", places.commits(o, r)], ["Branches", places.branches(o, r)], ["Releases", places.releases(o, r)],
    ["Packages", places.packages(o, r)], ["Actions", places.actions(o, r)]];
  if (!host.web) tabs.push(["Activity", places.activity(o, r)]);
  tabs.push(["Issues", places.issues(o, r)], ["Pull requests", places.pulls(o, r)]);
  tabs.push(["Tags", places.tags(o, r)]);
  if (host.web) tabs.push(["Contributors", places.contributors(o, r)]);
  if (own && o === host.me()) tabs.push(["Settings", places.settings(o, r)]);
  return [...tabs.map(([label, href]) => [`${r}: ${label}`, href]), ...all];
}

function jump(view, host, places) {
  if (document.querySelector(".c-popup.git-jump")) return;
  const input = el("c-search", { label: "Repository, file or page" });
  const list = el("div", { className: "git-hits" });
  let repos = [];
  let files = [];
  const draw = () => {
    const typed = (input.value ?? "").trim(); // nothing until the box is built
    const q = typed.toLowerCase();
    const fit = (all) => all.filter(([label]) => label.toLowerCase().includes(q));
    const hits = [...fit(pages(view, host, places)), ...fit(repos), ...(q ? fit(files) : [])].slice(0, MOST_HITS);
    if (q) hits.push([`Search for “${typed}”`, places.search(typed)]);
    list.replaceChildren(...hits.map(([label, href]) => link(href, { className: "git-hit", text: label })));
  };
  input.addEventListener("input", draw);
  input.addEventListener("enter", () => list.querySelector("a")?.click());
  input.onkeydown = (e) => {
    if (e.key === "ArrowDown") { e.preventDefault(); list.querySelector("a")?.focus(); }
  };
  list.onkeydown = (e) => {
    const step = { ArrowDown: "nextElementSibling", ArrowUp: "previousElementSibling" }[e.key];
    if (!step) return;
    e.preventDefault();
    (document.activeElement[step] ?? input).focus();
  };
  const box = popup({ title: "Jump to", className: "git-jump", body: el("div", {}, input, list) });
  box.el.addEventListener("go", (e) => { e.stopPropagation(); box.close(); host.go(e.detail); });
  draw();
  // the box is read when it is first asked for, not before login
  import("../../kit/search.js").then(() => input.focus(), host.fail);
  const later = (p) => p.then(draw).catch(() => {}); // suggestions only: the pages and the search still list
  later((host.web ? host.data.recent().then((h) => h.hits ?? []) : host.data.mine()).then((all) => {
    repos = all.map((x) => [`${x.owner}/${x.name}`, places.repo(x.owner, x.name)]);
  }));
  const { owner: o, repo: r, ref } = view;
  if (r) {
    const find = () => later(host.data.repo(o, r).then((info) => host.data.paths(o, r, ref || info.defaultBranch)).then((all) => {
      files = all.map((path) => [path, places.blob(o, r, ref, path)]);
      if (all.more) setTimeout(() => { if (input.isConnected) find(); }, 1000);
    }));
    find();
  }
}

// Ctrl+K, or Cmd+K, on whichever Git page shows
if (typeof document !== "undefined") {
  document.addEventListener("keydown", (e) => {
    if (e.key?.toLowerCase() !== "k" || !(e.ctrlKey || e.metaKey) || e.altKey) return;
    const button = document.querySelector(".git > .git-row .jump");
    if (button) { e.preventDefault(); button.click(); }
  });
}
