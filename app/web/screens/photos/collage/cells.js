// Where each photo of a collage's page is, in fractions of the page's shorter
// side: the same sums as the device's (core/photos/collage/src/cells.rs), held
// together by its tests/cells.json; and the lines between photos, to drag.
"use strict";

const ASKEW = [-0.8, 0.7, -0.35, 0.9, -0.6, 0.45, -0.9, 0.3, 0.6];
export const LEAST = 0.03; // no line is dragged nearer to another than this

// a page's sides, its shorter one 1
export const sides = (aspect) => [Math.max(1, aspect), Math.max(1, 1 / aspect)];

function inArea(page, area, [pw, ph]) {
  const gap = area.gap ?? page.gap ?? 0, edge = page.edge ?? 0, at = area.at;
  // the page's edge is kept by what touches it
  const l = at.x <= 0.0005 ? edge : 0, t = at.y <= 0.0005 ? edge : 0, r = at.x + at.w >= 0.9995 ? edge : 0, b = at.y + at.h >= 0.9995 ? edge : 0;
  return { gap, x: at.x * pw + l, y: at.y * ph + t, w: Math.max(0.001, at.w * pw - l - r), h: Math.max(0.001, at.h * ph - t - b) };
}

// each part of a divided place, with what it is divided into
function divide(node, box, each) {
  if (typeof node === "string") { each(node, box); return; }
  const all = node.parts.reduce((n, p) => n + p.share, 0);
  let at = 0;
  const boxes = node.parts.map((p) => {
    const s = p.share / all, b = node.across ? { x: box.x + box.w * at, y: box.y, w: box.w * s, h: box.h } : { x: box.x, y: box.y + box.h * at, w: box.w, h: box.h * s };
    at += s;
    return b;
  });
  each(node, box, boxes);
  node.parts.forEach((p, i) => divide(p.node, boxes[i], each));
}

// [{ tile, x, y, w, h, turn, round }] in the order they are drawn
export function cells(page, aspect) {
  const [pw, ph] = sides(aspect), out = [];
  if (page.free) {
    for (const t of page.tiles) if (t.at) out.push({ tile: t.id, x: t.at.x * pw - (t.at.w ?? 0) / 2, y: t.at.y * ph - (t.at.h ?? 0) / 2, w: t.at.w ?? 0, h: t.at.h ?? 0, turn: t.at.turn ?? 0, round: page.round ?? 0 });
    return out;
  }
  for (const area of page.areas) {
    if (!area.tree) continue;
    const { gap, x, y, w, h } = inArea(page, area, [pw, ph]), round = area.round ?? page.round ?? 0;
    const cx = x + w / 2, cy = y + h / 2, a = ((area.turn ?? 0) * Math.PI) / 180, sin = Math.sin(a), cos = Math.cos(a);
    let i = 0;
    // each place gives half a gap on every side; the outer halves are not there
    divide(area.tree, { x: x - gap / 2, y: y - gap / 2, w: w + gap, h: h + gap }, (node, b) => {
      if (typeof node !== "string") return;
      const tw = Math.max(0.001, b.w - gap), th = Math.max(0.001, b.h - gap), dx = b.x + gap / 2 + tw / 2 - cx, dy = b.y + gap / 2 + th / 2 - cy;
      const mx = cx + dx * cos - dy * sin, my = cy + dx * sin + dy * cos;
      out.push({ tile: node, x: mx - tw / 2, y: my - th / 2, w: tw, h: th, turn: (area.turn ?? 0) + (area.askew ?? 0) * ASKEW[i++ % ASKEW.length], round });
    });
  }
  return out;
}

// the lines between photos: where each is, and what it divides. Those of an
// area that is turned are not dragged
export function lines(page, aspect) {
  const out = [];
  if (page.free) return out;
  page.areas.forEach((area, n) => {
    if (!area.tree || area.turn) return;
    const { gap, x, y, w, h } = inArea(page, area, sides(aspect));
    divide(area.tree, { x: x - gap / 2, y: y - gap / 2, w: w + gap, h: h + gap }, (node, box, boxes) => {
      if (typeof node === "string") return;
      for (let i = 1; i < boxes.length; i++) {
        const b = boxes[i];
        out.push({ area: n, node, i, across: node.across, gap, long: node.across ? box.w : box.h,
          ...(node.across ? { x: b.x, y: box.y + gap / 2, w: 0, h: box.h - gap } : { x: box.x + gap / 2, y: b.y, w: box.w - gap, h: 0 }) });
      }
    });
  });
  return out;
}

