// What every reader's worker does alike: takes a file in, whole or in pieces,
// and says in words why it can't be shown.
"use strict";

import { Bad, MOST_BYTES } from "./bytes.js";

// an ArrayBuffer, or base64 as the app's own answers are, in one or in pieces
function bytesOf(from) {
  if (from instanceof ArrayBuffer) return new Uint8Array(from);
  const parts = [from].flat().map((t) => (t instanceof ArrayBuffer ? new Uint8Array(t) : atob(t))), out = new Uint8Array(parts.reduce((n, t) => n + t.length, 0));
  let at = 0;
  for (const t of parts) {
    if (typeof t !== "string") { out.set(t, at); at += t.length; } else for (let i = 0; i < t.length; i++) out[at++] = t.charCodeAt(i);
  }
  return out;
}

// `read({ kind, name, old, now, edit })`: one of `kinds`, `edit` whether it may be changed, the file's name and the one it had, `old` and `now` the bytes,
// undefined where there are none; `need` asks for files beside it; `asked(data)` for what the page asks later
export function serve(kinds, read, asked) {
  let pieces = {}, waits = null;
  const say = (what) => postMessage(what);
  // files beside this one, `paths` the places to look in: the bytes, or null.
  // One at a time, and of the change's two sides which
  const need = (of) => (paths) => new Promise((got) => { waits = got; say({ is: "wants", of, paths }); });
  self.onmessage = async ({ data }) => {
    if (data.piece !== undefined) { (pieces[data.of] ??= []).push(data.piece); return; }
    try {
      if (data.got !== undefined) { const got = waits; waits = null; got?.(data.got && bytesOf(data.got)); return; }
      if (data.ask !== undefined) { await asked(data); return; }
      const all = { ...data, ...pieces }, file = { kind: data.kind, name: String(data.name ?? "").slice(-1000) };
      file.edit = data.edit === true;
      file.from = String(data.from ?? file.name).slice(-1000);
      pieces = {};
      if (!kinds.includes(file.kind)) throw new Bad("This file can't be read.");
      for (const k of ["old", "now"]) {
        if (all[k] === undefined) continue;
        file[k] = bytesOf(all[k]);
        if (file[k].length > MOST_BYTES) throw new Bad("This file is too large to be shown here.");
      }
      await read(file, need);
    } catch (e) {
      if (!(e instanceof Bad)) console.error("preview:", e);
      say({ is: "bad", why: e instanceof Bad ? e.message : e instanceof RangeError ? "This file is too large to be shown here." : "This file can't be read." });
    }
  };
}
