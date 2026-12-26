// URDF, how a robot is made: links with their shapes, and the joints between
// them, at rest. Its meshes are files beside it (STL, Collada), asked for by
// name. In metres in the file, in millimetres here.
"use strict";

import { Bad, Budget, MOST_BYTES, MOST_PARTS, MOST_PLACED, MOST_TRIANGLES, TOO_MANY, TOO_MANY_PARTS } from "./bytes.js";
import { collada, turned } from "./collada.js";
import { stl } from "./stl.js";
import { HERE, then } from "./threemf.js";
import { Tags } from "./xml.js";

const DAMAGED = "This robot's file is damaged.";
export const MOST_FILES = 300;
const TRIES = 12; // places one file is looked for in
const ROUND = 48;

// Where a mesh may be, as the file at `at` names it: paths in its repository,
// the likeliest first. Of a package, its folder is one above or beside the
// file, or the repository itself
export function besides(name, at) {
  const m = /^(?:package|model):\/\/([^/]+)\/(.+)$/.exec(name);
  if (!m && (/^[a-z][a-z0-9+.-]*:/i.test(name) || name[0] === "/" || !name)) return [];
  const up = at.split("/").slice(0, -1);
  const clean = (path) => {
    const out = [];
    for (const p of path.split("/")) { if (p === "" || p === ".") continue; if (p === "..") { if (!out.length) return null; out.pop(); } else out.push(p); }
    return out.length && !/[\\\0]/.test(path) && path.length <= 1000 ? out.join("/") : null;
  };
  if (!m) return [clean([...up, name].join("/"))].filter(Boolean);
  const [, pack, rest] = m, called = [], other = [];
  for (let n = up.length; n >= 0; n--) {
    const here = up.slice(0, n);
    if (here.at(-1) === pack) called.unshift([...here, rest].join("/")); else other.push([...here, rest].join("/"));
    called.push([...here, pack, rest].join("/"));
  }
  return [...new Set([...called, ...other].map(clean))].filter(Boolean).slice(0, TRIES);
}

const three = (s, usual) => { if (s === null) return usual; const v = s.trim().split(/\s+/).map(Number); if (v.length !== 3 || !v.every(Number.isFinite)) throw new Bad(DAMAGED); return v; };
const colour = (s) => { const v = (s ?? "").trim().split(/\s+/).map(Number); return v.length >= 3 && v.every(Number.isFinite) ? v.slice(0, 3).map((x) => Math.round(Math.min(1, Math.max(0, x)) * 255)) : null; };
// turned about x, then y, then z, then moved
function origin(xyz, [r, p, y]) {
  const m = then(then(turned([1, 0, 0], r), turned([0, 1, 0], p)), turned([0, 0, 1], y));
  return [...m.slice(0, 9), ...xyz.map((v) => v * 1000)];
}

function box([x, y, z]) {
  const c = (i) => [i & 1 ? x / 2 : -x / 2, i & 2 ? y / 2 : -y / 2, i & 4 ? z / 2 : -z / 2], soup = [];
  for (const [a, b, d, e] of [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]]) soup.push(...c(a), ...c(b), ...c(d), ...c(a), ...c(d), ...c(e));
  return soup;
}
// a line of [radius, z] turned about z
function turnedLine(line) {
  const soup = [], at = ([r, z], k) => [r * Math.cos((2 * Math.PI * k) / ROUND), r * Math.sin((2 * Math.PI * k) / ROUND), z];
  for (let i = 0; i + 1 < line.length; i++) {
    for (let k = 0; k < ROUND; k++) {
      const a = at(line[i], k), b = at(line[i], (k + 1) % ROUND), c = at(line[i + 1], (k + 1) % ROUND), d = at(line[i + 1], k);
      if (line[i][0] > 0) soup.push(...a, ...b, ...c);
      if (line[i + 1][0] > 0) soup.push(...a, ...c, ...d);
    }
  }
  return soup;
}
const ball = (r) => turnedLine(Array.from({ length: ROUND / 2 + 1 }, (_, i) => { const a = (i * 2 * Math.PI) / ROUND - Math.PI / 2; return [i % (ROUND / 2) ? r * Math.cos(a) : 0, r * Math.sin(a)]; }));

