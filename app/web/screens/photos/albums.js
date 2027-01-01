// Albums (docs/design/photos.md, Sharing): the person's own and the shared
// ones in one grid, one album's page, and picking photos for it
"use strict";

import "../../kit/button.js";
import "../../kit/tabs.js";
import "./parts.js";
import { iconButton } from "../../shared/photo/parts.js";
import { el, icon } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { invoke, go, fail, toast, status } from "../../app.js";
import { ready, side, tileUrl, thumb, squarePicture, ownThumbs, sharedThumbs, month, sharedTile, noted, saidUnkept } from "./photos.js";
import { linkable, copyLink } from "./linked.js";
import { UNTITLED, newId, edgeScroll, addShared } from "./pick.js";
import { slideshow } from "./show.js";
import { currentSpace } from "../../space.js";
import { searched } from "./search.js";
import { guests, waiting } from "./guests.js";

const UNDO_FOR = 12000;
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

const put = (box, img) => box.prepend(img.isConnected ? img.cloneNode() : img);
// a cover, with the few small pictures read at once (photos.js, thumb)
const picture = (from, box, url) => { thumb(from, url).then((img) => { if (img) put(box, img); }); };
// a square's, once it is near the screen
export const later = (from, box, url, done) => squarePicture(from, box, url, (img) => { put(box, img); done?.(); });
const button = (label, onclick, more = {}) => el("c-button", { label, size: "small", onclick, ...more });
const act = (label, name, onclick, className = "") => iconButton(label, name, onclick, { className: `ph-plain ${className}`.trim() });
// with `icon`, a list of things to do; without, a button naming what is picked
function menu(label, options, picked, { icon: name, pick }) {
  let now = picked;
  const said = () => options.find((o) => o.value === now)?.label ?? "";
  const host = name ? el("c-iconbutton", { label, icon: name, variant: "edge" })
    : el("c-button", { label: said(), icon: "down", variant: "secondary", size: "small" });
  const items = () => options.map((o) => ({ label: o.label, disabled: Boolean(o.disabled), checked: name ? undefined : o.value === now,
    onpick: () => { if (!name) { now = o.value; host.label = said(); } pick(o.value); } }));
  // read with the first screen that has a menu, not at the start (kit/late.js)
  import("../../kit/menu.js").then((m) => m.menuButton(host, items, { label }), fail);
  return host;
}
const empty = (text) => el("div", { className: "empty", text });

