// Portrait's settings in an edit (docs/design/photos.md, Portrait: the spec),
// read and changed without the page: { people: [{ person, found, marks?, skin:
// { smooth: 30 }, eyes: { under: { left, right } }, spots, conceal }], hold }.
// What is painted has a colour and a style with it: lips: { much: 40,
// colour: "#a8323e", style: "matt" }. The device checks and draws them (photos-core, portrait.rs).
"use strict";

const OWN = ["person", "found", "marks"];
function sides(v) {
  if (!v || typeof v !== "object") return { left: v ?? 0, right: v ?? 0 };
  const { much = 0, left = much, right = much, ...how } = v;
  return { left, right, ...how };
}
const one = (set, n) => set?.people?.find((p) => p.person === n);

// a slider of one person: as it was set by hand, or else as their look has it
// at its strength (photos-core, portrait_looks.rs)
function stands(p, group, name) {
  const own = p?.[group]?.[name], look = p?.look?.set[group]?.[name];
  if (own !== undefined || look === undefined) return sides(own);
  const { left, right, ...how } = sides(look), k = (p.look.much ?? 100) / 100;
  return { left: Math.round(left * k), right: Math.round(right * k), ...how };
}

// a slider as it stands for the first of `who`; for one side alone if asked
export function valueOf(set, who, group, name, side = null) {
  const v = stands(one(set, who[0]), group, name);
  return side ? v[side] ?? 0 : v.left === 0 || v.left === undefined ? v.right ?? 0 : v.left;
}

// the settings with `change(person)` done to each of `who`; a person without
// any is left out with what was found of them, and none at all is null. `here`
// has what the device found of each; an edit keeps what it has
export function changed(set, here, who, change) {
  const people = (set?.people ?? []).filter((p) => !who.includes(p.person));
  for (const n of who) {
    const found = here.find((p) => p.person === n), p = structuredClone(one(set, n) ?? { person: n, found: found.found });
    change(p);
    for (const [k, v] of Object.entries(p)) if (!OWN.includes(k) && !(Array.isArray(v) ? v : Object.keys(v)).length) delete p[k];
    // the blemishes found are kept while they are healed
    if (p.skin?.blemishes) p.marks ??= found?.marks ?? []; else delete p.marks;
    if (Object.keys(p).some((k) => !OWN.includes(k))) people.push(p);
  }
  if (!people.length) return null;
  return { ...set, people: people.sort((a, b) => a.person - b.person) };
}

// the shortest way to say it, as the device keeps it
function keep(p, group, name, { left, right, ...how }) {
  const styled = Object.values(how).some((v) => v !== undefined), g = (p[group] ??= {});
  // (one of the look's is held at 0)
  if (!left && !right && p.look?.set[group]?.[name] === undefined) delete g[name];
  else if (left !== right) g[name] = { left, right, ...how };
  else g[name] = styled ? { much: left, ...how } : left;
}
export function put(p, group, name, v, side = null) {
  keep(p, group, name, { ...stands(p, group, name), ...(side ? { [side]: v } : { left: v, right: v }) });
}
// its colour or its style; chosen before how much, it begins at half
export function dress(p, group, name, how) {
  const was = stands(p, group, name), to = { ...was, ...how };
  if (!was.left && !was.right) to.left = to.right = 50;
  for (const k of ["colour", "style"]) if (!to[k]) delete to[k];
  keep(p, group, name, to);
}

// a look put on, or none: the makeup there was goes, but not what mends it
const WORN = { makeup: (n) => n !== "clear" && n !== "mend", brows: (n) => n === "fill", eyes: (n) => n === "lens" };
export function wear(p, look, much = 100) {
  for (const [group, worn] of Object.entries(WORN)) for (const n of Object.keys(p[group] ?? {})) if (look ? worn(n) : !(sides(p[group][n]).left || sides(p[group][n]).right)) delete p[group][n];
  if (look) p.look = { ...structuredClone(look), much }; else delete p.look;
}
export const lookOf = (set, who) => one(set, who[0])?.look ?? null;
export const dressOf = (set, who, group, name) => { const { colour = null, style = null } = stands(one(set, who[0]), group, name); return { colour, style }; };

// Auto at a strength: `usual` is what it sets at 50 (portrait.rs, auto)
const autoAt = (v, strength) => Math.min(100, Math.round((v * strength) / 50));
export function auto(p, usual, strength) {
  for (const [group, all] of Object.entries(usual)) for (const [name, v] of Object.entries(all)) put(p, group, name, autoAt(v, strength));
}
// the strength a person's settings are Auto's at, 0 if they are not
export function autoOf(set, who, usual) {
  const all = Object.entries(usual).flatMap(([group, names]) => Object.entries(names).map(([name, v]) => [valueOf(set, who, group, name), v]));
  for (let k = 100; k; k--) if (all.every(([is, v]) => is === autoAt(v, k))) return k;
  return 0;
}

