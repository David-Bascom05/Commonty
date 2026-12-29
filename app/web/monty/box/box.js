// The page's side of the sealed box (docs/design/monty.md, Mania mode): two
// pictures of what Monty made himself, one behind him and one in front. The
// worker that draws them is ended with the first thing that is not as it
// should be, and by whatever the person does. Nothing here opens it by itself.
"use strict";

import { el } from "../../kit/dom.js";
import { HIGH, ROOM, WIDE, posed } from "./scene.js";

const READY = 4000, TRIED = 20_000, FRAME = 500; // ms until it is given up
const EVERY = 1000 / 30;

// a picture's layer: seen, never pressed
const layer = (scale) => el("canvas", { className: "m-own", ariaHidden: "true", width: Math.round(WIDE * scale), height: Math.round(HIGH * scale) });
function placed(c) {
  Object.assign(c.style, { position: "absolute", left: `calc(50% + ${ROOM.left}px)`, top: `calc(50% + ${ROOM.top}px)`, width: `${WIDE}px`, height: `${HIGH}px`, pointerEvents: "none" });
  return c;
}

const words = (v, most) => (typeof v === "string" ? v.slice(0, most) : "");
const reduced = () => globalThis.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;

/** Plays `code`. `first`: it is tried unseen before anything shows. `poses(pose)`: how he holds himself, null as he was.
 * Gives { behind, front, about, over, end }: the layers to put beside him, what it says of itself once it is
 * ready, and why it ended ("" as it should). Something he wears stays in the layers until `end` */
export function play({ code, seed = 1, season, hour, first = false, poses = () => {} }) {
  const scale = Math.max(1, Math.min(3, globalThis.devicePixelRatio || 1));
  const behind = placed(layer(scale)), front = placed(layer(scale)), shows = [behind, front].map((c) => c.getContext("bitmaprenderer"));
  const worker = new Worker(new URL("./worker.js", import.meta.url), { type: "module" });
  const gone = new AbortController();
  let late = 0, next = 0, began = 0, ended = false, made = null, told, ready;
  const over = new Promise((r) => { told = r; }), about = new Promise((r) => { ready = r; });

  function end(why = "", stays = false) {
    if (ended && stays) return;
    if (!ended) {
      ended = true;
      clearTimeout(late);
      cancelAnimationFrame(next);
      worker.terminate();
      ready(null);
      told(why);
    }
    if (stays) return;
    gone.abort();
    behind.remove();
    front.remove();
    poses(null);
  }
  const wait = (ms) => { clearTimeout(late); late = setTimeout(() => end("it took too long"), ms); };
  const ask = (at) => { wait(FRAME); worker.postMessage({ at }); };

  function heard({ data: d }) {
    if (ended) return;
    if (d?.is === "ready" && !made) {
      const worn = d.about?.kind === "worn";
      made = { kind: worn ? "worn" : "scene", name: words(d.about?.name, 40), reason: words(d.about?.reason, 200) };
      ready(made);
      if (!worn && reduced()) { end(); return; }
      ask(0);
    } else if (d?.is === "drawn" && made && d.pictures?.length === 2 && d.pictures.every((p) => p instanceof ImageBitmap && p.width === behind.width && p.height === behind.height)) {
      clearTimeout(late);
      shows.forEach((s, i) => s.transferFromImageBitmap(d.pictures[i]));
      if (made.kind === "worn") { end("", true); return; }
      poses(posed(d.pose));
      const now = performance.now();
      began ||= now;
      const due = now + EVERY - 4;
      const tick = (t) => { if (t < due) next = requestAnimationFrame(tick); else ask((t - began) / 1000); };
      next = requestAnimationFrame(tick);
    } else end(d?.is === "over" ? "" : d?.is === "bad" ? words(d.why, 200) : "it said something else");
  }
  worker.addEventListener("message", heard);
  worker.addEventListener("error", (e) => { e.preventDefault(); end("it ended by itself"); });
  worker.addEventListener("messageerror", () => end("it said something else"));

  const on = (target, kind, act) => target.addEventListener(kind, act, { capture: true, passive: true, signal: gone.signal });
  // what he wears is not in the way of a press
  for (const kind of ["pointerdown", "keydown"]) on(window, kind, () => { if (made?.kind !== "worn") end(); });
  for (const kind of ["commonty-ending", "commonty-locked"]) on(window, kind, () => end());
  on(document, "visibilitychange", () => { if (document.hidden && made?.kind !== "worn") end(); });

  wait(first ? TRIED : READY);
  worker.postMessage({ code, seed, season, hour, scale, first });
  return { behind, front, about, over, end: () => end() };
}
