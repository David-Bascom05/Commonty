// What Adjust's own controls work out on the page: a curve as it is drawn
// under its points, and which of the mixer's colours a colour is. The photo is
// the device's to draw (photos-render, adjust).
"use strict";

export const COLOURS = ["red", "orange", "yellow", "green", "aqua", "blue", "purple", "magenta"];
// where each stands round OKLab's circle, in degrees (adjust/mod.rs, EIGHT)
export const HUES = [29, 56, 105, 142, 195, 260, 300, 340];
// how many points a curve may have (photos-core, adjust.rs)
export const MOST_POINTS = 16;

// the nearest of them to a colour { r, g, b }, or null for a grey
export function colourOf({ r, g, b }) {
  const [x, y, z] = [r, g, b].map((v) => (v / 255 <= 0.04045 ? v / 255 / 12.92 : ((v / 255 + 0.055) / 1.055) ** 2.4));
  const l = Math.cbrt(0.4122214708 * x + 0.5363325363 * y + 0.0514459929 * z), m = Math.cbrt(0.2119034982 * x + 0.6806995451 * y + 0.1073969566 * z), s = Math.cbrt(0.0883024619 * x + 0.2817188376 * y + 0.6299787005 * z);
  const a = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s, c = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
  if (Math.hypot(a, c) < 0.02) return null;
  const deg = (Math.atan2(c, a) * 180) / Math.PI;
  const far = (h) => Math.abs(((deg - h + 540) % 360) - 180);
  return COLOURS[HUES.reduce((best, h, i) => (far(h) < far(HUES[best]) ? i : best), 0)];
}

// a point put on a curve, moved or taken away; the two ends are always there.
// What comes back is from left to right, each apart from the next
export const straight = () => [[0, 0], [1, 1]];
const held = (v, lo, hi) => Math.min(hi, Math.max(lo, v));
const tidy = (v) => Math.round(v * 1000) / 1000;
export function moved(points, i, [x, y]) {
  const at = held(x, i ? points[i - 1][0] + 0.01 : 0, i < points.length - 1 ? points[i + 1][0] - 0.01 : 1);
  return points.map((p, n) => (n === i ? [tidy(at), tidy(held(y, 0, 1))] : p));
}
export function put(points, [x, y]) {
  const i = points.findIndex((p) => p[0] > x);
  if (i < 1 || points.length >= MOST_POINTS || x - points[i - 1][0] < 0.01 || points[i][0] - x < 0.01) return null;
  return { points: [...points.slice(0, i), [tidy(x), tidy(held(y, 0, 1))], ...points.slice(i)], i };
}
export const taken = (points, i) => (i > 0 && i < points.length - 1 ? points.filter((_, n) => n !== i) : points);
export const plainCurve = (points) => points.length === 2 && points.every(([x, y], i) => x === i && y === i);

// the curve through its points as the device draws it (adjust/tone.rs, Points):
// for each piece its two points and the two between that bend it
export function pieces(points) {
  const n = points.length, d = points.slice(1).map(([x, y], i) => (y - points[i][1]) / (x - points[i][0]));
  const slope = points.map(([x], i) => {
    if (i === 0) return d[0];
    if (i === n - 1) return d[n - 2];
    if (d[i - 1] * d[i] <= 0) return 0;
    const a = x - points[i - 1][0], b = points[i + 1][0] - x;
    return (3 * (a + b)) / ((2 * b + a) / d[i - 1] + (b + 2 * a) / d[i]);
  });
  return points.slice(1).map((q, i) => { const p = points[i], h = (q[0] - p[0]) / 3; return [p, [p[0] + h, p[1] + h * slope[i]], [q[0] - h, q[1] - h * slope[i + 1]], q]; });
}