function robot(b) {
  const t = new Tags(b, ["robot", "link", "visual", "collision", "origin", "box", "cylinder", "sphere", "mesh", "material", "color", "joint", "parent", "child", "axis", "limit", "mimic", "transmission", "gazebo", "macro", "include"]);
  const links = new Map(), joints = [], colours = new Map(), most = new Budget(MOST_PLACED, TOO_MANY_PARTS);
  let any = false, link = null, shape = null, joint = null, paint = null, aside = null, written = false;
  while (t.next()) {
    if (aside) { if (t.close && t.name === aside) aside = null; continue; }
    if (t.close) {
      if (t.name === "link") link = null;
      else if (t.name === "visual" || t.name === "collision") shape = null;
      else if (t.name === "joint") joint = null;
      else if (t.name === "material") paint = null;
      continue;
    }
    switch (t.name) {
      case "robot": any = true; break;
      // of the simulator and the motors, not of the shape
      case "transmission": case "gazebo": if (!t.empty) aside = t.name; break;
      case "macro": case "include": written = true; break;
      case "link": { most.take(); const n = (t.text("name") ?? "").slice(0, 200); if (links.has(n)) throw new Bad(DAMAGED); links.set(n, link = { name: n, visual: [], collision: [] }); if (t.empty) link = null; break; }
      case "visual": case "collision": if (link) { most.take(); shape = { m: HERE, is: null, material: null, colour: null }; link[t.name].push(shape); if (t.empty) shape = null; } break;
      case "origin": { const m = origin(three(t.text("xyz"), [0, 0, 0]), three(t.text("rpy"), [0, 0, 0])); if (shape) shape.m = m; else if (joint) joint.m = m; break; }
      case "box": if (shape) shape.is = { box: three(t.text("size"), null) ?? [0, 0, 0] }; break;
      case "cylinder": if (shape) shape.is = { r: t.num("radius"), long: t.num("length") }; break;
      case "sphere": if (shape) shape.is = { r: t.num("radius") }; break;
      case "mesh": if (shape) shape.is = { file: (t.text("filename") ?? "").slice(0, 1000), scale: three(t.text("scale"), [1, 1, 1]) }; break;
      case "material": { const n = t.text("name") ?? ""; if (shape) shape.material = n; paint = t.empty ? null : { name: n, shape }; break; }
      case "color": { const c = colour(t.text("rgba")); if (!paint || !c) break; if (paint.shape) paint.shape.colour = c; if (paint.name && !colours.has(paint.name)) { most.take(); colours.set(paint.name, c); } break; }
      case "joint": if (link) break; most.take(); joint = { name: t.text("name") ?? "", type: t.text("type"), m: HERE, axis: [1, 0, 0], low: NaN, high: NaN, like: null, parent: null, child: null }; joints.push(joint); if (t.empty) joint = null; break;
      case "parent": if (joint) joint.parent = t.text("link"); break;
      case "child": if (joint) joint.child = t.text("link"); break;
      case "axis": if (joint) joint.axis = three(t.text("xyz"), [1, 0, 0]); break;
      case "limit": if (joint) { joint.low = t.num("lower"); joint.high = t.num("upper"); } break;
      case "mimic": if (joint) joint.like = { of: t.text("joint"), by: t.num("multiplier"), and: t.num("offset") }; break;
      default:
    }
  }
  if (!any) throw new Bad("This is not a URDF file.");
  if (!links.size) throw new Bad(written ? "This robot is still to be put together by xacro." : "This robot has no links.");
  return { links, joints, colours };
}

// How far a joint is turned or moved at rest: not at all, or in the middle of
// where it can be, as RViz has it
function rest(joint, byName, deep = 0) {
  if (joint.like && deep < 32) {
    const of = byName.get(joint.like.of), { by, and } = joint.like;
    if (of) return rest(of, byName, deep + 1) * (Number.isFinite(by) ? by : 1) + (Number.isFinite(and) ? and : 0);
  }
  return joint.type !== "continuous" && (joint.low > 0 || joint.high < 0) && joint.low <= joint.high ? (joint.low + joint.high) / 2 : 0;
}

