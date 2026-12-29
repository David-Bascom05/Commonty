// Mania mode in the corner (docs/design/monty.md): what Monty wears, the
// scenes he plays now and then, and his writing of new ones. Every program,
// whoever wrote it, runs in the sealed box (box/box.js). Off until the
// person turns it on in Settings, Monty.
"use strict";

import { play } from "./box/box.js";
import { ROOM } from "./box/scene.js";
import { MADE } from "./made.js";

const FIRST = 20_000, EVERY = [6 * 60_000, 14 * 60_000]; // until the first scene, and between two
const QUIET = 60_000, AGAIN = 2 * 60 * 60_000; // nobody at the keyboard for so long before he writes, and so long until the next
const PRESSED = "button, a[href], input, textarea, select, summary, video, audio, [contenteditable], [role=button], [role=link], [role=tab], [role=option], [role=menuitem], [role=slider], [role=switch], [role=checkbox]";

/** All there is: his own, the newest first, and what he had from the start, without what was thrown away */
export const allOf = (w) => [...(w?.things ?? []), ...MADE.filter((m) => !w?.gone?.includes(m.id))];
/** What he wears today: what the person picked, or as he likes, another each day */
export function wornOf(w, day) {
  const all = allOf(w).filter((t) => t.worn);
  if (!w?.on || w.wears === "none" || !all.length) return null;
  return all.find((t) => t.id === w.wears) ?? all[day % all.length];
}
/** A season as the calendar has it: south of the equator it is the other one, which nothing here knows */
export const seasonOf = (month) => ["winter", "spring", "summer", "autumn"][Math.floor((month % 12) / 3)];

// nothing that can be pressed lies in this part of the window, but he himself
function free(root, { left, top, right, bottom }) {
  const seen = new Set();
  for (let x = Math.max(1, left); x < Math.min(innerWidth, right); x += 12) for (let y = Math.max(1, top); y < Math.min(innerHeight, bottom); y += 12) {
    for (const e of document.elementsFromPoint(x, y)) {
      if (seen.has(e) || root.contains(e)) continue;
      seen.add(e);
      if (e.closest(PRESSED) || getComputedStyle(e).cursor === "pointer") return false;
    }
  }
  return true;
}
const around = (btn, by) => { const r = btn.getBoundingClientRect(), x = r.left + r.width / 2, y = r.top + r.height / 2; return { left: x + by.left, top: y + by.top, right: x + by.right, bottom: y + by.bottom }; };

