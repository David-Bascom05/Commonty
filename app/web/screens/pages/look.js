// The top of a page and how it looks (docs/design/pages.md, The top of a page): its cover,
// what can be added there, its font, small text, full width and the lock. For everybody
// who has the page. The favourites, which are the person's own, are in the list
"use strict";

import { el, icon } from "../../kit/dom.js";

// the app's own covers, drawn by pages.css
export const COVERS = [["dawn", "Dawn"], ["sea", "Sea"], ["meadow", "Meadow"], ["night", "Night"], ["clay", "Clay"], ["lilac", "Lilac"],
  ["sand", "Sand"], ["mist", "Mist"], ["forest", "Forest"], ["dusk", "Dusk"], ["paper", "Paper"], ["ember", "Ember"]];
const ICONS = ["🌱", "📒", "🧭", "🌊", "🍊", "🪴", "🎈", "🗺️", "🧩", "🌻", "🐢", "⛵", "🔭", "🍀", "🏔️", "🎨"];
const FONTS = [["", "Default"], ["serif", "Serif"], ["mono", "Mono"]];
const any = (list) => list[Math.floor(Math.random() * list.length)];

// page; look: as the page was read; send(edit); table: a database, which has no text of its own;
// fixed: only shown. src(file): a picture of the page; upload(), photos(pick): a picture for
// the cover, the file's name promised; popover, fail; icon(emoji), comment(): add one; locked(on)
export function pageTop({ look = {}, send, table = false, fixed = false, src, upload, photos, popover, fail, icon: sign, comment, locked }) {
  let now = { ...look }, page = null, drawn;
  const cover = el("div", { className: "pcover" });
  const put = (key, value) => {
    const to = value && key === "cover" ? JSON.stringify(value) : value || "";
    if (value) now[key] = value; else delete now[key];
    send({ do: "set_look", key, value: to === true ? "1" : to });
    draw();
  };
  const act = (label, sym, run) => el("button", { type: "button", className: "plain-btn", onclick: run }, icon(sym, 14), label); // quiet until the pointer is on it, as the page's other plain buttons
  const add = {
    icon: sign && act("Add icon", "smile", () => { sign(any(ICONS)); draw(); }),
    cover: act("Add cover", "photos", () => put("cover", { pick: any(COVERS)[0], y: 50 })),
    comment: comment && act("Add comment", "comment", comment),
  };
  const adds = el("div", { className: "ptop" }, ...(fixed ? [] : Object.values(add).filter(Boolean)));

  // another cover: one of the app's, a file, or one of the person's photos
  async function choose(at) {
    const take = async (from) => {
      try { const file = await from(); if (file) { put("cover", { file, y: 50 }); p.close(); } } catch (e) { fail(e); }
    };
    const own = el("div", { className: "pcovers" }, ...COVERS.map(([k, name]) => el("button", { type: "button", className: `pcover-${k}`, ariaLabel: name, title: name, ariaPressed: String(now.cover?.pick === k), onclick: () => { put("cover", { pick: k, y: 50 }); p.close(); } }))); // each is the cover itself
    const body = el("div", { className: "pcoverpick" }, own, el("div", { className: "pcoveracts" }, act("Upload", "upload", () => take(upload)),
      act("From Photos", "photos", async () => { const grid = await photos((from) => take(() => from)); if (grid) body.replaceChildren(grid); })));
    const p = await popover(at, { label: "Cover", align: "end", body, className: "pages-pop" });
  }

  // which part of the picture is seen: it is drawn up and down, or moved with the arrows
  function reposition() {
    const img = cover.querySelector("img"), was = now.cover.y;
    if (!img) return;
    let y = was;
    const show = (to) => { y = Math.round(Math.min(100, Math.max(0, to))); img.style.objectPosition = `50% ${y}%`; };
    const done = (keep) => { if (keep && y !== was) put("cover", { ...now.cover, y }); drawn = null; draw(); cover.querySelector(".pcoveracts button")?.focus(); };
    const said = el("span", { className: "pcoverhow", tabIndex: 0, role: "slider", ariaLabel: "Part of the picture shown", ariaValueMin: "0", ariaValueMax: "100", ariaValueNow: String(y), text: "Drag the picture to move it",
      onkeydown: (e) => {
        if (e.key === "ArrowUp" || e.key === "ArrowDown") { e.preventDefault(); show(y + (e.key === "ArrowUp" ? -5 : 5)); said.ariaValueNow = String(y); }
        if (e.key === "Enter") { e.preventDefault(); done(true); }
        if (e.key === "Escape") { e.preventDefault(); done(false); }
      } });
    cover.classList.add("moves");
    cover.querySelector(".pcoveracts").replaceChildren(act("Save position", "check", () => done(true)), act("Cancel", "x", () => done(false)));
    cover.append(said);
    img.onpointerdown = (e) => {
      e.preventDefault();
      img.setPointerCapture(e.pointerId);
      const from = e.clientY, at = y, more = Math.max(1, img.clientWidth * img.naturalHeight / img.naturalWidth - img.clientHeight);
      img.onpointermove = (m) => show(at - (m.clientY - from) / more * 100);
      img.onpointerup = img.onpointercancel = () => { img.onpointermove = null; };
    };
    said.focus();
  }

  function draw() {
    const { cover: c } = now, as = JSON.stringify(c ?? null);
    if (as !== drawn) {
      drawn = as;
      cover.hidden = !c;
      cover.className = `pcover${c?.pick ? ` pcover-${c.pick}` : ""}`;
      const acts = c && !fixed ? el("div", { className: "pcoveracts" }, act("Change cover", "photos", (e) => choose(e.currentTarget)), c.file ? act("Reposition", "arrow", reposition) : null, act("Remove", "x", () => put("cover", null))) : null;
      cover.replaceChildren(...[acts].filter(Boolean));
      // (another may have been chosen while it was fetched)
      if (c?.file) src(c.file).then((s) => { if (s && drawn === as && !cover.querySelector("img")) cover.prepend(el("img", { alt: "", draggable: false, src: s, style: `object-position: 50% ${c.y}%` })); }, () => null); // the page is there without it
    }
    add.cover.hidden = Boolean(c);
    if (!page) return;
    for (const [k, on] of [["pcovered", c], ["pserif", now.font === "serif"], ["pmono", now.font === "mono"], ["psmall", now.small], ["pwide", now.wide || table]]) page.classList.toggle(k, Boolean(on));
    if (add.icon) add.icon.hidden = !page.querySelector(".picon")?.classList.contains("none");
  }
  // a line of the page's menu that is on or off, and stays there as it is pressed
  const turn = (label, key, sym, more) => ({ label, icon: sym, on: () => Boolean(now[key]), run: () => { put(key, !now[key]); more?.(Boolean(now[key])); } });
  return {
    cover,
    // the page it is of, with what can be added there
    dress(article) { page = article; article.querySelector(".ptitle").before(adds); draw(); return article; },
    takes(next) { const was = now.lock; now = { ...next }; draw(); return Boolean(was) !== Boolean(now.lock); },
    draw,
    locked: () => Boolean(now.lock),
    unlock: () => { put("lock", false); locked(false); },
    menu: () => [
      { choice: "Font", of: FONTS, now: () => now.font ?? "", pick: (f) => put("font", f) },
      ...(table ? [] : [turn("Small text", "small", "text"), turn("Full width", "wide", "swap")]),
      { ...turn("Lock page", "lock", "lock", locked), shuts: true }, "-"],
  };
}