// `need(paths)` answers the bytes of the first of these there is, or null.
// { parts, placed, left }: `left` shapes that can't be shown
export async function urdf(b, at, need) {
  const { links, joints, colours } = robot(b);
  const byName = new Map(joints.map((j) => [j.name, j])), kids = new Map(), held = new Set();
  for (const j of joints) {
    if (!links.has(j.parent) || !links.has(j.child) || held.has(j.child)) throw new Bad(DAMAGED);
    held.add(j.child);
    if (!kids.has(j.parent)) kids.set(j.parent, []);
    kids.get(j.parent).push(j);
  }
  // each link has one parent at most: what no root leads to goes round in a ring
  const where = new Map(), todo = [...links.keys()].filter((n) => !held.has(n)).map((n) => [n, HERE]);
  while (todo.length) {
    const [n, m] = todo.pop();
    where.set(n, m);
    for (const j of kids.get(n) ?? []) {
      const q = rest(j, byName), moved = !q ? HERE : j.type === "prismatic" ? [1, 0, 0, 0, 1, 0, 0, 0, 1, ...j.axis.map((v) => (v / (Math.hypot(...j.axis) || 1)) * q * 1000)] : j.type === "revolute" || j.type === "continuous" ? turned(j.axis, q) : HERE;
      todo.push([j.child, then(moved, then(j.m, m))]);
    }
  }
  if (where.size !== links.size) throw new Bad(DAMAGED);

  const left = { triangles: new Budget(MOST_TRIANGLES, TOO_MANY), parts: new Budget(MOST_PARTS, TOO_MANY_PARTS) }, bytes = new Budget(MOST_BYTES * 2, "This robot's files are too large to be shown here.");
  const files = new Map(), parts = [], placed = [], made = new Map();
  const drawn = new Budget(MOST_TRIANGLES, TOO_MANY); // at every size it is wanted in
  let missing = 0;
  // a file's parts in millimetres; null where there is none that can be read
  const file = async (name) => {
    const paths = besides(name, at), end = /\.(stl|dae)$/i.exec(name)?.[1].toLowerCase(), key = paths.join("\n");
    if (!paths.length || !end) return null;
    if (!files.has(key)) {
      if (files.size >= MOST_FILES) throw new Bad(TOO_MANY_PARTS);
      files.set(key, null);
      const got = await need(paths);
      if (got) {
        bytes.take(got.length);
        try { files.set(key, (end === "stl" ? stl(got) : collada(got, left)).parts); } catch (e) { if (!(e instanceof Bad) || e.message === TOO_MANY || e.message === TOO_MANY_PARTS) throw e; }
      }
    }
    return files.get(key);
  };
  const shapes = async ({ is }) => {
    if (!is) return null;
    const key = JSON.stringify(is);
    if (made.has(key)) return made.get(key);
    let out = null;
    if (is.file !== undefined) {
      out = (await file(is.file))?.map((p) => {
        drawn.take(p.soup.length / 9);
        const s = is.scale.map((v) => v * 1000), soup = new Float32Array(p.soup), flip = s[0] * s[1] * s[2] < 0;
        for (let i = 0; i < soup.length; i++) soup[i] *= s[i % 3];
        if (flip) for (let i = 0; i < soup.length; i += 9) for (let k = 0; k < 3; k++) { const v = soup[i + 3 + k]; soup[i + 3 + k] = soup[i + 6 + k]; soup[i + 6 + k] = v; }
        return { colour: p.colour ?? null, soup };
      }) ?? null;
    } else {
      const all = is.box ?? (is.long !== undefined ? [is.r, is.long] : [is.r]);
      if (all.every((v) => v > 0 && v < 1e6)) out = [{ colour: null, soup: Float32Array.from(is.box ? box(is.box) : is.long !== undefined ? turnedLine([[0, -is.long / 2], [is.r, -is.long / 2], [is.r, is.long / 2], [0, is.long / 2]]) : ball(is.r), (v) => v * 1000) }];
    }
    made.set(key, out);
    if (out) for (const p of out) { left.parts.take(); p.of = new Map(); }
    return out;
  };
  for (const link of links.values()) {
    // a link nothing is drawn of: its simpler shape for collisions, where that can be
    let found = [];
    for (const kind of ["visual", "collision"]) {
      found = [];
      for (const s of link[kind]) { const p = await shapes(s); if (p) found.push([s, p]); else if (kind === "visual") missing++; }
      if (found.length) { if (kind === "collision") missing -= link.visual.length; break; }
      if (!link.visual.length) break;
    }
    for (const [s, all] of found) {
      const own = s.colour ?? colours.get(s.material) ?? null;
      for (const p of all) {
        const c = own ?? p.colour, key = String(c);
        if (!p.of.has(key)) { p.of.set(key, parts.length); parts.push({ name: link.name, colour: c, soup: p.soup }); }
        placed.push({ part: p.of.get(key), m: then(s.m, where.get(link.name)), name: link.name, path: [link.name], shade: c });
      }
    }
  }
  if (!placed.length) throw new Bad(missing ? "The shapes of this robot aren't in this repository, or can't be read." : "This robot has no shapes.");
  return { parts, placed, left: missing };
}