// a ready shape at a strength: it sets its kind's sliders, and is known again by
// them (photos-core, portrait_shapes.rs)
// (halves away from 0, as the device rounds them)
const shapeAt = (v, much) => Math.sign(v) * Math.round((Math.abs(v) * much) / 100) || 0;
export function shape(p, s, much) { for (const [name, v] of Object.entries(s.set)) put(p, s.of, name, shapeAt(v, much)); }
export function shapeOf(set, who, shapes, of) {
  const first = shapes.find((s) => s.of === of);
  if (!first || Object.keys(first.set).every((n) => !valueOf(set, who, of, n))) return null;
  // (many strengths can round to the same sliders: a round one, or the nearest to them)
  for (const s of shapes.filter((s) => s.of === of)) {
    const all = Object.entries(s.set).map(([n, v]) => [valueOf(set, who, of, n), v]), off = (k) => all.reduce((d, [is, v]) => d + Math.abs(is - (v * k) / 100), 0);
    const fits = Array.from({ length: 100 }, (_, i) => i + 1).filter((k) => all.every(([is, v]) => is === shapeAt(v, k)));
    if (fits.length) return { name: s.name, much: fits.find((k) => k % 10 === 0) ?? fits.reduce((a, k) => (off(k) < off(a) ? k : a)) };
  }
  return null;
}

// a stroke's places: one only where it went on by a part of the brush's width
export function thinned(at, r, ratio) {
  const out = [];
  for (const p of at) { const l = out.at(-1); if (!l || Math.hypot(p[0] - l[0], (p[1] - l[1]) / ratio) > r / 4) out.push(p); }
  return out.map((p) => p.map((v) => Math.round(v * 1e5) / 1e5));
}

// where a face is, from what was found of it: its points, two numbers each (photos-core, found.rs)
export function faceOf(found) {
  const at = (found?.face ?? found?.body)?.at;
  if (!at) return null;
  const b = Uint8Array.from(atob(at), (c) => c.charCodeAt(0)), v = new DataView(b.buffer), xs = [], ys = [];
  for (let i = 0; i + 4 <= b.length; i += 4) { xs.push(v.getInt16(i, true) / FINE); ys.push(v.getInt16(i + 2, true) / FINE); }
  const [x, y] = [Math.min(...xs), Math.min(...ys)];
  return { x, y, w: Math.max(...xs) - x, h: Math.max(...ys) - y };
}
export const FINE = 16384;

// the places of a face that can be moved by hand (photos-core, portrait_points.rs):
// where each is once moved, in parts of the photo, and the face's own measure,
// the distance between its eyes, across and down. `ratio`: the photo's height to its width
const EYES = [468, 473], TOP = 10, CHIN = 152;
export function movable(found, points, moved, ratio) {
  const b = Uint8Array.from(atob(found.face.at), (c) => c.charCodeAt(0)), v = new DataView(b.buffer);
  const at = (i) => [v.getInt16(i * 4, true) / FINE, (v.getInt16(i * 4 + 2, true) / FINE) * ratio], far = (a, b) => Math.hypot(b[0] - a[0], b[1] - a[1]);
  const [top, chin] = [at(TOP), at(CHIN)], tall = far(top, chin) || 1e-6, e = Math.max(far(at(EYES[0]), at(EYES[1])), tall * 0.33), down = [(chin[0] - top[0]) / tall, (chin[1] - top[1]) / tall];
  return points.map(({ name, at: i, most }) => {
    const [x, y] = at(i), [a, d] = moved?.[name] ?? [0, 0];
    return { name, most, from: [x, y], e, down, moved: Boolean(a || d), x: x + (a * down[1] + d * down[0]) * e, y: (y + (d * down[1] - a * down[0]) * e) / ratio };
  });
}
// one of them brought to a place: how far across and down, as far as it may go
export function moveTo(h, p, ratio) {
  const x = (p.x - h.from[0]) / h.e, y = (p.y * ratio - h.from[1]) / h.e, a = x * h.down[1] - y * h.down[0], d = x * h.down[0] + y * h.down[1];
  const k = Math.min(1, h.most / (Math.hypot(a, d) || 1));
  return [a, d].map((v) => Math.round(v * k * 1000) / 1000 || 0);
}

// whose place that is: the nearest face, by its own size
export function nearest(here, p) {
  const far = (f) => (f ? Math.hypot((p.x - f.x - f.w / 2) / f.w, (p.y - f.y - f.h / 2) / f.h) : Infinity);
  return here.reduce((a, b) => (far(b.face) < far(a.face) ? b : a));
}
