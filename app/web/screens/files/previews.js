// Files' files in the viewers every app shares (shared/preview): a model, a
// board, a drawing, a table. What a robot or a model names beside it is another
// of the person's own files, by its path; no other place is asked for one
"use strict";

import { el } from "../../kit/dom.js";
import { preview } from "../../shared/preview/preview.js";
import { fetched, text, words } from "./shows.js";
import { bytesOf, known, list, shapesOf } from "./store.js";

const MOST_TEXT = 1 << 20; // more words than this would hold the page
const BYTES_ONLY = /\.(stl|3mf|dwg|x_b|xmt_bin|avif|bmp|ico)$/i;

const whole = async (url) => new Blob(await fetched(url)).arrayBuffer();
// what the app's own program drew of it, or its words for why it did not
async function drawn(url) {
  const r = await fetch(url);
  if (!r.ok) throw new Error((await r.text()) || "This file can't be drawn.");
  return r.arrayBuffer();
}

export async function previewed(stage, asked) {
  const t = await known(asked), url = bytesOf(t);
  // a shared space gives a file as text alone
  if (!url) { await text(stage, asked); return; }
  const plain = () => {
    const page = el("div", { className: "fv-page plain", text: "Loading…" });
    words(t).then((w) => { page.textContent = w; }, () => { page.textContent = "This file has no text to show."; });
    return page;
  };
  const beside = async (path) => {
    const other = list()?.things.find((x) => x.name === path), at = other && bytesOf(other);
    return at ? whole(at) : null;
  };
  stage.replaceChildren(preview({ id: `files ${t.time} ${t.size}`, name: t.name, size: t.size, text: !BYTES_ONLY.test(t.name) && t.size <= MOST_TEXT, plain, bytes: () => whole(url), shapes: () => drawn(shapesOf(t)), beside }));
}
