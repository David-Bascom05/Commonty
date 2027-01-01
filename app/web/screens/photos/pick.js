// Putting photos in albums from anywhere (photos.md, A person's own
// albums): the list to choose one from, and the strip to drop them on
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import "./parts.js";
import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, toast, fail } from "../../app.js";
import { saidUnkept, noted, thumb, ownThumbs, sharedThumbs, tileUrl, sharedTile } from "./photos.js";
import { spaceList } from "../../space.js";

const ask = (action) => invoke("photos", { action });
export const UNTITLED = "New album";
export const newId = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");

// Where photos can be put: the libraries of the person's families, which
// stand apart, then their albums and the shared ones. Each with its cover
async function targets() {
  const [mine, shared, libraries] = await Promise.all([ask({ do: "albums" }), ask({ do: "sharedList" }).catch(() => []), // no box in reach: your own albums are still offered
    Promise.all(spaceList().filter((s) => s.id && s.sections.includes("photos")).map((s) =>
      ask({ do: "sharedFamily", org: s.id }).then((l) => (l.view?.canAdd === false ? null : { key: l.album, name: s.title, family: true, count: l.view?.entries?.length, cover: l.view?.entries?.[0]?.id, tile: l.view?.entries?.[0]?.tile }), () => null)))]); // a library this device cannot say anything of is not offered
  noted(mine.filter((a) => a.cover).map((a) => ({ id: a.cover, edit: a.edit })));
  return [...libraries.filter(Boolean), ...mine.map((a) => ({ key: a.id, name: a.name, own: true, count: a.count, cover: a.cover })),
    ...shared.filter((a) => !a.family).map((a) => ({ key: a.album, name: a.name, count: a.count, cover: a.cover, tile: a.coverTile }))];
}
function coverOf(a) {
  const box = el("span", { className: "ph-to-cover" }, a.cover ? null : icon(a.family ? "team" : "photos", 20));
  if (a.cover) thumb(a.own ? ownThumbs : sharedThumbs, a.own ? tileUrl(a.cover) : sharedTile(a.key, a.cover, a.tile)).then((img) => { if (img) box.replaceChildren(img.isConnected ? img.cloneNode() : img); });
  return box;
}

// Whether all of them are in the shared album now. Its members would see what
// is blurred here, so nothing is added before the person has said so. The
// album as it is then; false when the person said no
export async function addShared(album, ids) {
  let whole = false, said;
  for (let i = 0; i < ids.length; i += 1000) {
    const add = () => ask({ do: "sharedAdd", album, ids: ids.slice(i, i + 1000), ...(whole ? { whole } : {}) });
    said = await add();
    if (said?.blurred) {
      whole = await new Promise((answer) => confirmPopup({ title: "Add without the blur?", danger: false,
        text: said.blurred === 1 ? "One of these photos has a blur. The album would show the whole photo, without the blur." : `${said.blurred} of these photos have a blur. The album would show the whole photos, without the blur.`,
        yes: "Add without the blur", onyes: () => answer(true), onclose: () => answer(false) }));
      if (!whole) return false;
      said = await add();
    }
    saidUnkept(said);
  }
  return said;
}

// Put in an album and said, with Undo for just the photos it had not before.
// `to` null makes a new one, one with `with` a new one of that family's. False
// when the person said no
export async function addTo(to, ids, name = UNTITLED) {
  const made = !to;
  if (to?.with) {
    const a = await ask({ do: "sharedNew", org: to.with, name: name || UNTITLED });
    saidUnkept(a);
    to = { key: a.album, name: a.name ?? (name || UNTITLED) };
  }
  if (made) {
    to = { key: newId(), name: name || UNTITLED, own: true };
    await ask({ do: "albumNew", album: to.key, name: to.name });
  }
  const had = new Set(made ? [] : to.own ? (await ask({ do: "albums" })).find((a) => a.id === to.key)?.items : (await ask({ do: "sharedOpen", album: to.key }))?.entries?.map((e) => e.id));
  if (to.own) for (let i = 0; i < ids.length; i += 1000) await ask({ do: "albumAdd", album: to.key, ids: ids.slice(i, i + 1000) });
  else if (await addShared(to.key, ids) === false) return false;
  const added = ids.filter((i) => !had.has(i));
  if (!added.length) { toast(`Already in ${to.name}`); return true; }
  toast(`Added to ${to.name}`, "", async () => {
    try {
      for (let i = 0; i < added.length; i += 1000) await ask({ do: to.own ? "albumRemove" : "sharedRemove", album: to.key, ids: added.slice(i, i + 1000) });
      // one made for them goes too, if nothing else was done to it
      if (made) await ask({ do: "albumDiscard", album: to.key, name: to.name });
      toast(`Taken out of ${to.name}`);
    } catch (e) { fail(e); }
  });
  return true;
}

