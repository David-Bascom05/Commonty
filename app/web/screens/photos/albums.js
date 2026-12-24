// Albums (docs/design/photos.md, Sharing): the person's own and the shared
// ones in one grid, one album's page, and picking photos for it
"use strict";

import "../../kit/button.js";
import "../../kit/tabs.js";
import "./parts.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { ready, side, tileUrl, decoded, month, sharedTile } from "./photos.js";

const UNTITLED = "New album";
const newId = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");
const ask = (action) => invoke("photos", { action });

// a photo's own day, as its camera had it
const local = (e) => new Date((e.taken + (e.offset ?? 0) * 60) * 1000);
const day = (d, year = true) => d.toLocaleDateString(undefined, { day: "numeric", month: "short", ...(year ? { year: "numeric" } : {}), timeZone: "UTC" });
function span(from, to) {
  if (!from) return "";
  const a = local({ taken: from }), b = local({ taken: to ?? from });
  if (day(a) === day(b)) return day(a);
  return `${day(a, a.getUTCFullYear() !== b.getUTCFullYear())} – ${day(b)}`;
}
const counted = (n) => `${n.toLocaleString()} ${n === 1 ? "photo" : "photos"}`;

function picture(box, url) {
  decoded(url).then((img) => { if (img) box.prepend(img.isConnected ? img.cloneNode() : img); });
}
const button = (label, onclick, more = {}) => el("c-button", { label, size: "small", onclick, ...more });
const act = (label, name, onclick, more = {}) => el("c-icon-button", { label, icon: name, onclick, ...more });
function menu(label, options, picked, more = {}) {
  const m = el("c-menu", { label, options, value: picked, ...more });
  m.addEventListener("change", (e) => more.pick(e.detail));
  return m;
}
const empty = (text) => el("div", { className: "empty", text });

export const photoAlbums = {
  frame: "app",
  service: "Photos",
  render() {
    const t0 = performance.now();
    window.__albums = { first: -1 };
    let show = "all", sort = "recent", mine = [], shared = [];
    const grid = el("div", { className: "ph-albums" });
    const make = async () => {
      const id = newId();
      try { await ask({ do: "albumNew", album: id, name: UNTITLED }); go("photoAlbum", { album: id, fresh: true }); } catch (e) { fail(e); }
    };
    const card = (a) => {
      const cover = el("span", { className: "ph-cover" });
      if (a.shared) {
        if (a.cover) picture(cover, sharedTile(a.album, a.cover, a.coverTile));
        cover.append(el("span", { className: "ph-shared-mark", ariaLabel: "Shared" }, icon("team", 16)));
      } else if (a.cover) picture(cover, tileUrl(a.cover));
      if (window.__albums.first < 0 && a.cover) window.__albums.first = performance.now() - t0;
      return el("button", { type: "button", className: "ph-album", dataset: a.shared ? { album: a.album } : { own: a.id },
        onclick: () => (a.shared ? go("photoShared", { album: a.album }) : go("photoAlbum", { album: a.id })) },
        cover, el("span", { className: "name", text: a.name }),
        el("span", { className: "meta", text: a.shared ? `${a.count} · ${a.orgName}` : [a.count, span(a.from, a.to)].filter(Boolean).join(" · ") }));
    };
    const draw = () => {
      const list = [...(show === "shared" ? [] : mine), ...(show === "mine" ? [] : shared)];
      list.sort(sort === "name" ? (a, b) => a.name.localeCompare(b.name) : (a, b) => (b.to ?? 0) - (a.to ?? 0));
      grid.replaceChildren(...(list.length ? list.map(card) : [empty(show === "shared" ? "No shared albums" : "No albums")]));
    };
    const tabs = el("c-tabs", {});
    tabs.tabs = [{ key: "all", label: "All" }, { key: "mine", label: "Mine" }, { key: "shared", label: "Shared" }];
    tabs.active = "all";
    tabs.addEventListener("change", (e) => { show = e.detail; draw(); });
    const order = menu("Sort", [{ value: "recent", label: "Recent" }, { value: "name", label: "Name" }], "recent", { pick: (v) => { sort = v; draw(); } });
    ready().then(async () => {
      ask({ do: "albums" }).then((l) => { mine = l; draw(); }, fail);
      const theirs = (l) => { shared = l.map((a) => ({ ...a, shared: true })); draw(); };
      theirs(await ask({ do: "sharedList" }));
      ask({ do: "sharedRefresh" }).then(theirs, () => {});
    }).catch(fail);
    return el("div", { className: "ph-page" }, side("albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Albums" }), el("span", { className: "grow" }), order, act("New album", "plus", make, { variant: "primary" })),
      tabs,
      grid));
  },
};