export const photoAlbums = {
  frame: "app",
  service: "Photos",
  ...searched,
  render(p) {
    const t0 = performance.now();
    window.__albums = { first: -1 };
    let show = "all", sort = "recent", mine = [], shared = [], waits = {};
    const grid = el("div", { className: "ph-albums" });
    // in a family's or an organisation's space: its albums alone
    const org = currentSpace()?.id ?? null;
    if (org) show = "shared";
    const make = async () => {
      if (org) {
        try { const v = await ask({ do: "sharedNew", org, name: UNTITLED }); saidUnkept(v); go("photoShared", { album: v.album }); } catch (e) { fail(e); }
        return;
      }
      const id = newId();
      try { await ask({ do: "albumNew", album: id, name: UNTITLED }); go("photoAlbum", { album: id, fresh: true }); } catch (e) { fail(e); }
    };
    const card = (a) => {
      const asks = waits[a.shared ? `shared/${a.album}` : `album/${a.id}`]; // others added them by its link
      const cover = el("span", { className: "ph-cover" });
      if (a.shared) {
        if (a.cover) picture(sharedThumbs, cover, sharedTile(a.album, a.cover, a.coverTile));
        cover.append(el("span", { className: "ph-shared-mark", ariaLabel: "Shared" }, icon("team", 16)));
      } else if (a.cover) { noted([{ id: a.cover, edit: a.edit }]); picture(ownThumbs, cover, tileUrl(a.cover)); }
      if (window.__albums.first < 0 && a.cover) window.__albums.first = performance.now() - t0;
      return el("button", { type: "button", className: "ph-album", dataset: a.shared ? { album: a.album } : { own: a.id }, // a whole cover is the button: the kit has no tile
        onclick: () => (a.shared ? go("photoShared", { album: a.album }) : go("photoAlbum", { album: a.id })) },
        cover, el("span", { className: "name", text: a.name }),
        el("span", { className: "meta", text: [a.count, a.shared ? a.orgName : span(a.from, a.to), asks ? `${asks} to approve` : null].filter(Boolean).join(" · ") }));
    };
    const draw = () => {
      const list = [...(show === "shared" ? [] : mine), ...(show === "mine" ? [] : shared)];
      list.sort(sort === "name" ? (a, b) => a.name.localeCompare(b.name) : (a, b) => (b.to ?? 0) - (a.to ?? 0));
      grid.replaceChildren(...(list.length ? list.map(card) : [empty(show === "shared" && !org ? "No shared albums" : "No albums")]));
    };
    const tabs = el("c-tabs", { hidden: Boolean(org) });
    tabs.tabs = [{ key: "all", label: "All" }, { key: "mine", label: "Mine" }, { key: "shared", label: "Shared" }];
    tabs.active = "all";
    tabs.addEventListener("change", (e) => { show = e.detail; draw(); });
    const order = menu("Sort", [{ value: "recent", label: "Recent" }, { value: "name", label: "Name" }], "recent", { pick: (v) => { sort = v; draw(); } });
    ready().then(async () => {
      ask({ do: "albums" }).then((l) => { mine = l; draw(); }, fail);
      waiting().then((w) => { waits = w; if (Object.keys(w).length) draw(); });
      const theirs = (l) => { shared = l.filter((a) => !a.family && (!org || a.org === org)).map((a) => ({ ...a, shared: true })); draw(); };
      theirs(await ask({ do: "sharedList" }));
      ask({ do: "sharedRefresh" }).then(theirs, () => {}); // no box in reach: the list kept here stays
    }).catch(fail);
    let undo = null;
    if (p?.deleted) {
      undo = el("div", { className: "ph-undo", role: "status" }, el("span", { text: `${p.deleted.name} deleted` }),
        button("Undo", async () => {
          try { await ask({ do: "albumRestore", album: p.deleted.id }); undo.remove(); mine = await ask({ do: "albums" }); draw(); } catch (e) { fail(e); }
        }, { variant: "secondary" }));
      setTimeout(() => undo.remove(), UNDO_FOR);
    }
    return el("div", { className: "ph-page" }, side("albums"), el("main", { className: "ph-main" },
      el("div", { className: "ph-head" }, el("h1", { text: "Albums" }), el("span", { className: "grow" }), order, act("New album", "plus", make, "ph-primary")),
      tabs,
      grid,
      undo));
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
    if (moved) { over(id); edgeScroll(document.getElementById("view"), e.clientY); }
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
  const b = el("button", { type: "button", className: "ph-sq ph-pick", ariaLabel: `Photo, ${day(local(e))}`, ariaPressed: "false", dataset: { id: e.id } }, // a whole picture is the button: the kit has no tile
    el("span", { className: "ph-check" }, icon("check", 14)));
  later(ownThumbs, b, tileUrl(e.id));
  return b;
};

// The person's own library to pick from, those `there` left out: a month at
// a time, newest first, in `main`
export async function picker(main, there, { cancel, add }) {
  const n = el("h2", { text: "0 selected" });
  const done = button("Add", async () => {
    done.disabled = true;
    try { await add([...pick.chosen]); } catch (e) { fail(e); }
    done.disabled = !pick.chosen.size;
  });
  done.disabled = true;
  const days = el("div", { className: "ph-days" });
  const pick = picking(days, (size) => { n.textContent = `${size} selected`; done.disabled = !size; });
  main.replaceChildren(el("div", { className: "ph-head ph-pick-bar" },
    act("Cancel", "x", cancel),
    n, el("span", { className: "grow" }), done), days);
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
          el("h3", {}, el("button", { type: "button", className: "ph-day-head", ariaPressed: "false" }, el("span", { className: "ph-check" }, icon("check", 14)), el("span", { text: d }))), box)); // a day’s heading that picks the day: the kit has no such part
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

