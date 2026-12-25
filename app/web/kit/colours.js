// Colours, the sums between HEX, RGB, HSL and HSV (the menu: colour.js).
// r, g and b are 0 to 255, h degrees, the others 0 to 1.
"use strict";

export const two = (n) => Math.round(n).toString(16).padStart(2, "0").toUpperCase();
export const hex = ({ r, g, b }) => `#${two(r)}${two(g)}${two(b)}`;
// "#abc", "aabbcc" or "#aabbccdd"; null when it is none of these
export function fromHex(text) {
  let t = String(text).trim().replace(/^#/, "");
  if (/^[0-9a-f]{3,4}$/i.test(t)) t = [...t].map((c) => c + c).join("");
  if (!/^([0-9a-f]{6}|[0-9a-f]{8})$/i.test(t)) return null;
  const n = (i) => parseInt(t.slice(i, i + 2), 16);
  return { r: n(0), g: n(2), b: n(4), ...(t.length === 8 ? { a: n(6) / 255 } : {}) };
}
const hueOf = ({ r, g, b }, most, d) => (d === 0 ? 0 : 60 * (most === r ? ((g - b) / d + 6) % 6 : most === g ? (b - r) / d + 2 : (r - g) / d + 4));
// a whole number, never the -0 a sum's last digit can leave
const near = (n) => Math.round(n) || 0;
export function toHsv(c) {
  const most = Math.max(c.r, c.g, c.b), d = most - Math.min(c.r, c.g, c.b);
  return { h: hueOf(c, most, d), s: most ? d / most : 0, v: most / 255 };
}
export function fromHsv({ h, s, v }) {
  const f = (n) => { const k = (n + h / 60) % 6; return 255 * (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))); };
  return { r: near(f(5)), g: near(f(3)), b: near(f(1)) };
}
export function toHsl(c) {
  const most = Math.max(c.r, c.g, c.b), least = Math.min(c.r, c.g, c.b), d = most - least, l = (most + least) / 510;
  return { h: hueOf(c, most, d), s: d ? d / 255 / (1 - Math.abs(2 * l - 1)) : 0, l };
}
export function fromHsl({ h, s, l }) {
  const a = s * Math.min(l, 1 - l);
  const f = (n) => { const k = (n + h / 30) % 12; return 255 * (l - a * Math.max(-1, Math.min(k - 3, 9 - k, 1))); };
  return { r: near(f(0)), g: near(f(8)), b: near(f(4)) };
}