// `share`: only where others see them, and the other ways out (share.js)
export function chooseAlbum(ids, done = () => {}, share = null) {
  let all = [], busy = false;
  const list = el("div", { className: "ph-choose" });
  const search = el("c-field", { label: "Search or name a new album" });
  const put = async (to) => {
    if (busy) return;
    busy = true;
    try { if (await addTo(to, ids, search.value.trim())) { p.close(); done(); } } catch (e) { fail(e); }
    busy = false;
  };
  const row = (a) => el("button", { type: "button", className: "ph-to", onclick: () => put(a) }, // a cover, a name and a count: the kit has no such row
    coverOf(a), el("span", { className: "name", text: a.name }), el("span", { className: "n", text: a.count?.toLocaleString() ?? "" }));
  const draw = () => {
    const typed = search.value.trim(), low = typed.toLowerCase();
    const found = all.filter((a) => a.name.toLowerCase().includes(low));
    const family = found.filter((a) => a.family), rest = found.filter((a) => !a.family);
    const fresh = typed && !all.some((a) => a.name.toLowerCase() === low), make = fresh ? `Create “${typed}”` : "New album";
    const button = (label, glyph, onclick) => el("c-button", { label, icon: glyph, variant: "secondary", full: true, onclick });
    const ways = share ? [...share.ways.map((w) => button(w.title, w.icon, () => { p.close(); w.does(); })), ...share.spaces.map((s) => button(`${make} with ${s.title}`, "plus", () => put({ with: s.id })))]
      : [button(make, "plus", () => put(null))];
    list.replaceChildren(...ways,
      ...family.map(row), ...(family.length && rest.length ? [el("hr")] : []), ...rest.map(row));
  };
  search.addEventListener("input", draw);
  const p = popup({ title: share ? "Share" : "Add to album", className: "small", body: el("div", { className: "ph-choose-body" }, search, list) });
  draw();
  targets().then((t) => { all = share ? t.filter((a) => !a.own) : t; draw(); }, fail);
}

export function edgeScroll(box, y) {
  const r = box.getBoundingClientRect();
  if (y < r.top + 56) box.scrollBy(0, -14);
  else if (y > r.bottom - 56) box.scrollBy(0, 14);
}

// the albums shown while photos are dragged; returns what was dropped on
export function dropStrip() {
  const strip = el("div", { className: "ph-drop" });
  const chip = (to, text) => {
    const c = el("div", { className: "ph-drop-to" }, to ? coverOf(to) : icon("plus", 16), el("span", { text }));
    c.to = to;
    return c;
  };
  strip.append(chip(null, "New album"));
  targets().then((t) => strip.append(...t.map((a) => chip(a, a.name))), fail);
  const count = el("span", { className: "ph-drag-count" });
  (document.getElementById("view") ?? document.body).append(strip, count);
  let over = null;
  return {
    move(e, n) {
      count.textContent = String(n);
      count.style.translate = `${e.clientX + 12}px ${e.clientY + 12}px`;
      over = document.elementFromPoint(e.clientX, e.clientY)?.closest(".ph-drop-to") ?? null;
      for (const c of strip.children) c.classList.toggle("over", c === over);
    },
    end() { strip.remove(); count.remove(); return over; },
  };
}