// A download of several goes on behind the window: how far it is, a way to
// stop it, and at its end the files that were not saved. Followed again on
// coming back to an album
let downloading = false;
function progress(box) {
  let shown = false;
  const end = () => { downloading = false; shown = false; };
  const look = async () => {
    let s;
    try { s = await ask({ do: "downloadState" }); } catch { end(); box.replaceChildren(); return; }
    if (!box.isConnected) { shown = false; return; }
    if (s.running) {
      box.hidden = false;
      box.replaceChildren(el("span", { text: `Saving ${s.done} of ${s.total}` }), button("Stop", () => ask({ do: "downloadStop" }).catch(fail), { variant: "secondary" }));
      setTimeout(look, 500);
      return;
    }
    end();
    if (s.failed?.length) {
      box.hidden = false;
      box.replaceChildren(el("span", { className: "names", text: `Not saved: ${s.failed.join(", ")}` }), act("Close", "x", () => { box.hidden = true; }));
    } else {
      box.hidden = true;
      box.replaceChildren();
      toast(s.stopped ? `Stopped, ${s.saved} saved` : "Saved");
    }
  };
  return () => { if (downloading && !shown) { shown = true; look(); } };
}

export const photoAlbum = {
  frame: "app",
  service: "Photos",
  ...searched,
  render(p) {
    const id = p.album;
    let a = null;
    let left = false;
    // the plus made it, and nothing has been asked of it since
    let fresh = p.fresh;
    // saves what is typed in the title and description and not yet told
    let typed = () => {};
    const change = (action) => { fresh = false; return ask(action); };
    const opened = async () => { const now = await ask({ do: "album", album: id }); noted(now.entries); return now; };
    const main = el("main", { className: "ph-main ph-album-page" });
    const saving = el("div", { className: "ph-undo ph-saving", role: "status" });
    saving.hidden = true;
    const follow = progress(saving);

    // taken as done at once, so leaving meanwhile neither loses nor repeats it
    const edit = async (to) => {
      const now = a, was = Object.fromEntries(Object.keys(to).map((k) => [k, a[k]]));
      Object.assign(now, to);
      try { await change({ do: "albumEdit", album: id, ...to }); } catch (e) { Object.assign(now, was); fail(e); }
    };

    function drawAlbum(selecting = false) {
      const entries = a.entries;
      const title = el("c-inline-field", { label: "Album title", value: a.name });
      const named = () => { const name = title.value.trim(); if (name && name !== a.name) edit({ name }); else if (!name) title.value = a.name; };
      title.addEventListener("change", named);
      const about = el("c-inline-field", { label: "Description", placeholder: "Add a description", value: a.about ?? "" });
      const described = () => { const text = about.value.trim(); if (text !== (a.about ?? "")) edit({ about: text }); };
      about.addEventListener("change", described);
      typed = () => { named(); described(); };
      const dates = entries.length ? span(Math.min(...entries.map((e) => e.taken)), Math.max(...entries.map((e) => e.taken))) : "";
      const cover = el("div", { className: "ph-album-cover" });
      const first = a.cover ?? entries[0]?.id;
      if (first) picture(ownThumbs, cover, tileUrl(first));
      const head = el("div", { className: "ph-album-head" }, first ? cover : null,
        el("div", { className: "ph-album-words" }, el("h1", {}, title),
          el("span", { className: "ph-count", text: [dates, entries.length ? counted(entries.length) : ""].filter(Boolean).join(" · ") }), about));
      const back = act("Albums", "back", () => go("photoAlbums"));
      // what others added by its link waits for the person
      const asks = selecting ? null : guests(`album/${id}`, async () => { try { a = await opened(); if (!left) drawAlbum(); } catch (e) { fail(e); } });
      if (!entries.length) {
        main.replaceChildren(el("div", { className: "ph-head" }, back), head, asks,
          el("c-button", { label: "Add photos", icon: "plus", className: "ph-add-first", onclick: drawPick }));
        return;
      }
      const sort = menu("Order", [{ value: "date", label: "By date" }, { value: "hand", label: "By hand" }], a.manual ? "hand" : "date",
        { pick: async (v) => { await edit({ manual: v === "hand" }); drawAlbum(); } });
      const grid = el("div", { className: `ph-sq-grid${a.manual && !selecting ? " ph-by-hand" : ""}` });
      let tools;
      if (selecting) {
        const n = el("h2", { text: "0 selected" });
        const items = [{ value: "cover", label: "Set as cover" }, ...(phone() ? [] : [{ value: "download", label: "Download" }])];
        const remove = button("Remove", async () => {
          try { await change({ do: "albumRemove", album: id, ids: [...pick.chosen] }); a.entries = entries.filter((e) => !pick.chosen.has(e.id)); drawAlbum(); } catch (e) { fail(e); }
        }, { variant: "secondary" });
        const more = menu("More", items, null, { icon: "more", pick: async (v) => {
          if (v === "download") download([...pick.chosen]);
          else { await edit({ cover: [...pick.chosen][0] }); drawAlbum(); }
        } });
        const pick = picking(grid, (size) => {
          n.textContent = `${size} selected`;
          remove.disabled = !size;
          items[0].disabled = size !== 1;
          if (items[1]) items[1].disabled = !size;
        });
        grid.append(...entries.map(pickTile));
        pick.ordered(entries.map((e) => e.id));
        pick.show();
        tools = el("div", { className: "ph-head ph-pick-bar" }, act("Done", "x", () => drawAlbum()), n, el("span", { className: "grow" }), remove, more);
        main.replaceChildren(tools, grid);
        return;
      }
      for (const e of entries) {
        const b = el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${day(local(e))}`, dataset: { id: e.id }, // a whole picture is the button: the kit has no tile
          // the viewer stays among this album's photos, and comes back here
          onclick: () => go("photo", { view: "timeline", id: e.id, month: e.month, media: e.media, tapped: performance.now(),
            w: e.w, h: e.h, from: { album: id, at: document.getElementById("view").scrollTop || 0 } }) });
        later(ownThumbs, b, tileUrl(e.id));
        grid.append(b);
      }
      if (a.manual) byHand(grid);
      const stills = entries.filter((e) => e.media !== 1).map((e) => e.id);
      const things = [stills.length ? { value: "slideshow", label: "Slideshow" } : null,
        phone() ? null : { value: "download", label: "Download" },
        { value: "delete", label: "Delete album" }].filter(Boolean);
      // with a family or organisation, or with anyone by a link (shared/links.js)
      const share = act("Share", "invite", () => (orgs.length ? shareAlbum(orgs, links) : copyLink([`album/${id}`])));
      let orgs = [], links = false;
      const shares = () => { share.hidden = !orgs.length && !links; };
      const linked = (on) => { links = on; shares(); };
      linked(linkable(linked));
      invoke("org", { action: { do: "list" } }).then((l) => {
        orgs = l.filter((o) => !o.error && o.sections?.includes("photos"));
        shares();
      }, () => {}); // no organisation to share with: nothing is offered
      tools = el("div", { className: "ph-head ph-album-bar" }, back, el("span", { className: "grow" }),
        button("Add photos", drawPick, { icon: "plus" }),
        act("Select", "check", () => drawAlbum(true)),
        share,
        menu("More", things, null, { icon: "more", pick: (v) => {
          if (v === "slideshow") slideshow(stills);
          else if (v === "download") download(entries.map((e) => e.id));
          else remove();
        } }));
      main.replaceChildren(tools, head, asks, el("div", { className: "ph-order" }, sort), grid);
    }

    const phone = () => Boolean(status?.canScan);
    const download = (ids) => ask({ do: "download", ids }).then((r) => { if (r?.saved) { downloading = true; follow(); } }, fail);
    const remove = async () => {
      try {
        const name = a.name;
        await ask({ do: "albumDelete", album: id });
        a = null;
        go("photoAlbums", { deleted: { id, name } });
      } catch (e) { fail(e); }
    };

    // Shared from here: the album moves to the family's or organisation's,
    // and only once every photo is in it is the person's own one deleted
    let theirs = null;
    function shareAlbum(orgs, links) {
      const to = async (org) => {
        p2.close();
        try {
          if (!theirs) {
            const made = await change({ do: "sharedNew", org: org.id, name: a.name });
            saidUnkept(made);
            theirs = made.album;
          }
          const ids = a.entries.map((e) => e.id);
          // not all of them, for the blur in one: the own album stays
          if (await addShared(theirs, ids) === false) return;
          // hidden here, or added elsewhere meanwhile: the own one stays
          if ((await change({ do: "albumDelete", album: id, shared: ids }))?.kept) toast("Your album is kept too");
          a = null;
          go("photoShared", { album: theirs });
        } catch (e) { fail(e); }
      };
      const p2 = popup({ title: "Share with", className: "small",
        body: el("div", { className: "ph-choose" }, ...orgs.map((o) => el("c-button", { label: o.title, icon: "team", variant: "quiet", full: true, onclick: () => to(o) })),
          links ? el("c-button", { label: "Anyone with a link", icon: "link", variant: "quiet", full: true, onclick: () => { p2.close(); copyLink([`album/${id}`]); } }) : null) });
    }

    // By hand: a photo is dragged where it goes (a held finger on a phone)
    function byHand(grid) {
      let drag = null, hold = 0, moved = false;
      const ids = () => [...grid.children].map((t) => t.dataset.id);
      grid.addEventListener("pointerdown", (e) => {
        const t = e.target.closest(".ph-sq");
        moved = false;
        if (!t || e.button !== 0) return;
        const from = { t, x: e.clientX, y: e.clientY, was: ids().join(), live: false };
        drag = from;
        if (e.pointerType !== "mouse") hold = setTimeout(() => { from.live = true; t.classList.add("dragged"); }, 350);
        const move = (ev) => {
          if (!from.live) {
            if (Math.hypot(ev.clientX - from.x, ev.clientY - from.y) < 8) return;
            if (ev.pointerType !== "mouse") return stop(ev);
            from.live = true;
            t.classList.add("dragged");
          }
          moved = true;
          edgeScroll(document.getElementById("view"), ev.clientY);
          const over = document.elementFromPoint(ev.clientX, ev.clientY)?.closest(".ph-sq");
          if (!over || over === t || over.parentElement !== grid) return;
          const all = [...grid.children];
          grid.insertBefore(t, all.indexOf(over) > all.indexOf(t) ? over.nextSibling : over);
        };
        const stop = async () => {
          clearTimeout(hold);
          document.removeEventListener("pointermove", move);
          document.removeEventListener("pointerup", stop);
          document.removeEventListener("pointercancel", stop);
          t.classList.remove("dragged");
          drag = null;
          const now = ids();
          if (now.join() === from.was) return;
          try {
            await change({ do: "albumOrder", album: id, ids: now });
            a.entries = now.map((x) => a.entries.find((e2) => e2.id === x));
          } catch (ev) { fail(ev); drawAlbum(); }
        };
        document.addEventListener("pointermove", move);
        document.addEventListener("pointerup", stop);
        document.addEventListener("pointercancel", stop);
      });
      grid.addEventListener("touchmove", (e) => { if (drag?.live) e.preventDefault(); }, { passive: false });
      grid.addEventListener("dragstart", (e) => e.preventDefault());
      // a drag's end is not a tap on the photo
      grid.addEventListener("click", (e) => { if (moved) { e.stopPropagation(); e.preventDefault(); moved = false; } }, true);
    }

    const drawPick = () => picker(main, new Set(a.entries.map((e) => e.id)), { cancel: () => drawAlbum(),
      add: async (ids) => { await change({ do: "albumAdd", album: id, ids }); a = await opened(); drawAlbum(); } }).catch(fail);

    ready().then(async () => {
      a = await opened();
      if (left) return;
      drawAlbum();
      if (p.at) document.getElementById("view").scrollTop = p.at;
      if (p.fresh) { const t = main.querySelector("c-inline-field"); t.focus(); t.select(); }
    }).catch(fail);
    // an album made by the plus and left as it was made goes away again
    photoAlbum.leave = () => {
      left = true;
      if (!a) return;
      typed();
      // the device checks again that it is empty and untouched
      if (fresh && !a.entries.length && a.name === UNTITLED) ask({ do: "albumDiscard", album: id, name: UNTITLED }).catch(() => {}); // left as an empty album, which the person can delete
    };
    const root = el("div", { className: "ph-page" }, side("albums"), main, saving);
    // once it is on screen
    ready().then(follow).catch(fail);
    return root;
  },
};