// how small the smallest photo in a part is that way, of the part
function smallest(node, across) {
  if (typeof node === "string") return 1;
  const all = node.parts.reduce((n, p) => n + p.share, 0);
  return Math.min(...node.parts.map((p) => smallest(p.node, across) * (node.across === across ? p.share / all : 1)));
}

// a line moved by `by`, of the page's shorter side, from where its parts were
// `was`: the shares of the two beside it. Both stay large enough to take hold of
export function dragged(line, was, by) {
  const { parts, across } = line.node, all = was.reduce((a, b) => a + b, 0), i = line.i;
  const least = (k) => ((LEAST + line.gap) / smallest(parts[k].node, across) / line.long) * all;
  const both = was[i - 1] + was[i], a = Math.min(least(i - 1), both / 2), b = Math.min(least(i), both / 2);
  const first = Math.min(both - b, Math.max(a, was[i - 1] + (by / line.long) * all));
  return [first, both - first];
}

export function faces(t) {
  if (!t.faces?.length) return null;
  const of = (f, g) => f(...t.faces.map(g));
  return [of(Math.min, (f) => f.x), of(Math.min, (f) => f.y), of(Math.max, (f) => f.x + f.w), of(Math.max, (f) => f.y + f.h)];
}
function eye(t, w, h) {
  const u = faces(t), focus = t.focus ?? [0.5, 0.5];
  if (!u) return focus;
  const one = (from, to, size, want) => (to - from >= size ? (from + to) / 2 : Math.min(from + size / 2, Math.max(to - size / 2, want)));
  return [one(u[0], u[2], w, focus[0]), one(u[1], u[3], h, focus[1])];
}
// what of a photo just fills its place, in fractions of it
const filling = (t, w, h) => { const a = t.w / t.h, c = w / h; return c < a ? [c / a, 1] : [1, a / c]; };

// the part of a photo that its place shows: past 0 or 1 where it is shown
// smaller than its place
export function viewBox(t, w, h) {
  const [fw, fh] = filling(t, w, h), v = viewOf(t, w, h), vw = fw / v.zoom, vh = fh / v.zoom;
  const hold = (m, s) => (s >= 1 ? 0.5 - s / 2 : Math.min(1 - s, Math.max(0, m - s / 2)));
  return { x: hold(v.x, vw), y: hold(v.y, vh), w: vw, h: vh };
}
// its view as it stands, moved by the person or not
export function viewOf(t, w, h) {
  const [fw, fh] = filling(t, w, h);
  if (!t.view) { const [x, y] = eye(t, fw, fh); return { x, y, zoom: 1 }; }
  return { ...t.view, zoom: Math.max(Math.min(fw, fh), t.view.zoom) };
}
// moved by dx, dy and made larger by `by` round a point of the place, all in
// fractions of the place; no further than its edges
export function viewed(t, w, h, { dx = 0, dy = 0, by = 1, px = 0.5, py = 0.5 }) {
  const [fw, fh] = filling(t, w, h), was = viewOf(t, w, h), box = viewBox(t, w, h);
  const zoom = Math.min(12, Math.max(Math.min(fw, fh), was.zoom * by)), vw = fw / zoom, vh = fh / zoom;
  const x = box.x + px * box.w - px * vw - dx * vw + vw / 2, y = box.y + py * box.h - py * vh - dy * vh + vh / 2;
  const hold = (m, s) => (s >= 1 ? 0.5 : Math.min(1 - s / 2, Math.max(s / 2, m)));
  return { x: hold(x, vw), y: hold(y, vh), zoom };
}
// the least a photo is shown: whole, in its place
export const leastZoom = (t, w, h) => Math.min(...filling(t, w, h));