// Picking: a click takes one, shift a run from the last, a drag (a held
// finger on a phone) paints, a day's circle takes the day
function picking(grid, changed) {
  const chosen = new Set();
  let order = [];
  let last = null, paint = null, hold = 0, moved = false;
  const tiles = () => grid.querySelectorAll(".ph-pick");
  const set = (id, on) => { if (on) chosen.add(id); else chosen.delete(id); };
  const show = () => {
    for (const t of tiles()) {
      const on = chosen.has(t.dataset.id);
      t.classList.toggle("picked", on);
      t.ariaPressed = String(on);
    }
    for (const d of grid.querySelectorAll(".ph-day")) {
      const all = [...d.querySelectorAll(".ph-pick")];
      d.querySelector(".ph-day-head").ariaPressed = String(all.length > 0 && all.every((t) => chosen.has(t.dataset.id)));
    }
    changed(chosen.size);
  };
  const run = (from, to, on) => {
    const [a, b] = [order.indexOf(from), order.indexOf(to)].sort((x, y) => x - y);
    for (const id of order.slice(a, b + 1)) set(id, on);
  };
  const under = (e) => document.elementFromPoint(e.clientX, e.clientY)?.closest(".ph-pick")?.dataset.id;
  // a drag goes from where it began to where it is: going back lets go
  const begin = (id) => { paint = { from: id, on: !chosen.has(id), before: new Set(chosen) }; };
  const over = (id) => {
    if (!paint || !id) return;
    chosen.clear();
    for (const x of paint.before) chosen.add(x);
    run(paint.from, id, paint.on);
    last = id;
    show();
  };
  grid.addEventListener("pointerdown", (e) => {
    const id = e.target.closest(".ph-pick")?.dataset.id;
    moved = false;
    if (!id || e.button !== 0 || e.shiftKey) return;
    if (e.pointerType === "mouse") begin(id);
    else hold = setTimeout(() => { begin(id); moved = true; over(id); }, 350);
  });
  grid.addEventListener("pointermove", (e) => {
    const id = under(e);
    if (!paint) { if (Math.abs(e.movementX) + Math.abs(e.movementY) > 4) clearTimeout(hold); return; }
    if (id && id !== paint.from) moved = true;
    if (moved) over(id);
  });
  const end = () => { clearTimeout(hold); paint = null; };
  grid.addEventListener("pointerup", end);
  grid.addEventListener("pointerleave", end);
  grid.addEventListener("pointercancel", end);
  grid.addEventListener("touchmove", (e) => { if (paint) e.preventDefault(); }, { passive: false });
  grid.addEventListener("dragstart", (e) => e.preventDefault());
  grid.addEventListener("click", (e) => {
    const head = e.target.closest(".ph-day-head");
    if (head) {
      const on = head.ariaPressed !== "true";
      for (const t of head.closest(".ph-day").querySelectorAll(".ph-pick")) set(t.dataset.id, on);
      show();
      return;
    }
    const id = e.target.closest(".ph-pick")?.dataset.id;
    if (!id) return;
    if (moved) { moved = false; return; }
    if (e.shiftKey && last) run(last, id, true); else set(id, !chosen.has(id));
    last = id;
    show();
  });
  return { chosen, show, ordered: (ids) => { order = ids; } };
}

const pickTile = (e) => {
  const b = el("button", { type: "button", className: "ph-sq ph-pick", ariaLabel: `Photo, ${day(local(e))}`, ariaPressed: "false", dataset: { id: e.id } },
    el("span", { className: "ph-check" }, icon("check", 14)));
  picture(b, tileUrl(e.id));
  return b;
};

