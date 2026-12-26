// Pictures and tables made up for the viewers' tests.
import { deflateSync, crc32 } from "node:zlib";

// a PNG of `w` by `h`, each point `at(x, y)` -> [r, g, b, a]
export function png(w, h, at) {
  const raw = Buffer.alloc((w * 4 + 1) * h);
  for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) raw.set(at(x, y), y * (w * 4 + 1) + 1 + x * 4);
  return wrapped(w, h, deflateSync(raw));
}
// the size it says, whatever is in it
export function wrapped(w, h, data) {
  const chunk = (name, body) => { const b = Buffer.concat([Buffer.from(name), body]), out = Buffer.alloc(b.length + 8); out.writeUInt32BE(body.length); b.copy(out, 4); out.writeUInt32BE(crc32(b), b.length + 4); return out; };
  const head = Buffer.alloc(13);
  head.writeUInt32BE(w); head.writeUInt32BE(h, 4); head.set([8, 6, 0, 0, 0], 8);
  return Buffer.concat([Buffer.from([0x89, 80, 78, 71, 13, 10, 26, 10]), chunk("IHDR", head), chunk("IDAT", data), chunk("IEND", Buffer.alloc(0))]);
}
export const svgOf = (inner, attrs = 'viewBox="0 0 200 100"') => Buffer.from(`<?xml version="1.0"?>\n<svg xmlns="http://www.w3.org/2000/svg" xmlns:xlink="http://www.w3.org/1999/xlink" ${attrs}>${inner}</svg>`);

// A drawing with what real ones use, to be drawn the same before and after it
// is made anew: styles by class, tag, id and place, what is handed down, paint
// and shapes used from elsewhere, holes, masks, markers, text, groups in groups
export const rich = svgOf(`<style type="text/css"><![CDATA[ /* a note */ .a, .b { fill: #b3401f } .b { fill: url(#sun); stroke: #16304f; stroke-width: 2px }
    g.deep > rect { fill: rgb(29, 92, 66) } g .late { fill: #1d4470 !important } #one { opacity: .5 } @media print { .a { fill: red } } ]]></style>
  <defs><linearGradient id="base"><stop offset="0" stop-color="#e0a21b"/><stop offset="100%" style="stop-color:#b3401f;stop-opacity:.8"/></linearGradient>
    <linearGradient id="sun" xlink:href="#base" gradientTransform="rotate(45)"/>
    <g fill="#1d5c42"><pattern id="dots" width="8" height="8" patternUnits="userSpaceOnUse"><circle cx="4" cy="4" r="2.5"/></pattern></g>
    <clipPath id="round"><circle cx="150" cy="30" r="22"/></clipPath><mask id="fade"><rect width="200" height="120" fill="url(#base)"/></mask>
    <marker id="tip" markerWidth="6" markerHeight="6" refX="3" refY="3" orient="auto"><path d="M0 0L6 3L0 6z"/></marker>
    <symbol id="leaf" viewBox="0 0 10 10"><path d="M5 0C9 4 9 7 5 10C1 7 1 4 5 0z"/></symbol>
    <filter id="soft"><feGaussianBlur stdDeviation="1.5"/><feOffset dx="1" dy="1" result="o"/><feMerge><feMergeNode in="o"/><feMergeNode in="SourceGraphic"/></feMerge></filter></defs>
  <rect class="a" x="5" y="5" width="30" height="20"/><rect class="b" x="40" y="5" width="30" height="20" rx="4"/><rect id="one" x="75" y="5" width="30" height="20" fill="#333"/>
  <g class="deep" transform="translate(5 35)"><rect width="20" height="20"/><g opacity=".6"><rect width="20" height="20" x="10" y="8" fill="#e0a21b"/><rect class="late" x="22" width="12" height="20"/></g></g>
  <rect x="120" y="5" width="60" height="50" fill="url(#dots)" clip-path="url(#round)" stroke="black"/><rect x="60" y="35" width="50" height="30" fill="#16304f" mask="url(#fade)"/>
  <g fill="#1d5c42" stroke="#16304f" stroke-width=".5"><use href="#leaf" x="5" y="70" width="20" height="30"/><use xlink:href="#leaf" x="30" y="70" width="20" height="30" fill="#b3401f"/></g>
  <polyline points="60,75 80,95 100,75 115,95" fill="none" stroke="#333" stroke-width="2" stroke-dasharray="6 2" marker-end="url(#tip)" marker-start="url(#tip)"/>
  <text x="120" y="80" font-size="12" font-family="'DejaVu Sans', sans-serif">Say <tspan font-weight="bold" fill="#b3401f">&quot;<![CDATA[a<b]]>&#x22;</tspan></text>
  <circle cx="150" cy="100" r="8" fill="#e0a21b" filter="url(#soft)"/><ellipse cx="180" cy="100" rx="12" ry="6" style="fill:none;stroke:hsl(200, 60%, 40%);stroke-width:3"/>`, 'viewBox="0 0 200 120"');
