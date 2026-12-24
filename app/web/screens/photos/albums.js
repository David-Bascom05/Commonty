// Albums (docs/design/photos.md, Sharing): the person's own and the shared
// ones in one grid, one album's page, and picking photos for it
"use strict";

import "../../kit/tabs.js";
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
const button = (label, name, onclick, className = "ph-btn") =>
  el("button", { type: "button", className, ariaLabel: label, title: label, onclick }, icon(name, 18), el("span", { className: "label", text: label }));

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
      grid.replaceChildren(...list.map(card));
    };
    const tabs = el("c-tabs", {});
    tabs.tabs = [{ key: "all", label: "All" }, { key: "mine", label: "Mine" }, { key: "shared", label: "Shared" }];
    tabs.active = "all";
    tabs.addEventListener("change", (e) => { show = e.detail; draw(); });
    const order = el("select", { className: "ph-select", ariaLabel: "Sort", onchange: () => { sort = order.value; draw(); } },
      el("option", { value: "recent", text: "Recent" }), el("option", { value: "name", text: "Name" }));
    ready().then(async () => {
      ask({ do: "albums" }).then((l) => { mine = l; draw(); }, fail);
      const theirs = (l) => { shared = l.map((a) => ({ ...a, shared: true })); draw(); };
      theirs(await ask({ do: "sharedList" }));
      ask({ do: "sharedRefresh" }).then(theirs, () => {});
    }).catch(fail);
    return el("div", { className: "ph-page" }, side("albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Albums" }), tabs, el("span", { className: "grow" }), order,
        el("button", { type: "button", className: "ph-btn primary ph-plus", ariaLabel: "New album", title: "New album", onclick: make }, icon("plus", 20))),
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
      for (const t of head.parentElement.querySelectorAll(".ph-pick")) set(t.dataset.id, on);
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
      const title = el("input", { className: "ph-title", ariaLabel: "Album title", value: a.name, maxLength: 200,
        onchange: () => { const name = title.value.trim(); if (name) edit({ name }); else title.value = a.name; },
        onkeydown: (e) => { if (e.key === "Enter") title.blur(); } });
      const about = el("input", { className: "ph-about", ariaLabel: "Description", placeholder: "Add a description", value: a.about ?? "", maxLength: 500,
        onchange: () => edit({ about: about.value.trim() }) });
      const dates = entries.length ? span(Math.min(...entries.map((e) => e.taken)), Math.max(...entries.map((e) => e.taken))) : "";
      const cover = el("div", { className: "ph-album-cover" });
      const first = a.cover ?? entries[0]?.id;
      if (first) picture(cover, tileUrl(first));
      const head = el("div", { className: "ph-album-head" }, first ? cover : null,
        el("div", { className: "ph-album-words" }, title,
          el("span", { className: "ph-count", text: [dates, entries.length ? counted(entries.length) : ""].filter(Boolean).join(" · ") }), about));
      const back = el("button", { type: "button", className: "ph-btn icon-only", ariaLabel: "Albums", onclick: () => go("photoAlbums") }, icon("back", 20));
      if (!entries.length) {
        main.replaceChildren(el("div", { className: "ph-head" }, back), head,
          button("Add photos", "plus", drawPick, "ph-btn primary ph-add-first"));
        return;
      }
      const sort = el("select", { className: "ph-select", ariaLabel: "Order", onchange: async () => { await edit({ manual: sort.value === "hand" }); drawAlbum(); } },
        el("option", { value: "date", text: "By date" }), el("option", { value: "hand", text: "By hand" }));
      sort.value = a.manual ? "hand" : "date";
      const grid = el("div", { className: "ph-sq-grid" });
      let tools;
      if (selecting) {
        const n = el("h2", { text: "0 selected" });
        const act = [
          button("Set as cover", "photos", async () => { await edit({ cover: [...pick.chosen][0] }); drawAlbum(); }),
          button("Download", "down", () => ask({ do: "download", ids: [...pick.chosen] }).catch(fail)),
          button("Remove", "x", async () => {
            try { await ask({ do: "albumRemove", album: id, ids: [...pick.chosen] }); a.entries = entries.filter((e) => !pick.chosen.has(e.id)); drawAlbum(); } catch (e) { fail(e); }
          }),
        ];
        const pick = picking(grid, (size) => {
          n.textContent = `${size} selected`;
          for (const b of act) b.disabled = !size;
          act[0].disabled = size !== 1;
        });
        grid.append(...entries.map(pickTile));
        pick.ordered(entries.map((e) => e.id));
        pick.show();
        tools = el("div", { className: "ph-head ph-pick-bar" }, el("button", { type: "button", className: "ph-btn icon-only", ariaLabel: "Done", onclick: () => drawAlbum() }, icon("x", 18)),
          n, el("span", { className: "grow" }), ...act);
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
        button("Add photos", "plus", drawPick, "ph-btn primary"),
        button("Select", "check", () => drawAlbum(true)),
        button("Slideshow", "play", () => {}),
        button("Share", "invite", () => {}),
        button("Download", "down", () => {}),
        button("Delete album", "trash", () => {}));
      main.replaceChildren(tools, head, el("div", { className: "ph-order" }, sort), grid);
    }

    async function drawPick() {
      const n = el("h2", { text: "0 selected" });
      const done = el("button", { type: "button", className: "ph-btn primary", text: "Add", disabled: true, onclick: async () => {
        done.disabled = true;
        const ids = [...pick.chosen];
        try { await ask({ do: "albumAdd", album: id, ids }); a = await ask({ do: "album", album: id }); drawAlbum(); } catch (e) { fail(e); done.disabled = false; }
      } });
      const days = el("div", { className: "ph-days" });
      const pick = picking(days, (size) => { n.textContent = `${size} selected`; done.disabled = !size; });
      main.replaceChildren(el("div", { className: "ph-head ph-pick-bar" },
        el("button", { type: "button", className: "ph-btn icon-only", ariaLabel: "Cancel", onclick: () => drawAlbum() }, icon("x", 18)),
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
              el("button", { type: "button", className: "ph-day-head", ariaPressed: "false" }, el("span", { className: "ph-check" }, icon("check", 14)), el("span", { text: d })), box));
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
      if (p.fresh) { const t = main.querySelector(".ph-title"); t.focus(); t.select(); }
    }).catch(fail);
    // an album made by the plus and left as it was made goes away again
    photoAlbum.leave = () => {
      left = true;
      if (p.fresh && a && !a.entries.length && a.name === UNTITLED && !a.about) ask({ do: "albumDelete", album: id }).catch(() => {});
    };
    return el("div", { className: "ph-page" }, side("albums"), main);
  },
};
