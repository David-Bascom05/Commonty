// The viewers of a file open (kinds.js): each fills `stage` with `file`
// (file.js), throws or calls `cannot` when it cannot, and may return how it
// stops
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/code.js";
import { says } from "../../kit/failure.js";
import { markdown } from "../../kit/markdown.js";
import { mountPdf, roomOf } from "../pdf/pdf.js";
import { preview } from "../preview/preview.js";
import { play } from "../video/video.js";
import { bring, saidIn, unmark } from "./found.js";
import { hasWords, isDrawn, kindOf, languageOf } from "./kinds.js";

const lastOf = (path) => path.slice(path.lastIndexOf("/") + 1);
const titleOf = (file) => file.title ?? lastOf(file.name);
const address = async (f) => { const url = await f?.(); if (!url) throw new Error("not here"); return url; };

// a picture's text lies on the picture itself, and its box is larger than that
const bytesAt = async (url) => { const r = await fetch(url); if (!r.ok) throw new Error("its bytes are not here"); return r.blob(); };
function onPicture(img, inside) {
  const at = img.parentElement, laid = el("div", { className: "fv-laid" });
  const put = () => {
    const k = Math.min(img.offsetWidth / img.naturalWidth, img.offsetHeight / img.naturalHeight), w = img.naturalWidth * k, h = img.naturalHeight * k;
    laid.style.cssText = `left:${img.offsetLeft + (img.offsetWidth - w) / 2}px;top:${img.offsetTop + (img.offsetHeight - h) / 2}px;width:${w}px;height:${h}px`;
  };
  new ResizeObserver(put).observe(img);
  at.append(laid);
  put();
  inside.over(laid, () => bytesAt(img.src), { host: at });
}

export async function picture(stage, file, _, inside) {
  const img = el("img", { className: "fv-pic", src: await address(file.picture), alt: titleOf(file) });
  await img.decode();
  stage.replaceChildren(img);
  if (inside) onPicture(img, inside);
}

export async function video(stage, file, cannot) {
  const url = await address(file.url);
  const source = new MediaSource();
  const v = el("video", { className: "fv-video", controls: true, autoplay: true, playsInline: true, src: URL.createObjectURL(source) });
  stage.replaceChildren(v);
  return play(v, source, url, cannot);
}

// all of what answers at `url`, a part at a time, or `most` of it: what is
// larger is refused, as is one that changes meanwhile
async function whole(url, most, on = () => true) {
  const parts = [];
  for (let at = 0, all = 1; on() && at < all;) {
    const r = await fetch(url, { headers: { Range: `bytes=${at}-` } });
    if (!r.ok) throw new Error((await r.text()) || "it can't be read here");
    const b = await r.arrayBuffer(), size = Number(r.headers.get("content-range")?.split("/")[1]) || at + b.byteLength;
    if (!b.byteLength || (at && size !== all)) throw new Error("it changed while it was read");
    if (size > most) throw new Error("it is too large to be shown here");
    parts.push(b); at += b.byteLength;
    all = size;
  }
  return parts;
}

// read a part at a time, then played: a song is a few megabytes
const SOUND = 300e6;
export async function audio(stage, file, cannot) {
  const url = await address(file.url);
  let a = el("audio", { controls: true });
  stage.replaceChildren(a);
  let on = true;
  const stop = () => { on = false; a.onerror = null; a.pause(); if (a.src) URL.revokeObjectURL(a.src); a.removeAttribute("src"); };
  (async () => {
    const parts = await whole(url, SOUND, () => on);
    if (!on) return;
    // what it is first, then played: told to play at once, WebKit on Linux
    // loses the first two seconds, or says it cannot play it (2.52, 2026-12-26;
    // app/tauri/src/walk.rs, FileSound)
    a = el("audio", { controls: true, preload: "metadata", onerror: () => cannot(), src: URL.createObjectURL(new Blob(parts)) });
    a.addEventListener("loadedmetadata", () => { if (on) a.play().catch(() => {}); }, { once: true }); // stopped meanwhile, or not let play by itself: its own Play is there
    stage.replaceChildren(a);
  })().catch(() => { if (on) cannot(); });
  return stop;
}

