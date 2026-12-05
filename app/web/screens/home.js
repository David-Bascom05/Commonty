// Home: a greeting, one search for everything, and the apps. And the
// search's results, mail and files together
"use strict";

import { el, icon } from "../kit/dom.js";
import { invoke, status, go, when, fail } from "../app.js";
import { inOrg, hasService, spaceList } from "../space.js";

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Good evening" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

export const home = {
  frame: "app",
  service: "Commonty",
  search: false,
  render() {
    // in an organisation's space: its services only (docs/design/app.md, Spaces)
    const org = inOrg();
    const words = org ? "Search" : "Search mail and files";
    const query = el("input", { type: "search", ariaLabel: org ? words : "Search everything", placeholder: words, autocomplete: "off", autofocus: true,
      onkeydown: (e) => { if (e.key === "Enter" && query.value.trim()) go("search", { query: query.value.trim() }); } });
    const count = el("span", { className: "count", hidden: true });
    const app = (name, label, tile, to, ...extra) =>
      el("button", { type: "button", className: "app", onclick: () => go(to) },
        el("span", { className: `tile ${tile}` }, icon(name), ...extra), el("span", { text: label }));
    const apps = el("div", { className: "apps" },
      status.account && !org ? app("mail", "Mail", "", "mail", count) : null,
      hasService("files") ? app("folder", "Files", "files", "files") : null,
      hasService("git") ? app("branch", "Git", "git", "git") : null);
    if (status.account && !org) {
      invoke("mail", { action: { do: "list", filter: { unread: true } } })
        .then((l) => { count.textContent = String(l.unread); count.hidden = l.unread === 0; })
        .catch(() => {});
    }
    // a removal of one of the account's ways someone else asked: on every device
    const asked = (status.account?.removals ?? []).filter((r) => !r.byMe);
    const byRoot = asked.some((r) => r.asker === "root");
    const warn = asked.length
      ? el("c-notice", { tone: "warn", text: byRoot
        ? `Your recovery key asked to remove ${asked.filter((r) => r.asker === "root").map((r) => r.name).join(", ")}. If this wasn't you, replace the recovery key in Settings.`
        : `Removal of ${asked.map((r) => r.name).join(", ")} asked. If this wasn't you, see Settings, Removals waiting.` })
      : null;
    return el("div", { className: "home-page" },
      warn,
      el("h1", { text: `${greeting()}, ${status.username ?? ""}` }),
      el("label", { className: "big-search" }, icon("search", 20), query),
      apps);
  },
};

// Search looks in every space; each result says which, and a filter
// narrows to one (docs/design/app.md, Spaces)
export const search = {
  frame: "app",
  service: "Commonty",
  render(p) {
    const q = (p.query ?? "").trim();
    const spaces = spaceList();
    const own = spaces[0] ?? null;
    // "all", or one space's id ("" for the person's own)
    const only = p.only ?? "all";
    const filter = spaces.length > 1
      ? el("c-tabs", { className: "where", active: only, tabs: [{ key: "all", label: "Everywhere" }, ...spaces.map((s) => ({ key: s.id ?? "", label: s.title }))] })
      : null;
    filter?.addEventListener("change", (e) => go("search", { query: q, only: e.detail }));
    const page = (...parts) => el("div", { className: "results" }, el("h1", { text: `Results for “${q}”` }), filter, ...parts);
    if (only !== "all" && only !== "") {
      // an organisation's own things: they own no files or repositories yet
      const s = spaces.find((x) => x.id === only);
      const part = (title) => el("section", { className: "sect" }, el("h2", { text: title }), el("div", { className: "card" }, el("div", { className: "empty", text: "Nothing found" })));
      return page(s?.sections.includes("files") ? part("Files") : null, s?.sections.includes("git") ? part("Git") : null);
    }
    const mailList = el("div", { className: "card" }, el("div", { className: "empty", text: "Searching…" }));
    const fileList = el("div", { className: "card" }, el("div", { className: "empty", text: "Searching…" }));
    // which space a result is from, once there is more than one
    const from = own && spaces.length > 1 ? own.title : null;
    const hit = (name, title, sub, at, onclick) => el("button", { type: "button", className: "hit", onclick },
      icon(name), el("span", { className: "what" }, el("b", { text: title }), el("span", { text: sub }), from ? el("c-badge", { text: from, tone: "grey", className: "space-of" }) : null),
      el("span", { className: "at", text: at }));
    const none = (list) => list.replaceChildren(el("div", { className: "empty", text: "Nothing found" }));
    if (status.account) {
      invoke("mail", { action: { do: "list", filter: { text: q } } }).then((l) => {
        if (!l.entries.length) return none(mailList);
        mailList.replaceChildren(...l.entries.slice(0, 50).map((m) =>
          hit("mail", m.subject || "(no subject)", m.sent ? `To ${m.to}` : m.from || m.fromAddress, when(m.received),
            () => go("mail", { open: m.id, query: q }))));
      }).catch((e) => { none(mailList); fail(e); });
    }
    invoke("list_things").then((things) => {
      const lower = q.toLowerCase();
      const found = things.filter((t) => t.name.toLowerCase().includes(lower));
      if (!found.length) return none(fileList);
      fileList.replaceChildren(...found.slice(0, 50).map((t) => {
        const cut = t.name.lastIndexOf("/");
        return hit("file", t.name.slice(cut + 1), cut > 0 ? t.name.slice(0, cut) : "Files", when(t.time, false), () => go("file", { name: t.name }));
      }));
    }).catch((e) => { none(fileList); fail(e); });
    return page(
      status.account ? el("section", { className: "sect" }, el("h2", { text: "Mail" }), mailList) : null,
      el("section", { className: "sect" }, el("h2", { text: "Files" }), fileList));
  },
};
