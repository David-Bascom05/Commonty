// What is seen first of what is shared is asked for as soon as the list is
// open, while the page's other files are still on their way
// (docs/design/links.md). It shows nothing: page.js takes over what it began.
"use strict";

import { read, sound, Opened } from "./opens.js";

let begun = null;
// what was begun for the link after the #, once
export function taken() { const b = begun; begun = null; return b?.hash === location.hash ? b : null; }

async function ahead(opened, got) {
  // what opens so many times is opened by its button, never here
  if (got.opens || !Array.isArray(got.items)) return;
  const [item] = got.items, one = got.items.length === 1 && !got.coming && !got.adds;
  const ask = (part) => { if (sound(part)) opened.ahead(part); };
  if (got.kind === "photos") ask(got.items.find((i) => i.parts?.tile)?.parts.tile);
  else if (got.kind === "passwords" && item?.parts?.rows) ask(item.parts.rows);
  else if (got.kind === "music") ask(item?.parts?.songs);
  else if (got.kind === "pages") { ask(item?.parts?.lines); await Promise.all([import("./lines.js"), import("../shared/kit/tones.js")]); }
  else if (one) {
    const kind = (await import("../shared/kit/kinds.js")).kindOf(String(item.name));
    if (["text", "code", "markdown", "table"].includes(kind)) ask(item.parts?.whole); else if (kind === "picture") ask(item.parts?.tile);
    if (kind === "markdown") await import("../kit/markdown.js"); else if (kind === "code") await import("../kit/code.js");
  }
}

try {
  const link = read(location.hash);
  if (link) {
    const opened = new Opened(link), list = opened.list();
    begun = { hash: location.hash, opened, list };
    list.then((got) => ahead(opened, got)).catch(() => { /* the page asks again, and says so */ });
  }
} catch { /* a link of a newer version: the page says so */ }