// what shared/preview draws: a 3D model, a drawing, a table, a picture. It
// says itself why it can't; with no way to the bytes here, the file's text
// where it has one, else its card
const DRAWN = 64 << 20; // as much as its readers take (preview/read/bytes.js)
export async function drawn(stage, file, _, inside) {
  const url = await file.url?.(), words = hasWords(file.name) && file.text;
  if (!url) { if (words) { await text(stage, file); return undefined; } throw new Error("not here"); }
  // the text is asked for when it is looked at
  const plain = file.plain ?? (() => {
    const at = el("div", { className: "fv-page plain" });
    file.text().then((t) => { at.textContent = t; }, (e) => says(at, e));
    return at;
  });
  // a photo too large for the page, or of a kind it can't read: as the device draws it
  const own = isDrawn(file.name) ? await file.picture?.() : null;
  const none = own ? (why) => {
    const at = el("div", { className: "fv-own" });
    at.append(el("img", { className: "fv-pic", src: own, alt: titleOf(file), onload: (e) => { if (inside) onPicture(e.currentTarget, inside); }, onerror: () => at.replaceChildren(el("div", { className: "pv-said", role: "status", text: why })) }));
    return at;
  } : undefined;
  const shapes = await file.shapes?.();
  const p = preview({ id: file.id, name: file.name, size: file.size, text: Boolean(words || file.plain), plain: words || file.plain ? plain : undefined, link: file.link, fill: true, none, found: file.found, edit: file.sheet,
    bytes: () => whole(url, DRAWN), shapes: shapes ? () => whole(shapes, DRAWN) : undefined,
    beside: file.beside ? async (path) => { const at = await file.beside(path); return at ? whole(at, DRAWN) : null; } : undefined });
  if (!p) throw new Error("not shown here");
  stage.replaceChildren(p);
  // a document is brought to its line once it is drawn; sheets and tables, of
  // which only what is in view is on the page, go there themselves
  const holds = () => Boolean(p.holds?.());
  if (inside && kindOf(file.name) === "picture") {
    const read = () => { const box = p.view?.onIt?.(); if (box) inside.over(box, async () => new Blob(await whole(url, DRAWN)), { host: box.parentElement }); };
    // one drawn a moment ago is the same one, and done
    const drew = new MutationObserver(() => { if (p.dataset.state === "done") { drew.disconnect(); read(); } });
    if (p.dataset.state === "done") read(); else drew.observe(p, { attributeFilter: ["data-state"] });
  }
  if (!file.found) return Object.assign(() => p.end(), { holds });
  const done = new MutationObserver(() => { if (p.dataset.state === "done") { done.disconnect(); bring(p, file.found); } });
  done.observe(p, { attributeFilter: ["data-state"] });
  return Object.assign(() => { done.disconnect(); unmark(); p.end(); }, { holds });
}

export async function pdf(stage, file, _, inside) {
  if (!file.pdf) throw new Error("not here");
  const shown = mountPdf(stage, { title: titleOf(file), ...(await file.pdf(roomOf(stage))), saves: false, scanned: inside && ((box, at) => (box ? inside.page(box, at, stage) : inside.shut())), found: file.found && { page: file.found.page, query: saidIn(file.found) } });
  return Object.assign(() => shown.close(), { holds: shown.holds, save: shown.save });
}

const words = (file) => { if (!file.text) throw new Error("not here"); return file.text(); };
// text on the page, at the line a search found
function page(stage, file, e) {
  stage.replaceChildren(e);
  if (!file.found) return undefined;
  bring(e, file.found);
  return unmark;
}
export const text = async (stage, file) => page(stage, file, el("div", { className: "fv-page plain", text: await words(file) }));
export const code = async (stage, file) => page(stage, file, el("c-code", { className: "fv-page", text: await words(file), language: languageOf(file.name) }));
export const markdownText = async (stage, file) => page(stage, file, el("article", { className: "fv-page md" }, markdown(await words(file))));
