// Home: a greeting, one search for everything, and the apps. And the
// search's results, mail and files together
"use strict";

import { el, icon } from "../kit/dom.js";
import { invoke, status, go, when, fail } from "../app.js";

function greeting() {
  const h = new Date().getHours();
  return h < 5 ? "Good evening" : h < 12 ? "Good morning" : h < 18 ? "Good afternoon" : "Good evening";
}

export const home = {
  frame: "app",
  service: "Commonty",
  search: false,
  render() {
    const query = el("input", { type: "search", ariaLabel: "Search everything", placeholder: "Search mail and files", autocomplete: "off", autofocus: true,
      onkeydown: (e) => { if (e.key === "Enter" && query.value.trim()) go("search", { query: query.value.trim() }); } });
    const count = el("span", { className: "count", hidden: true });
    const app = (name, label, tile, to, ...extra) =>
      el("button", { type: "button", className: "app", onclick: () => go(to) },
        el("span", { className: `tile ${tile}` }, icon(name), ...extra), el("span", { text: label }));
    const apps = el("div", { className: "apps" },
      status.account ? app("mail", "Mail", "", "mail", count) : null,
      app("folder", "Files", "files", "files"),
      app("branch", "Git", "git", "git"));
    if (status.account) {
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

export const search = {
  frame: "app",
  service: "Commonty",
  render(p) {
    const q = (p.query ?? "").trim();
    const mailList = el("div", { className: "card" }, el("div", { className: "empty", text: "Searching…" }));
    const fileList = el("div", { className: "card" }, el("div", { className: "empty", text: "Searching…" }));
    const hit = (name, title, sub, at, onclick) => el("button", { type: "button", className: "hit", onclick },
      icon(name), el("span", { className: "what" }, el("b", { text: title }), el("span", { text: sub })), el("span", { className: "at", text: at }));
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
    return el("div", { className: "results" },
      el("h1", { text: `Results for “${q}”` }),
      status.account ? el("section", { className: "sect" }, el("h2", { text: "Mail" }), mailList) : null,
      el("section", { className: "sect" }, el("h2", { text: "Files" }), fileList));
  },
};
