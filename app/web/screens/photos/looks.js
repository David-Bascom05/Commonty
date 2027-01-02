// What Filters asks the person (docs/design/photos.md, Filters: the spec): a
// look's name, the photo to match, and what a preset has that Photos has not.
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { popup } from "../../kit/popup.js";
import { toast } from "../../app.js";
import { month, tileUrl } from "./photos.js";

export const SIDE = 56; // a look's small picture, on the page
const ACROSS = 16; // and how many stand side by side on the device's sheet
// The sheet the device answers (photos_filters.rs), to draw from
export const readSheet = (jpeg) => createImageBitmap(new Blob([Uint8Array.from(atob(jpeg), (c) => c.charCodeAt(0))], { type: "image/jpeg" }));
// none, one the edit has that is in no list (`at`), the person's own, the app's
const inRow = (said) => [{ name: "" }, ...(said.at ? [{ name: said.at }] : []), ...said.own, ...said.looks];
// (kept in memory: WebKitGTK paints nothing of a GPU canvas put back in the page)
const paint = (at, i, sheet, of, px) => { if (sheet) at.getContext("2d", { willReadFrequently: true }).drawImage(sheet, (i % ACROSS) * of, Math.floor(i / ACROSS) * of, of, of, 0, 0, px, px); };
// One button a look. `sheet` has them `of` pixels a side, or is not there yet
export function lookTiles(said, sheet, of, px, pick) {
  return inRow(said).map((l, i) => {
    const at = el("canvas", { width: px, height: px });
    paint(at, i, sheet, of, px);
    const b = iconButton(l.name || "No look", "photos", () => pick(l.name, b), { className: "ph-look" });
    b.value = l.name;
    b.disabled = l.draws === false;
    b.replaceChildren(at, el("span", { text: l.name || "None" }));
    return b;
  });
}
// the pictures into the buttons there are; false where they are of other looks
export function paintTiles(tiles, said, sheet, of, px) {
  const all = inRow(said);
  if (tiles.length !== all.length || !all.every((l, i) => tiles[i].value === l.name)) return false;
  all.forEach((l, i) => { tiles[i].disabled = l.draws === false; paint(tiles[i].firstChild, i, sheet, of, px); });
  return true;
}

const LONGEST = 60; // photos-core, looks.rs
const PRESET = 1 << 20; // and preset.rs

// `then(name)` may refuse it: said under the field, and nothing is lost
export function askName(title, name, yes, then) {
  const field = el("c-field", { label: "Name", value: name, maxlength: LONGEST });
  const go = async () => {
    const to = field.value.trim();
    if (!to) return;
    save.disabled = true;
    try { await then(to); p.close(); } catch (e) { field.error = String(e); save.disabled = false; }
  };
  const save = el("c-button", { label: yes, onclick: go });
  field.addEventListener("keydown", (e) => { if (e.key === "Enter") { e.preventDefault(); go(); } });
  const p = popup({ title, className: "small", body: field, foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), save] });
}

// One photo of the library, newest first, a month at a time as the end comes
// near. Hidden's are not among them, and neither is the photo itself
export function askPhoto(ask, title, own, then, fail) {
  const grid = el("div", { className: "ph-sq-grid" }), end = el("div", {});
  const body = el("div", { className: "ph-one" }, grid, end);
  const p = popup({ title, body, onclose: () => seen.disconnect() });
  let next = 0, all = null, busy = false;
  const more = async () => {
    all ??= await ask({ do: "open", view: "timeline", dpr: devicePixelRatio });
    const m = all.summary[next++];
    if (!m) return false;
    const entries = next === 1 && all.first ? all.first.entries : await month("timeline", m.month, m.count);
    grid.append(...entries.filter((e) => e.id !== own && e.media !== 1).map((e) => {
      const day = new Date((e.taken + (e.offset ?? 0) * 60) * 1000).toLocaleDateString(undefined, { day: "numeric", month: "long", year: "numeric", timeZone: "UTC" });
      return el("button", { type: "button", className: "ph-sq", ariaLabel: `Photo, ${day}`, onclick: () => { p.close(); then(e.id); } }, // a whole picture is the button: the kit has no tile
        el("img", { alt: "", loading: "lazy", decoding: "async", draggable: false, src: tileUrl(e.id) }));
    }));
    return true;
  };
  const near = () => end.isConnected && end.getBoundingClientRect().top < innerHeight * 1.5;
  const fill = async () => {
    if (busy) return;
    busy = true;
    try {
      while (near() && await more());
      if (all && next >= all.summary.length && !grid.childNodes.length) end.textContent = "No other photos yet";
    } catch (e) { p.close(); fail(e); }
    busy = false;
  };
  const seen = new IntersectionObserver((s) => { if (s.some((x) => x.isIntersecting)) fill(); }, { rootMargin: "50%" });
  seen.observe(end);
}

// A Lightroom preset from the person's files; `bring(text)` has the device's answer
export function askPreset(bring, fail) {
  const file = el("input", { type: "file", accept: ".xmp", onchange: async () => { // never on the page: it opens the system's window to choose
    const f = file.files?.[0];
    if (!f) return;
    try {
      if (f.size > PRESET) throw "this preset is too large";
      const got = await bring(await f.text()), not = "It won't look the same as in Lightroom to the last shade.";
      if (!got.missing?.length) { toast(`${got.name} is in your looks. ${not}`, "long"); return; }
      const p = popup({ title: got.name, className: "small", foot: el("c-button", { label: "OK", onclick: () => p.close() }),
        body: el("p", { className: "c-popup-text", text: `Photos has nothing for these parts of the preset: ${got.missing.join(", ")}. ${not}` }) });
    } catch (e) { fail(e); }
  } });
  file.click();
}
