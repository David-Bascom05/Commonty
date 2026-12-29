// The sealed box a thing of Monty's own runs in (docs/design/monty.md, Mania
// mode): a worker with nothing in it but this. In come his program, a seed,
// the season and the hour, then the seconds of each frame; out go two
// pictures and his pose. The program is read and carried out by our own code
// (read.js, run.js), never by the browser.
"use strict";

import { Flashes, HIGH, ROOM, Scene, WIDE, tried } from "./scene.js";

const Paper = OffscreenCanvas;
const SMALL = [26, 30]; // the parts a picture is looked at in
const paper = (w, h, often = false) => { const c = new Paper(w, h); c.getContext("2d", { willReadFrequently: often }); return c; };
const small = paper(...SMALL, true).getContext("2d");
const ring = paper(WIDE, HIGH, true).getContext("2d");

// What there is in a worker besides the language itself goes: nothing here
// asks for it, and nothing that went wrong could. Only the way back to the
// page stays, which is called in one place, below
const KEPT = new Set(["Object", "Function", "Array", "Number", "parseFloat", "parseInt", "Infinity", "NaN", "undefined", "Boolean", "String", "Symbol", "Date", "Promise", "RegExp", "Error", "AggregateError", "EvalError", "RangeError", "ReferenceError", "SyntaxError", "TypeError", "URIError",
  "globalThis", "JSON", "Math", "Intl", "ArrayBuffer", "Uint8Array", "Int8Array", "Uint16Array", "Int16Array", "Uint32Array", "Int32Array", "Float32Array", "Float64Array", "Uint8ClampedArray", "BigUint64Array", "BigInt64Array", "DataView", "Map", "BigInt", "Set", "WeakMap", "WeakSet", "WeakRef", "FinalizationRegistry", "Proxy", "Reflect", "Iterator", "isNaN", "isFinite", "constructor", "self"]);
const last = EventTarget.prototype;
for (let of = globalThis; of && of !== last && of !== Object.prototype; of = Object.getPrototypeOf(of)) {
  for (const name of Object.getOwnPropertyNames(of)) if (!KEPT.has(name) && !name.startsWith("postM")) Reflect.deleteProperty(of, name);
}

// how light each part of the picture is, on a white page and on a black one
const look = (scene) => ["#fff", "#000"].map((page) => lit(scene, page));
function lit(scene, page) {
  small.globalCompositeOperation = "source-over";
  small.fillStyle = page;
  small.fillRect(0, 0, ...SMALL);
  for (const c of scene.layers) small.drawImage(c, 0, 0, ...SMALL);
  const px = small.getImageData(0, 0, ...SMALL).data;
  return Float32Array.from({ length: px.length / 4 }, (_, i) => (0.2126 * px[4 * i] + 0.7152 * px[4 * i + 1] + 0.0722 * px[4 * i + 2]) / 255);
}
// that, whether anything is drawn, and whether it lies on the edge of his head
function seen(scene) {
  ring.clearRect(0, 0, WIDE, HIGH);
  for (const c of scene.layers) ring.drawImage(c, 0, 0, WIDE, HIGH);
  const px = ring.getImageData(0, 0, WIDE, HIGH).data;
  let drawn = 0, on = 0;
  for (let y = 0; y < HIGH; y++) for (let x = 0; x < WIDE; x++) {
    if (px[4 * (y * WIDE + x) + 3] < 40) continue;
    drawn++;
    const from = Math.hypot(x + ROOM.left, y + ROOM.top);
    if (from > 20 && from < 30) on++;
  }
  // a hat's brim or a band has far more than a dot that happens to touch
  return { light: look(scene), drawn: drawn > 8, held: on > 40 };
}

let scene = null, flashes = null;
const why = (e) => String(e?.message ?? e).slice(0, 200);
// what is said back, and what is given away with it
function answer(data) {
  if (data.code !== undefined) {
    const made = () => new Scene({ ...data, canvas: paper });
    let bad = "";
    if (data.first) { const one = made(); bad = tried(one, () => seen(one)); }
    if (bad) return [{ is: "bad", why: bad }];
    scene = made();
    flashes = null;
    return [{ is: "ready", about: scene.about }];
  }
  const pose = scene?.frame(data.at);
  if (!pose) return [{ is: "over" }];
  flashes ??= new Flashes();
  if (flashes.seen(data.at, look(scene))) return [{ is: "bad", why: "it flashes" }];
  const pictures = scene.layers.map((c) => c.transferToImageBitmap());
  return [{ is: "drawn", pose, pictures }, pictures];
}
globalThis.addEventListener("message", ({ data }) => {
  let said;
  try { said = answer(data); } catch (e) { said = [{ is: "bad", why: why(e) }]; }
  postMessage(...said);
});