/** `can()`: "" when a scene may play now, or why not. `still()`: he is as he was before it. `isOpen()`: the app is open */
export function own({ root, btn, invoke, isOpen, can, reduced, idle, still, days }) {
  const ask = (action) => invoke("ai", { action });
  let w = null, wearing = null, scene = null, next = Date.now() + FIRST, last = "", writing = false, ended = false;
  let wrote = 0; // when he last asked for something new, here
  const failed = new Set(); // programs that did not run here
  const now = () => { const d = new Date(); return { season: seasonOf(d.getMonth() + 1), hour: d.getHours() }; };

  async function load() {
    try { w = await ask({ do: "wardrobe" }); } catch { w = null; } // unread: as if it were off
    if (!ended) dress();
  }

  function bare() { wearing?.it.end(); wearing = null; btn.classList.remove("m-wears"); }
  function dress() {
    const t = wornOf({ ...w, things: w?.things?.filter((x) => !failed.has(x.id)) }, days());
    if (wearing?.id === t?.id) return;
    bare();
    if (!t) return;
    const it = play({ code: t.code, open: isOpen, first: true, ...now() }), mine = wearing = { id: t.id, it };
    it.about.then((a) => { if (a && wearing === mine) { btn.append(it.behind, it.front); btn.classList.add("m-wears"); } });
    it.over.then((why) => { if (why && wearing === mine) { bare(); if (why !== "locked") { failed.add(t.id); dress(); } } });
  }

  // his pose in a scene, as the box gave it: checked numbers
  function pose(p) {
    const s = btn.style;
    if (!p) { for (const k of [...s]) if (k.startsWith("--own-")) s.removeProperty(k); root.classList.remove("m-playing"); btn.classList.remove("m-shut-l", "m-shut-r"); still(); return; }
    btn.dataset.face = p.look;
    root.classList.add("m-look", "m-playing");
    btn.classList.toggle("m-shut-l", p.lidLeft > 0.9);
    btn.classList.toggle("m-shut-r", p.lidRight > 0.9);
    const set = { x: `${p.x}px`, y: `${p.y}px`, tilt: `${p.tilt}deg`, wide: p.wide, high: p.high, "look-x": `${p.lookX}px`, "look-y": `${p.lookY}px`, "lid-l": p.lidLeft, "lid-r": p.lidRight, "brow-l": `${p.browLeft}deg`, "brow-r": `${p.browRight}deg`,
      "low-l": Math.abs(p.browLeft) / 30, "low-r": Math.abs(p.browRight) / 30, eyes: p.eyes, mouth: p.mouth };
    for (const [k, v] of Object.entries(set)) s.setProperty(`--own-${k}`, v);
  }

  /** Plays a scene, or tries on what he wears. Gives why it did not */
  async function show(t) {
    if (!isOpen()) return "locked";
    if (t.worn) { await wear(t.id); return ""; }
    if (scene) scene.end();
    const why = can();
    if (why) return why;
    if (reduced()) return "This device asks for less motion, so no scene plays.";
    const place = around(btn, ROOM);
    if (!free(root, place)) return "There is something to press beside him here, and he keeps clear of it.";
    const it = scene = play({ code: t.code, open: isOpen, first: true, ...now(), poses: pose });
    // a press on his picture ends the scene and goes no further
    const off = new AbortController();
    const swallow = (e) => { if (e.clientX >= place.left && e.clientX < place.right && e.clientY >= place.top && e.clientY < place.bottom && !root.contains(e.target)) { e.preventDefault(); e.stopImmediatePropagation(); } };
    for (const kind of ["pointerdown", "mousedown", "pointerup", "mouseup", "click"]) window.addEventListener(kind, swallow, { capture: true, passive: false, signal: off.signal });
    // a dialog, or a button that comes up under him, ends it
    const look = setInterval(() => { if (can(true) || !free(root, place)) it.end(); }, 250);
    const about = await it.about;
    if (about && scene === it) {
      const at = [it.behind, it.front].map((c, i) => Object.assign(document.createElement("div"), { className: `m-own-at ${i ? "m-own-front" : "m-own-behind"}`, ariaHidden: "true" }));
      at.forEach((e, i) => e.append(i ? it.front : it.behind));
      btn.before(at[0]);
      btn.after(at[1]);
      it.over.then(() => at.forEach((e) => e.remove()));
    }
    it.over.then(() => { clearInterval(look); setTimeout(() => off.abort(), 400); if (scene === it) scene = null; });
    return about ? "" : (await it.over) || "Something was pressed meanwhile.";
  }

  async function wear(id) { w = await ask({ do: "wardrobeWear", id }); dress(); }

  // Tried in the box, unseen, before it is kept; one that is not taken is mended twice at most
  async function write() {
    writing = true;
    wrote = Date.now();
    try {
      let r = await ask({ do: "wardrobeMake" });
      for (;;) {
        const it = play({ code: r.code, open: isOpen, first: true, only: true, ...now() });
        const about = await it.about, why = about ? "" : await it.over;
        if (!isOpen()) return "locked";
        if (about) { w = await ask({ do: "wardrobeKeep", name: about.name, reason: about.reason, worn: about.kind === "worn" }); dress(); next = Math.min(next, Date.now() + 5000); return ""; }
        if (!r.mends) return `It did not work out: ${why}`;
        r = await ask({ do: "wardrobeMake", why });
      }
    } catch (e) { return String(e?.message ?? e); } finally { writing = false; }
  }

  // every few seconds, with the corner's own look round
  function tick(here) {
    if (ended || !w?.on || !isOpen()) return;
    dress();
    // something to press came to lie where his hat is: it is not covered
    if (wearing) btn.classList.toggle("m-bare", !free(root, around(btn, { left: -36, top: -58, right: 36, bottom: 34 })));
    if (!document.hidden && w.writes && !w.full && w.left > 0 && !writing && !scene && idle() > QUIET && Date.now() - wrote > AGAIN) { write(); return; }
    if (scene || !here || Date.now() < next || can()) return;
    const all = allOf(w).filter((t) => !t.worn && !failed.has(t.id)), of = all.length > 1 ? all.filter((t) => t.id !== last) : all;
    const t = of[Math.floor(Math.random() * of.length)];
    next = Date.now() + EVERY[0] + Math.random() * (EVERY[1] - EVERY[0]);
    if (!t) return;
    last = t.id;
    show(t).then((why) => { if (/^(?:line |it |too |there is no|nothing)/.test(why)) failed.add(t.id); else if (why) next = Math.min(next, Date.now() + 30_000); });
  }

  load();
  return {
    tick, load, show, write,
    get playing() { return Boolean(scene); },
    get writing() { return writing; },
    end() { scene?.end(); },
    unmount() { ended = true; scene?.end(); bare(); },
  };
}
