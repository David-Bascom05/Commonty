// Reads a written document away from the page (open.js): its pages, a few at a
// time, and each picture when the page comes near it (paper.js).
"use strict";

import { Bad } from "./read/bytes.js";
import { docx } from "./read/docx.js";
import { serve } from "./read/given.js";
import { MOST_PIXELS } from "./read/image.js";
import { odt } from "./read/odt.js";

const papers = {};
const PART = 40_000; // letters of its pages handed over at once, so that the page is never held for long

function size(blocks) {
  let n = 0;
  for (const b of blocks) {
    n += 40;
    for (const r of b.runs ?? []) n += 20 + (r.text?.length ?? 0) + (r.box ? size(r.box) : 0);
    for (const r of b.rows ?? []) for (const c of r.cells) n += 40 + size(c.blocks);
  }
  return n;
}

// Where the file doesn't say where its pages ended their numbers aren't known:
// a line at a page's head or foot that is little else goes
function unnumbered(p) {
  const done = new Set();
  for (const page of p.pages) {
    for (const k of ["head", "foot"]) {
      const list = page[k];
      if (!list || done.has(list)) continue;
      done.add(list);
      for (let i = list.length - 1; i >= 0; i--) {
        if (!list[i].runs?.some((r) => r.field)) continue;
        p.left.add("page numbers");
        if (!list[i].runs.some((r) => r.box || r.picture !== undefined) && list[i].runs.reduce((n, r) => n + (r.text?.trim().length ?? 0), 0) <= 12) list.splice(i, 1);
      }
    }
  }
}

serve(["docx", "odt"], async ({ kind, old, now }) => {
  for (const [side, b] of [["now", now], ["old", old]]) {
    if (!b) continue;
    const p = papers[side] = await (kind === "odt" ? odt(b) : docx(b)), last = p.pages[p.pages.length - 1];
    if (!p.hinted) unnumbered(p);
    postMessage({ is: "paper", side, looks: p.looks, left: [...p.left], pages: p.pages.length, last: p.hinted ? last.no : 0 });
    let part = [], n = 0;
    for (const page of p.pages) {
      part.push(page);
      n += size(page.blocks);
      if (n < PART) continue;
      postMessage({ is: "pages", side, pages: part });
      part = [];
      n = 0;
    }
    if (part.length) postMessage({ is: "pages", side, pages: part });
    p.pages = [];
  }
  postMessage({ is: "done" });
}, async ({ side, picture, wide, high }) => {
  let bitmap = null;
  try {
    const { type, w, h, bytes } = await papers[side].bytes(picture);
    if (w * h > MOST_PIXELS) throw new Bad("This picture is too large to be shown here.");
    // no larger than it is looked at
    const by = Math.max((wide || w) / w, (high || h) / h), blob = new Blob([bytes], { type });
    bitmap = await (by < 0.8 ? createImageBitmap(blob, { resizeWidth: Math.max(1, Math.round(w * by)), resizeHeight: Math.max(1, Math.round(h * by)), resizeQuality: "medium" }) : createImageBitmap(blob));
  } catch (e) { console.warn("preview:", e.message); }
  postMessage({ is: "picture", side, picture, bitmap }, bitmap ? [bitmap] : []);
});
