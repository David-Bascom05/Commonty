// Colours as numbers: hex, RGB, HSL, and the HSV a picker's field is in.
// r, g, b 0 to 255; h 0 to 360; s, l, v and a 0 to 1
"use strict";

const clamp = (x, hi = 1) => Math.max(0, Math.min(hi, x));
const two = (n) => Math.round(clamp(n, 255)).toString(16).padStart(2, "0").toUpperCase();

export function hsvToRgb({ h, s, v }) {
  const f = (n) => { const k = (n + h / 60) % 6; return (v - v * s * Math.max(0, Math.min(k, 4 - k, 1))) * 255; };
  return { r: f(5), g: f(3), b: f(1) };
}
export function rgbToHsv({ r, g, b }) {
  const v = Math.max(r, g, b), d = v - Math.min(r, g, b);
  const h = !d ? 0 : v === r ? ((g - b) / d + 6) % 6 : v === g ? (b - r) / d + 2 : (r - g) / d + 4;
  return { h: h * 60, s: v ? d / v : 0, v: v / 255 };
}
export function hsvToHsl({ h, s, v }) {
  const l = v * (1 - s / 2), m = Math.min(l, 1 - l);
  return { h, s: m ? (v - l) / m : 0, l };
}
export function hslToHsv({ h, s, l }) {
  const v = l + s * Math.min(l, 1 - l);
  return { h, s: v ? 2 * (1 - l / v) : 0, v };
}
// "#RRGGBB", with the alpha behind it only when it is not whole
export function toHex({ r, g, b, a = 1 }) {
  const al = two(a * 255);
  return `#${two(r)}${two(g)}${two(b)}${al === "FF" ? "" : al}`;
}
// what a person types: #abc, abcdef, #rrggbbaa; null when it is none
export function fromHex(text) {
  let t = text.trim().replace(/^#/u, "");
  if (!/^[0-9a-f]+$/iu.test(t) || ![3, 4, 6, 8].includes(t.length)) return null;
  if (t.length < 6) t = [...t].map((c) => c + c).join("");
  const n = (i) => parseInt(t.slice(i, i + 2), 16);
  return { r: n(0), g: n(2), b: n(4), a: t.length === 8 ? n(6) / 255 : 1 };
}
// "29, 92, 66" as RGB or "155, 52, 24" as HSL, in the picker's HSV; three
// numbers in their ranges, or null
export function fromParts(kind, text) {
  const n = text.replace(/[a-z()%°]/giu, " ").split(/[\s,/]+/u).filter(Boolean).map(Number);
  const top = kind === "rgb" ? [255, 255, 255] : [360, 100, 100];
  if (n.length !== 3 || n.some((x, i) => !(x >= 0 && x <= top[i]))) return null;
  return kind === "rgb" ? rgbToHsv({ r: n[0], g: n[1], b: n[2] }) : hslToHsv({ h: n[0] % 360, s: n[1] / 100, l: n[2] / 100 });
}
export function write(kind, hsv) {
  const c = hsvToRgb(hsv);
  if (kind === "hex") return toHex({ ...c, a: hsv.a });
  if (kind === "rgb") return [c.r, c.g, c.b].map(Math.round).join(", ");
  const { h, s, l } = hsvToHsl(hsv);
  return [h % 360, s * 100, l * 100].map(Math.round).join(", ");
}
// `list` with `hex` first, once, at most `max` long
export function remember(list, hex, max = 8) {
  return [hex, ...list.filter((x) => x !== hex)].slice(0, max);
}
