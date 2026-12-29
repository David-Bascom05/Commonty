// A page saved as a file: its format, whether the pages inside it go along,
// then the system asks where, and what was saved can be opened from here
"use strict";

import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";
import { failure } from "../../kit/failure.js";
import { notIn } from "./notin.js";

const FORMATS = [{ value: "pdf", label: "PDF", line: "To read or print, the same everywhere" }, { value: "html", label: "HTML", line: "A web page, opened by any browser" },
  { value: "markdown", label: "Markdown", line: "Plain text, for another app. Pictures by their names" }];
// a database: its table, every row and column of it
const TABLE = [{ value: "csv", label: "CSV", line: "A table for a spreadsheet, with every row and column" }, ...FORMATS.slice(0, 2)];
// work shorter than this shows nothing: it would only flicker
const SOON = 500;
// closes the last "Saved": its Open is for the file saved last, so one stands at a time
let saved = null;

// What a PDF's own font lacks (emoji, other scripts, the person's own
// emoji), drawn with this system's fonts: a picture each, as high as the app
// takes it to be (pages_pdf.rs, TALL and UP). `pictureOf(file)`: an address
const EM = 96, TALL = Math.ceil(EM * 1.3);
async function drawn(signs, pictureOf) {
  const on = el("canvas", {}), to = on.getContext("2d", { alpha: false }), out = [];
  for (const [i, s] of signs.entries()) {
    // (the window goes on answering)
    if (i % 40 === 39) await new Promise((r) => { setTimeout(r); });
    const font = `${s.bold ? 700 : 400} ${EM}px Helvetica, Arial, "Liberation Sans", sans-serif`;
    let img = null;
    if (s.file) {
      const src = await pictureOf(s.file);
      if (!src) continue; // its name is there instead
      img = el("img", { src });
      try { await img.decode(); } catch { continue; } // as without one
    }
    to.font = font;
    on.width = img ? TALL : Math.max(1, Math.ceil(to.measureText(s.text).width));
    on.height = TALL;
    to.fillStyle = "white";
    to.fillRect(0, 0, on.width, TALL);
    to.fillStyle = "black";
    to.font = font; // a canvas of a new size forgets it
    if (img) {
      const by = (TALL - 8) / Math.max(img.naturalWidth, img.naturalHeight), [w, h] = [img.naturalWidth * by, img.naturalHeight * by];
      to.drawImage(img, (TALL - w) / 2, (TALL - h) / 2, w, h);
    } else to.fillText(s.text, 0, EM);
    out.push({ ...s, jpeg: on.toDataURL("image/jpeg", 0.92).split(",")[1] });
  }
  return out;
}

// The pictures in the page, as large as a printed page needs and no larger.
// `sourceOf(p)`: an address of one. One that does not open is left out: its
// name stands there, and the person is told
const MOST = 1600;
async function pictured(list, sourceOf) {
  const out = [];
  for (const p of list) {
    try {
      const img = el("img", { crossOrigin: "anonymous", src: await sourceOf(p) });
      await img.decode();
      const by = Math.min(1, MOST / Math.max(img.naturalWidth, img.naturalHeight));
      const on = el("canvas", { width: Math.max(1, Math.round(img.naturalWidth * by)), height: Math.max(1, Math.round(img.naturalHeight * by)) });
      const to = on.getContext("2d");
      // (a JPEG has no see-through: the paper is behind it)
      if (!p.small) { to.fillStyle = "white"; to.fillRect(0, 0, on.width, on.height); }
      to.drawImage(img, 0, 0, on.width, on.height);
      const base64 = (p.small ? on.toDataURL("image/png") : on.toDataURL("image/jpeg", 0.88)).split(",")[1];
      on.width = 0; // its memory is given back now
      out.push({ key: p.key, base64 });
    } catch { /* counted by who asked */ }
  }
  return out;
}

