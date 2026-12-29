// One thing of his own, a scene or something he wears, from his program to
// pictures (docs/design/monty.md, Mania mode). No DOM and no clock here:
// worker.js gives it both, and node's tests stand-ins for them.
"use strict";

import { Bad, read } from "./read.js";
import { Box, Given, Native, num, str } from "./run.js";
import { Ink, Pen } from "./pen.js";

// the px round his middle that he may draw on: he stands at the window's corner
export const ROOM = { left: -110, top: -130, right: 46, bottom: 46 };
export const WIDE = ROOM.right - ROOM.left, HIGH = ROOM.bottom - ROOM.top;
export const LONGEST = 12, SHORTEST = 1.5; // s
const RADIUS = 26;
export const LOOKS = ["look", "wink", "surprised", "happy", "sleepy", "grumpy", "wonder"];
// what he may do with himself: least, most and as it is without
export const POSE = { x: [-12, 12, 0], y: [-16, 6, 0], tilt: [-30, 30, 0], wide: [0.8, 1.2, 1], high: [0.8, 1.2, 1], lookX: [-4, 4, 0], lookY: [-4, 4, 0], lidLeft: [0, 1, 0], lidRight: [0, 1, 0], browLeft: [-30, 30, 0], browRight: [-30, 30, 0], eyes: [0.6, 1.4, 1], mouth: [0.4, 1.6, 1] };

/** Numbers that are some, each within its own: also what the page makes of what the worker says */
export function posed(of) {
  const out = { look: LOOKS.includes(of?.look) ? of.look : "look" };
  for (const [name, [least, most, plain]] of Object.entries(POSE)) { const v = of?.[name]; out[name] = typeof v === "number" && Number.isFinite(v) ? Math.max(least, Math.min(most, v)) : plain; }
  return out;
}

const thing = (o) => new Map(Object.entries(o).map(([k, v]) => [k, v && typeof v === "object" && !(v instanceof Given) ? thing(v) : v]));
// where he is, his middle 0,0 and y down. Nothing of the person, the page or the app
const ME = {
  size: 52, r: RADIUS, head: { x: 0, y: 0, r: RADIUS, top: -RADIUS }, eyes: { left: { x: -9.5, y: -7 }, right: { x: 9.5, y: -7 } }, mouth: { x: 0, y: 9 },
  ears: { left: { x: -RADIUS, y: -3 }, right: { x: RADIUS, y: -3 } }, hands: { left: { x: -RADIUS - 2, y: 10 }, right: { x: RADIUS - 2, y: 14 } }, room: ROOM,
};

/** Flashing: a quarter of the picture going light and dark more than three times in a second, on a white page or on a black one */
export class Flashes {
  constructor() { this.on = [new Flash(), new Flash()]; }
  // `light`: how light each part of the picture is, 0 to 1, on each of them
  seen(t, light) { return this.on.map((f, i) => f.seen(t, light[i])).some(Boolean); }
}
class Flash {
  constructor() { this.last = null; this.way = null; this.turns = []; }
  seen(t, light) {
    if (!this.last) { this.last = Float32Array.from(light); this.way = new Int8Array(light.length); return false; }
    let up = 0, down = 0;
    light.forEach((v, i) => {
      const by = v - this.last[i];
      if (Math.abs(by) < 0.1) { if (by * this.way[i] > 0) this.last[i] = v; return; }
      if (by > 0 && this.way[i] !== 1) up++;
      if (by < 0 && this.way[i] !== -1) down++;
      this.way[i] = Math.sign(by);
      this.last[i] = v;
    });
    if (Math.max(up, down) >= light.length / 4) this.turns.push(t);
    this.turns = this.turns.filter((at) => at > t - 1);
    return this.turns.length > 6;
  }
}