export const photoAlbum = {
  frame: "app",
  service: "Photos",
  render(p) {
    const id = p.album;
    let a = null;
    let left = false;
    const main = el("main", { className: "ph-main ph-album-page" });

    const edit = async (change) => {
      try { await ask({ do: "albumEdit", album: id, ...change }); Object.assign(a, change); } catch (e) { fail(e); }
    };

    function drawAlbum(selecting = false) {
      const entries = a.entries;
      const title = el("c-inline-field", { label: "Album title", value: a.name });
      title.addEventListener("change", () => { const name = title.value.trim(); if (name) edit({ name }); else title.value = a.name; });
      const about = el("c-inline-field", { label: "Description", placeholder: "Add a description", value: a.about ?? "" });
      about.addEventListener("change", () => edit({ about: about.value.trim() }));
      const dates = entries.length ? span(Math.min(...entries.map((e) => e.taken)), Math.max(...entries.map((e) => e.taken))) : "";
      const cover = el("div", { className: "ph-album-cover" });
      const first = a.cover ?? entries[0]?.id;
      if (first) picture(cover, tileUrl(first));
      const head = el("div", { className: "ph-album-head" }, first ? cover : null,
        el("div", { className: "ph-album-words" }, el("h1", {}, title),
          el("span", { className: "ph-count", text: [dates, entries.length ? counted(entries.length) : ""].filter(Boolean).join(" · ") }), about));
      const back = act("Albums", "back", () => go("photoAlbums"));
      if (!entries.length) {
        main.replaceChildren(el("div", { className: "ph-head" }, back), head,
          el("c-button", { label: "Add photos", icon: "plus", className: "ph-add-first", onclick: drawPick }));
        return;
      }
      const sort = menu("Order", [{ value: "date", label: "By date" }, { value: "hand", label: "By hand" }], a.manual ? "hand" : "date",
        { pick: async (v) => { await edit({ manual: v === "hand" }); drawAlbum(); } });
      const grid = el("div", { className: "ph-sq-grid" });
      let tools;
      if (selecting) {
        const n = el("h2", { text: "0 selected" });
        const items = [{ value: "cover", label: "Set as cover" }, { value: "download", label: "Download" }];
        const remove = button("Remove", async () => {
          try { await ask({ do: "albumRemove", album: id, ids: [...pick.chosen] }); a.entries = entries.filter((e) => !pick.chosen.has(e.id)); drawAlbum(); } catch (e) { fail(e); }
        }, { variant: "secondary" });
        const more = menu("More", items, null, { icon: "more", pick: async (v) => {
          if (v === "download") ask({ do: "download", ids: [...pick.chosen] }).catch(fail);
          else { await edit({ cover: [...pick.chosen][0] }); drawAlbum(); }
        } });
        const pick = picking(grid, (size) => {
          n.textContent = `${size} selected`;
          remove.disabled = !size;
          items[0].disabled = size !== 1;
          items[1].disabled = !size;
        });
        grid.append(...entries.map(pickTile));
        pick.ordered(entries.map((e) => e.id));
        pick.show();
        tools = el("div", { className: "ph-head ph-pick-bar" }, act("Done", "x", () => drawAlbum()), n, el("span", { className: "grow" }), remove, more);
        main.replaceChildren(tools, grid);
        return;
      }
      for (const e of entries) {
        const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${day(local(e))}`, dataset: { id: e.id },
          onclick: () => go("photo", { view: "timeline", id: e.id, month: e.month, media: e.media }) });
        picture(b, tileUrl(e.id));
        grid.append(b);
      }
      tools = el("div", { className: "ph-head ph-album-bar" }, back, el("span", { className: "grow" }),
        button("Add photos", drawPick, { icon: "plus" }),
        act("Select", "check", () => drawAlbum(true)),
        act("Share", "invite", () => {}),
        menu("More", [{ value: "slideshow", label: "Slideshow" }, { value: "download", label: "Download" }, { value: "delete", label: "Delete album" }], null, { icon: "more", pick: () => {} }));
      main.replaceChildren(tools, head, el("div", { className: "ph-order" }, sort), grid);
    }

    async function drawPick() {
      const n = el("h2", { text: "0 selected" });
      const done = button("Add", async () => {
        done.disabled = true;
        const ids = [...pick.chosen];
        try { await ask({ do: "albumAdd", album: id, ids }); a = await ask({ do: "album", album: id }); drawAlbum(); } catch (e) { fail(e); done.disabled = false; }
      });
      done.disabled = true;
      const days = el("div", { className: "ph-days" });
      const pick = picking(days, (size) => { n.textContent = `${size} selected`; done.disabled = !size; });
      main.replaceChildren(el("div", { className: "ph-head ph-pick-bar" },
        act("Cancel", "x", () => drawAlbum()),
        n, el("span", { className: "grow" }), done), days);
      const there = new Set(a.entries.map((e) => e.id));
      const o = await ask({ do: "open", view: "timeline", dpr: devicePixelRatio });
      const order = [];
      // newest first, a month at a time as the end comes near
      let next = 0;
      const more = async () => {
        const m = o.summary[next++];
        if (!m || !days.isConnected) return false;
        const entries = next === 1 && o.first ? o.first.entries : await month("timeline", m.month, m.count);
        let box = null, was = "";
        for (const e of entries) {
          if (there.has(e.id)) continue;
          const d = local(e).toLocaleDateString(undefined, { weekday: "short", day: "numeric", month: "short", year: "numeric", timeZone: "UTC" });
          if (d !== was) {
            was = d;
            box = el("div", { className: "ph-sq-grid" });
            days.append(el("section", { className: "ph-day" },
              el("h3", {}, el("button", { type: "button", className: "ph-day-head", ariaPressed: "false" }, el("span", { className: "ph-check" }, icon("check", 14)), el("span", { text: d }))), box));
          }
          box.append(pickTile(e));
          order.push(e.id);
        }
        pick.ordered(order);
        pick.show();
        return true;
      };
      const end = el("div", { className: "ph-end" });
      main.append(end);
      let filling = false;
      const fill = async () => {
        if (filling) return;
        filling = true;
        while (end.isConnected && end.getBoundingClientRect().top < innerHeight * 2 && await more());
        filling = false;
      };
      new IntersectionObserver((s, o) => { if (!end.isConnected) o.disconnect(); else if (s.some((x) => x.isIntersecting)) fill(); }, { rootMargin: "100%" }).observe(end);
    }

    ready().then(async () => {
      a = await ask({ do: "album", album: id });
      if (left) return;
      drawAlbum();
      if (p.fresh) { const t = main.querySelector("c-inline-field"); t.focus(); t.select(); }
    }).catch(fail);
    // an album made by the plus and left as it was made goes away again
    photoAlbum.leave = () => {
      left = true;
      if (p.fresh && a && !a.entries.length && a.name === UNTITLED && !a.about) ask({ do: "albumDelete", album: id }).catch(() => {});
    };
    return el("div", { className: "ph-page" }, side("albums"), main);
  },
};
