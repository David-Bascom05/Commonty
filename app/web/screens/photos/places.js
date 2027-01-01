// Correcting where photos were taken, one or many (docs/design/photos.md,
// Dates and places: the spec): a town looked for, or a press on the map. One
// entry, from anywhere:
//   correctPlaces(ids, { done }): whether anything was changed, once it is closed
// Loaded by its first use
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { adopt } from "../../kit/style.js";
import { invoke, fail } from "../../app.js";
import { ask, counted, correct } from "./dates.js";
import { pinMap } from "./map.js";

adopt("ph-places", `
.ph-places { display: flex; flex-direction: column; gap: 12px; }
.ph-places-look { position: relative; }
.ph-places-towns { position: absolute; z-index: 2; left: 0; right: 0; top: calc(100% + 4px); max-height: 264px; overflow-y: auto; display: flex; flex-direction: column; padding: 5px; border: 1px solid var(--line); border-radius: var(--r); background: var(--paper); box-shadow: var(--shadow-pop); }
.ph-places-towns[hidden] { display: none; }
.ph-places .ph-map-wrap { min-height: 0; flex: none; }
.ph-places .ph-map { height: 300px; min-height: 0; flex: none; border-radius: var(--r); }
.ph-places-at { min-height: 22px; font-weight: 600; }
.c-popup-foot .ph-places-none { margin-right: auto; }
@media (max-width: 560px) { .ph-places .ph-map { height: 240px; } }
`);

// "Hallstatt", or where it is when no town is near
const said = (p) => (p ? p.near ?? `${p.lat.toFixed(4)}, ${p.lon.toFixed(4)}` : "");

export async function correctPlaces(ids, { done = null } = {}) {
  let first;
  // nothing moved: as they are now
  try { first = await ask("datesPlan", ids, { shift: 0 }); } catch (e) { fail(e); return false; }
  const many = ids.length > 1, was = first.first.wasPlace ?? first.last.wasPlace;
  let picked = null, asked = 0, looked = 0, soon = 0, map = null, gone = false;

  const field = el("c-field", { label: "Town or address", placeholder: "12 Main Street, Springfield" });
  const list = el("div", { className: "ph-places-towns", hidden: true });
  const at = el("div", { className: "ph-places-at", ariaLive: "polite", text: many ? "" : said(was) });
  const box = el("div", { className: "ph-map", role: "region", ariaLabel: "Map: press where it was taken" });
  const zoom = (label, text, by) => el("button", { type: "button", ariaLabel: label, text, onclick: () => map?.zoom(by) }); // the map's own, as on the Map page
  const osm = el("button", { type: "button", className: "ph-map-credit", text: "© OpenStreetMap, GeoNames", onclick: () => invoke("photos", { action: { do: "mapCopyright" } }).catch(fail) }); // as on the Map page
  const go = el("c-button", { label: "Set place", size: "small", disabled: true, onclick: () => set({ place: { lat: picked.lat, lon: picked.lon } }, "Place set on") });
  const none = first.placed ? el("c-button", { className: "ph-places-none", label: many ? "Take places away" : "Take the place away", size: "small", variant: "quiet", onclick: () => set({ place: null }, "Place taken from") }) : null;

  // `name`: as it was looked for; else the town it is near
  const pick = (p, name = null) => {
    picked = p;
    const n = ++asked;
    if (name) at.textContent = name;
    ask("datesPlan", ids, { place: p }).then((plan) => {
      if (n !== asked) return;
      if (!name) at.textContent = said(plan.first.toPlace);
      go.disabled = !plan.count;
      go.label = many && plan.count ? `Set on ${counted(plan.count)}` : "Set place";
    }, fail);
  };
  const close = () => { list.hidden = true; list.replaceChildren(); };
  const choose = (t) => { close(); field.value = t.name; map?.show(t); pick({ lat: t.lat, lon: t.lon }, [t.name, t.of].filter(Boolean).join(", ")); };
  const look = () => {
    clearTimeout(soon);
    const n = ++looked, text = field.value.trim();
    field.error = null;
    if (!text) { close(); return; }
    soon = setTimeout(() => invoke("photos", { action: { do: "towns", text } }).then((found) => {
      if (n !== looked) return;
      close();
      list.append(...found.map((t) => el("c-button", { label: [t.name, t.of].filter(Boolean).join(", "), variant: "quiet", size: "small", full: true, onclick: () => choose(t) })));
      list.hidden = !found.length;
      list.first = found[0];
      if (!found.length) field.error = "Nothing found. Press the map instead.";
    }, (e) => { if (n === looked) field.error = e; }), /[\d,]/.test(text) ? 500 : 120); // an address is looked for in the map, so once it is typed
  };
  const set = async (change, words) => {
    go.disabled = true;
    try { await correct(ids, change, words, { done, close: (any) => { made = any; p.close(); } }); } catch (e) { fail(e); go.disabled = !picked; }
  };
  field.addEventListener("input", look);
  field.addEventListener("keydown", (e) => {
    if (e.key === "Enter" && !list.hidden && list.first) { e.preventDefault(); choose(list.first); }
    else if (e.key === "ArrowDown" && !list.hidden) { e.preventDefault(); list.querySelector("button")?.focus(); }
  });
  list.addEventListener("keydown", (e) => {
    const way = { ArrowDown: 1, ArrowUp: -1 }[e.key], all = [...list.querySelectorAll("button")];
    if (way) { e.preventDefault(); (all[all.indexOf(document.activeElement) + way] ?? field).focus(); }
  });
  let over, made = false;
  const closed = new Promise((r) => { over = r; });
  const p = popup({ title: many ? `Place of ${counted(ids.length)}` : "Place", onclose: () => { gone = true; asked++; looked++; clearTimeout(soon); map?.leave(); over(made); },
    body: el("div", { className: "ph-places" }, el("div", { className: "ph-places-look" }, field, list),
      el("div", { className: "ph-map-wrap" }, box, el("div", { className: "ph-map-zoom" }, zoom("Zoom in", "+", 1), zoom("Zoom out", "−", -1)), osm), at),
    foot: [none, el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: () => p.close() }), go].filter(Boolean) });
  field.focus();
  pinMap(box, { at: picked ?? was, onpick: (q) => { close(); field.value = ""; field.error = null; pick(q); } }).then((m) => {
    if (gone) { m.leave(); return; }
    map = m;
    if (picked) m.show(picked);
  }, fail);
  return closed;
}