// ask: the `pages` command; ready(): what is typed is with the app; `inside`:
// how many pages stand in this one; namesOf(devices): who wrote on them, { device: name }
export function exportPage(page, { ask, ready, fail, toast, inside, table = false, pictureOf, sourceOf, namesOf }) {
  let as = table ? "csv" : "pdf", all = false, comments = false;
  const format = el("c-choice", { cols: 1, value: as, options: table ? TABLE : FORMATS, onchange: (e) => { as = e.detail; said.hidden = table || as !== "html"; } });
  // (a comment stands beside its line: a web page has room for that)
  const said = el("c-row", { title: "With its comments", icon: "comment", hidden: true, end: el("c-toggle", { label: "With its comments", onchange: (e) => { comments = e.detail; } }) });
  const wrong = el("c-notice", { tone: "warn", hidden: true });
  const open = (what) => () => ask({ do: what }).catch(fail);
  const go = el("c-button", { label: "Export", onclick: async () => {
    if (go.disabled) return;
    go.disabled = true;
    wrong.hidden = true;
    let timer = 0;
    try {
      await ready();
      const place = await ask({ do: "export_place", page, format: as });
      if (!place.ok) return;
      timer = setTimeout(() => { go.busy = true; }, SOON);
      const want = ["markdown", "csv"].includes(as) ? { signs: [], pictures: [] } : await ask({ do: "export_signs", page, format: as, inside: all, comments: comments && as === "html" });
      const names = want.devices?.length ? await namesOf(want.devices) : {};
      const signs = await drawn(want.signs, pictureOf), pictures = await pictured(want.pictures, sourceOf);
      const lost = want.pictures.length - pictures.length;
      const r = await ask({ do: "export", page, format: as, inside: all, at: place.at, signs, pictures, comments: comments && as === "html", names });
      if (!r.ok) return;
      p.close();
      saved?.();
      saved = await toast(`Saved ${r.name}${lost ? `, without ${lost} picture${lost === 1 ? "" : "s"} that did not open` : ""}`, "long", [["Open", open("export_open")], ...(r.folder ? [["Show in folder", open("export_show")]] : [])]);
    } catch (e) {
      // (the person closed the window meanwhile: it is said all the same)
      if (!wrong.isConnected) { fail(e); return; }
      wrong.text = failure(e).text;
      wrong.hidden = false;
    } finally { clearTimeout(timer); go.busy = false; go.disabled = false; }
  } });
  const p = popup({ title: "Export", className: "pages-pop small", body: el("div", { className: "pexport" }, format,
    inside ? el("c-row", { title: "With the pages inside it", icon: "file", meta: `${inside} page${inside === 1 ? "" : "s"}, in the same file`, end: el("c-toggle", { label: "With the pages inside it", onchange: (e) => { all = e.detail; } }) }) : null, said, wrong),
  foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), go] });
}

const WHOLE = [{ value: "markdown", label: "Markdown", line: "Plain text, for another app. Tables as CSV" }, { value: "html", label: "HTML", line: "Web pages that lead to each other. Tables as CSV too" }];
// Every page there is, one zip: a folder for each section, and beside a page the
// pages inside it, its pictures and its files
export function exportAll({ ask, fail, toast }) {
  let as = "markdown", done = false;
  const format = el("c-choice", { cols: 1, value: as, options: WHOLE, onchange: (e) => { as = e.detail; } });
  const wrong = el("c-notice", { tone: "warn", hidden: true });
  const say = (text) => { wrong.text = text; wrong.hidden = false; };
  const go = el("c-button", { label: "Export", onclick: async () => {
    if (done) { p.close(); return; }
    if (go.disabled) return;
    go.disabled = true;
    wrong.hidden = true;
    try {
      const place = await ask({ do: "export_place", all: true });
      if (!place.ok) return;
      go.busy = true;
      const r = await ask({ do: "export", all: true, format: as, at: place.at });
      if (!r.ok) return;
      saved?.();
      saved = await toast(`Saved ${r.name}, ${r.pages} page${r.pages === 1 ? "" : "s"}`, "long", r.folder ? [["Show in folder", () => ask({ do: "export_show" }).catch(fail)]] : null);
      const not = notIn(r);
      // (all of it is there: nothing more to say)
      if (!not) { p.close(); return; }
      if (!wrong.isConnected) { fail(not); return; }
      say(not);
      done = true;
      go.label = "Done";
    } catch (e) {
      if (!wrong.isConnected) { fail(e); return; }
      say(failure(e).text);
    } finally { go.busy = false; go.disabled = false; }
  } });
  const p = popup({ title: "Export all pages", className: "pages-pop small", body: el("div", { className: "pexport" }, format, wrong),
    foot: [el("c-button", { label: "Cancel", variant: "quiet", onclick: () => p.close() }), go] });
}
