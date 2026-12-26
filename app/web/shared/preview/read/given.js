// What every reader's worker does alike: takes a file in, whole or in pieces,
// and says in words why it can't be shown.
"use strict";

import { Bad, MOST_BYTES } from "./bytes.js";

// an ArrayBuffer, or base64 as the app's own answers are, in one or in pieces
function bytesOf(from) {
  if (from instanceof ArrayBuffer) return new Uint8Array(from);
  const texts = [from].flat().map((t) => atob(t)), out = new Uint8Array(texts.reduce((n, t) => n + t.length, 0));
  let at = 0;
  for (const t of texts) for (let i = 0; i < t.length; i++) out[at++] = t.charCodeAt(i);
  return out;
}

// `read({ kind, name, old, now })`: one of `kinds`, the file's name, `old` and `now` the bytes,
// undefined where there are none; `asked(data)` for what the page asks later
export function serve(kinds, read, asked) {
  let pieces = {};
  self.onmessage = async ({ data }) => {
    if (data.piece !== undefined) { (pieces[data.of] ??= []).push(data.piece); return; }
    try {
      if (data.ask !== undefined) { await asked(data); return; }
      const all = { ...data, ...pieces }, file = { kind: data.kind, name: String(data.name ?? "").slice(-300) };
      pieces = {};
      if (!kinds.includes(file.kind)) throw new Bad("This file can't be read.");
      for (const k of ["old", "now"]) {
        if (all[k] === undefined) continue;
        file[k] = bytesOf(all[k]);
        if (file[k].length > MOST_BYTES) throw new Bad("This file is too large to be shown here.");
      }
      await read(file);
    } catch (e) {
      if (!(e instanceof Bad)) console.error("preview:", e);
      postMessage({ is: "bad", why: e instanceof Bad ? e.message : e instanceof RangeError ? "This file is too large to be shown here." : "This file can't be read." });
    }
  };
}
