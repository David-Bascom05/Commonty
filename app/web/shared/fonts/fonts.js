// The shared fonts in the window, for every app (docs/design/app.md, Fonts):
// the list with the person's own, and a font's file loaded when something is
// written in it. The Rust that writes a picture or a PDF draws with the same file
"use strict";

const ask = (action) => window.__TAURI__.core.invoke("fonts", { action });
const base = (() => { try { return window.__TAURI__.core.convertFileSrc("", "photo"); } catch { return "photo://localhost/"; } })();

// [{ id, name, kind, letters, weights: [lightest, heaviest], between, here, bytes }]
// (`between`: any weight between the two is drawn too), read once and again when another device added one or took one away
let list = null;
export function fonts() {
  list ??= ask({ do: "list" }).then((r) => r.fonts).catch((e) => { list = null; throw e; });
  return list;
}
export const fontNamed = async (id) => (await fonts()).find((f) => f.id === id) ?? null;

// where a font's letters are in Unicode, for which hold what is typed
const LETTERS = {
  latin: /[\u0021-\u024f\u1e00-\u1eff]/u, cyrillic: /\p{Script=Cyrillic}/u, greek: /\p{Script=Greek}/u, hebrew: /\p{Script=Hebrew}/u, arabic: /\p{Script=Arabic}/u,
  chinese: /\p{Script=Han}/u, japanese: /[\p{Script=Hiragana}\p{Script=Katakana}]/u, korean: /\p{Script=Hangul}/u,
};
// how many of the alphabets in `text` a font has; its own are the person's to know
export const holds = (font, text) => Object.entries(LETTERS).filter(([name, of]) => of.test(text) && font.letters.includes(name)).length;

// "<id> <weight>" -> the face, asked for once; "<id> " for one file that draws every weight
const faces = new Map();
// the CSS family that draws `id`, once it can: a promise. One not on this device is an error
export async function face(id, weight = 400) {
  const f = await fontNamed(id);
  if (!f?.here) throw new Error("This font is not on this device.");
  const css = `shared-${id}`, key = `${id} ${f.between ? "" : weight}`;
  if (!faces.has(key)) {
    faces.set(key, (async () => {
      const answer = await fetch(`${base}x/fo/${encodeURIComponent(id)}/${weight}`);
      if (!answer.ok) throw new Error("This font cannot be read now.");
      const made = await new FontFace(css, await answer.arrayBuffer(), { weight: f.between ? f.weights.join(" ") : String(weight) }).load();
      document.fonts.add(made);
      return made;
    })().catch((e) => { faces.delete(key); throw e; }));
  }
  await faces.get(key);
  return css;
}

// a large one fetched, once however often it is pressed
const coming = new Map();
export function fetched(id) {
  if (!coming.has(id)) coming.set(id, ask({ do: "get", id }).then(() => { list = null; }).finally(() => coming.delete(id)));
  return coming.get(id);
}
export async function addFont(bytes) {
  let text = "";
  for (let i = 0; i < bytes.length; i += 32768) text += String.fromCharCode(...bytes.subarray(i, i + 32768));
  const made = await ask({ do: "add", base64: btoa(text) });
  list = null;
  return made;
}
export const removeFont = (id) => ask({ do: "remove", id }).then(() => { list = null; });

function forget() {
  list = null;
  faces.forEach((f) => f.then((made) => document.fonts.delete(made), () => { /* it never came */ }));
  faces.clear();
}
window.addEventListener("commonty-changed", (e) => { if ((e.detail?.services ?? []).includes("fonts")) list = null; });
// another person, or nobody: their own fonts are not for whoever comes next
window.addEventListener("commonty-account", forget);
