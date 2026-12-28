// Getting around in Pages: search over the page, the keys for it, the pages seen
// last, and what can be done with a page from the list
"use strict";

import { el } from "../../kit/dom.js";

const SEEN = "pages-seen", WIDE = "pages-wide", MOST = 20;
const kept = (name, or) => { try { return JSON.parse(localStorage.getItem(name)) ?? or; } catch { return or; } };

// the pages seen last on this device, the newest first; only their ids are kept
export const seen = {
  list: () => kept(SEEN, []),
  add(page) { localStorage.setItem(SEEN, JSON.stringify([page, ...seen.list().filter((p) => p !== page)].slice(0, MOST))); },
};

// tree(): the pages; page(): the one shown; sign(n): its mark; go(page), ask, fail, copy(page),
// place(page, at), remove(page), rename(page, title), duplicate(page), starred(page), star(page, on), add(), back(), on(), menu
export function around(host) {
  const nameOf = (n) => n.title || "Untitled";
  const inside = (n) => { const all = host.tree(), up = []; for (let x = all.find((y) => y.id === n.parent); x; x = all.find((y) => y.id === x.parent)) up.unshift(nameOf(x)); return up.join(" / "); };

  // what is typed is looked for in the titles and the text; before that, the pages seen last
  // and then the others
  async function search() {
    const { picker } = await import("../../kit/picker.js");
    const field = document.querySelector("c-header .search") ?? document.querySelector(".pages-screen");
    const line = (n, group, hint) => ({ value: n.id, label: nameOf(n), mark: () => host.sign(n), hint, group });
    picker(field, { label: "Search pages", none: "No page matches", onpick: (page) => host.go(page), items: async (text) => {
      const all = host.tree();
      if (!text) {
        const last = seen.list().map((id) => all.find((n) => n.id === id)).filter((n) => n && n.id !== host.page());
        const rest = all.filter((n) => !n.row && n.id !== host.page() && !last.includes(n)).slice(0, Math.max(0, MOST - last.length));
        return [...last.map((n) => line(n, "Seen last", inside(n))), ...rest.map((n) => line(n, "Pages", inside(n)))];
      }
      const { hits } = await host.ask({ do: "search", query: text.slice(0, 200) });
      return hits.map((h) => [h, all.find((n) => n.id === h.id)]).filter(([, n]) => n).map(([h, n]) => line(n, null, h.snippet || inside(n)));
    } });
    document.querySelector(".c-picker")?.classList.add("pages-find");
  }

  // the list beside the page, hidden until it is asked for again
  const wide = () => kept(WIDE, false);
  function side(hide = !wide()) {
    localStorage.setItem(WIDE, JSON.stringify(hide));
    document.querySelector(".pages-screen")?.classList.toggle("wide", hide);
  }

  // Ctrl or Cmd, with Shift or not
  const KEYS = {
    k: search, p: search, n: () => host.add(), l: () => host.page() && host.copy(host.page()), "\\": () => side(),
    "[": () => host.back(), "]": () => host.on(),
    "shift+u": () => { const up = host.tree().find((n) => n.id === host.page())?.parent; if (up) host.go(up); },
  };
  document.addEventListener("keydown", (e) => {
    if (!host.active() || e.defaultPrevented || !(e.ctrlKey || e.metaKey) || e.altKey || document.querySelector(".c-popup, dialog[open]")) return;
    const does = KEYS[`${e.shiftKey ? "shift+" : ""}${e.key.toLowerCase()}`];
    if (!does) return;
    e.preventDefault();
    if (!e.repeat) Promise.resolve(does()).catch(host.fail);
  });

  async function rename(n, at) {
    const { popover } = await import("../../kit/popover.js");
    const field = el("c-field", { label: "Name", value: n.title ?? "" });
    const p = popover(at, { label: "Rename", align: "start", className: "pages-pop", body: el("form", { onsubmit: (e) => {
      e.preventDefault();
      p.close();
      host.rename(n.id, field.value.trim());
    } }, field) });
    p?.el.querySelector("input").select();
  }
  // a page's menu in the list; `at`: its row
  const fav = (n) => ({ label: host.starred(n.id) ? "Remove from Favourites" : "Add to Favourites", icon: "star", onpick: () => host.star(n.id, !host.starred(n.id)) });
  const items = (n, at) => n.reads ? [fav(n), { label: "Copy link", icon: "clip", onpick: () => host.copy(n.id) }] : [
    fav(n), "-", { label: "Rename", icon: "pen", onpick: () => rename(n, at).catch(host.fail) },
    { label: "Duplicate", icon: "copy", onpick: () => host.duplicate(n.id) },
    { label: "Copy link", icon: "clip", onpick: () => host.copy(n.id) },
    ...(n.section === "shared" ? [] : [{ label: "Move to", icon: "folder", onpick: () => host.place(n.id, at) }]),
    "-", { label: "Delete", icon: "trash", danger: true, onpick: () => host.remove(n.id) }];
  const rowOf = (id) => document.querySelector(`.pages-side .leaf[data-path="${CSS.escape(id)}"]`);
  const menuFor = (id, { at = rowOf(id), ...more } = {}) => { const n = host.tree().find((x) => x.id === id); if (n && at) host.menu(at, items(n, at), { label: nameOf(n), ...more }); };

  return { search, side, wide, menuFor };
}