export class Scene {
  /** `canvas(w, h)` makes one to draw on; `scale`: its px for one of the page's */
  constructor({ code, seed, season, hour, scale, canvas }) {
    this.scale = Math.max(1, Math.min(3, num(scale) || 1));
    const base = [this.scale, 0, 0, this.scale, -ROOM.left * this.scale, -ROOM.top * this.scale];
    this.ink = new Ink();
    this.pose = posed(null);
    this.layers = [0, 1].map(() => canvas(Math.round(WIDE * this.scale), Math.round(HIGH * this.scale)));
    this.pens = this.layers.map((c) => new Pen(c.getContext("2d"), base, this.ink, () => this.head()));
    const face = new Native((x, [of]) => {
      if (!(of instanceof Map)) throw new Bad("face takes { look, tilt, … }");
      for (const [k, v] of of) if (k !== "look" && !Object.hasOwn(POSE, k)) throw new Bad(`his face has no ${str(k).slice(0, 40)}`);
      this.pose = posed({ ...this.pose, ...Object.fromEntries([...of].map(([k, v]) => [k, k === "look" ? v : num(v)])) });
    });
    const known = { season: ["spring", "summer", "autumn", "winter"].includes(season) ? season : "summer", hour: Number.isInteger(hour) && hour >= 0 && hour < 24 ? hour : 12 };
    this.box = new Box(read(code), { behind: this.pens[0], front: this.pens[1], me: thing({ ...ME, ...known }), face }, seed);
    this.draws(() => this.box.start());
    const said = (name, most) => { const v = this.box.value(name); return typeof v === "string" ? v.replace(/\s+/g, " ").trim().slice(0, most) : ""; };
    const worn = this.box.value("kind") === "worn", seconds = num(this.box.value("seconds"));
    // a scene has an end, whatever it says
    this.about = { kind: worn ? "worn" : "scene", name: said("name", 40), reason: said("reason", 200), seconds: worn ? 0 : Number.isFinite(seconds) ? Math.max(SHORTEST, Math.min(LONGEST, seconds)) : 6 };
    if (this.box.value("draw") === undefined) throw new Bad("there is no function draw(t)");
  }

  // his head's place now, as a transform: what is worn goes along
  head() {
    const { x, y, tilt, wide, high } = this.pose, a = (tilt * Math.PI) / 180;
    return [Math.cos(a) * wide, Math.sin(a) * wide, -Math.sin(a) * high, Math.cos(a) * high, x, y];
  }

  draws(act) {
    this.ink.fresh();
    for (const p of this.pens) p.begin();
    try { act(); } finally { for (const p of this.pens) p.end(); }
  }

  /** The picture at `t` seconds, on the layers; his pose with it, or null once it is over */
  frame(t) {
    if (this.about.kind === "scene" && t >= this.about.seconds) return null;
    this.pose = posed(null);
    for (const c of this.layers) c.getContext("2d").clearRect(0, 0, c.width, c.height);
    this.draws(() => this.box.go("draw", [t]));
    return this.pose;
  }
}

/** Why a thing he made is not kept, in words he can mend it by; "" where it is good. `seen()`: what is drawn now,
 * { light: per part, on white and on black, drawn: whether anything is, held: whether it is on his head } */
export function tried(scene, seen) {
  const { kind, seconds } = scene.about, flashes = new Flashes();
  let drawn = false, held = false, moved = false;
  for (let n = 0, t = 0; kind === "worn" ? n < 1 : t < seconds; t = ++n / 15) {
    const pose = scene.frame(t), now = seen();
    drawn ||= now.drawn;
    held ||= now.held;
    moved ||= Object.entries(posed(null)).some(([k, v]) => pose[k] !== v);
    if (flashes.seen(t, now.light)) return "it flashes: change light and dark slower than three times a second";
  }
  if (kind === "worn" && !held) return drawn ? "it floats: what he wears must lie on his head, a circle of 26 round 0,0" : "nothing is drawn";
  return drawn || moved ? "" : "nothing is drawn";
}
