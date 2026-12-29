// What Monty has from the start in mania mode (docs/design/monty.md): the
// same little programs he writes himself, run in the same sealed box.
"use strict";

const SHADOW = "front.shadowColor = 'rgba(10, 20, 40, .35)'; front.shadowBlur = 3; front.shadowOffsetY = 1;";

export const MADE = [
  { id: "made-headphones", name: "Headphones", reason: "I work better with music.", worn: true, code: `const kind = "worn", name = "Headphones", reason = "I work better with music.";
function draw() {
  behind.onHead(); behind.lineCap = "round";
  for (const [wide, ink] of [[8, "#e9edf5"], [6, "#2b2f3a"]]) { behind.lineWidth = wide; behind.strokeStyle = ink; behind.beginPath(); behind.arc(0, -2, 29, Math.PI, 0); behind.stroke(); }
  front.onHead(); ${SHADOW}
  for (const side of [-1, 1]) {
    front.fillStyle = "#e2574c"; front.beginPath(); front.roundRect(side * 27 - 6, -11, 12, 22, 6); front.fill();
    front.fillStyle = "#2b2f3a"; front.beginPath(); front.roundRect(side * 22 - 2, -9, 4, 18, 2); front.fill();
    front.fillStyle = "rgba(255, 255, 255, .45)"; front.beginPath(); front.roundRect(side * 29 - 1.5, -7, 3, 8, 1.5); front.fill();
  }
}` },
  { id: "made-hat", name: "Woolly hat", reason: "There is a draught in this corner.", worn: true, code: `const kind = "worn", name = "Woolly hat", reason = "There is a draught in this corner.";
function draw() {
  front.onHead(); front.rotate(-0.07); ${SHADOW}
  front.fillStyle = "#d8483e"; front.beginPath(); front.moveTo(-25, -17); front.bezierCurveTo(-25, -46, 25, -46, 25, -17); front.closePath(); front.fill();
  front.shadowBlur = 0; front.shadowOffsetY = 0;
  front.save(); front.clip();
  front.strokeStyle = "rgba(255, 255, 255, .28)"; front.lineWidth = 2;
  for (let x = -20; x <= 20; x += 8) { front.beginPath(); front.moveTo(x, -16); front.quadraticCurveTo(x * 0.9, -34, x * 0.2, -42); front.stroke(); }
  front.fillStyle = "#fff"; for (let x = -24; x < 26; x += 8) { front.beginPath(); front.moveTo(x, -24); front.lineTo(x + 4, -29); front.lineTo(x + 8, -24); front.lineTo(x + 4, -20); front.fill(); }
  front.restore();
  front.fillStyle = "#f4f1ea"; front.beginPath(); front.roundRect(-29, -21, 58, 9, 4.5); front.fill();
  front.strokeStyle = "rgba(90, 80, 60, .3)"; front.lineWidth = 1; for (let x = -24; x < 28; x += 5) { front.beginPath(); front.moveTo(x, -19); front.lineTo(x, -14); front.stroke(); }
  front.fillStyle = "#f4f1ea"; for (let i = 0; i < 12; i++) { const a = i * Math.PI / 6; front.beginPath(); front.arc(5 * Math.cos(a), -43 + 5 * Math.sin(a), 3.4, 0, 7); front.fill(); }
}` },
  { id: "made-flowers", name: "Crown of flowers", reason: "Somebody has to be spring here.", worn: true, code: `const kind = "worn", name = "Crown of flowers", reason = "Somebody has to be spring here.";
function draw() {
  front.onHead(); ${SHADOW}
  front.strokeStyle = "#4f8f4a"; front.lineWidth = 4; front.beginPath(); front.ellipse(0, -13, 26, 10, 0, Math.PI * 1.02, Math.PI * 1.98); front.stroke();
  front.shadowBlur = 0; front.shadowOffsetY = 0;
  for (let i = 0; i < 9; i++) { const a = Math.PI * (1.06 + i * 0.11), x = 26 * Math.cos(a), y = -14 + 10 * Math.sin(a); front.save(); front.translate(x, y); front.rotate(a + (i % 2 ? 0.7 : -0.5)); front.fillStyle = "#6cb361"; front.beginPath(); front.ellipse(0, -5, 2.4, 5.5, 0, 0, 7); front.fill(); front.restore(); }
  const inks = ["#ff8fab", "#ffd166", "#ffffff", "#c79bff", "#ff8fab"];
  for (let i = 0; i < 5; i++) {
    const a = Math.PI * (1.1 + i * 0.2), x = 26 * Math.cos(a), y = -15 + 11 * Math.sin(a), size = i === 2 ? 4.2 : 3.6;
    front.save(); front.translate(x, y); front.fillStyle = inks[i]; front.strokeStyle = "rgba(60, 50, 90, .35)"; front.lineWidth = 0.6;
    for (let k = 0; k < 5; k++) { front.beginPath(); front.arc(size * Math.cos(k * 1.2566), size * Math.sin(k * 1.2566), size * 0.8, 0, 7); front.fill(); front.stroke(); }
    front.fillStyle = i === 1 ? "#d9822b" : "#f6b73c"; front.beginPath(); front.arc(0, 0, size * 0.62, 0, 7); front.fill(); front.restore();
  }
}` },
  { id: "made-star", name: "A star falls", reason: "It is a clear night, and somebody has to make a wish.", worn: false, code: `const kind = "scene", name = "A star falls", reason = "It is a clear night, and somebody has to make a wish.", seconds = 7;
const ease = (x) => { const v = Math.max(0, Math.min(1, x)); return v * v * (3 - 2 * v); };
function star(g, x, y, r, turn) { g.save(); g.translate(x, y); g.rotate(turn); g.beginPath(); for (let i = 0; i < 10; i++) { const a = i * Math.PI / 5 - Math.PI / 2, l = i % 2 ? r * 0.45 : r; g.lineTo(l * Math.cos(a), l * Math.sin(a)); } g.closePath(); g.fill(); g.stroke(); g.restore(); }
const dust = Array.from({ length: 16 }, () => ({ a: Math.random() * 6.28, v: 8 + Math.random() * 16, s: 1 + Math.random() * 1.6 }));
function draw(t) {
  const fall = ease(t / 1.8), x = -95 + 62 * fall, y = -118 + 128 * fall * fall;
  front.strokeStyle = "#c98a12"; front.lineWidth = 1; front.lineJoin = "round"; front.fillStyle = "#ffd45e";
  if (t < 1.8) {
    const trail = behind.createLinearGradient(x, y, x - 26, y - 40); trail.addColorStop(0, "rgba(255, 205, 80, .8)"); trail.addColorStop(1, "rgba(255, 205, 80, 0)");
    behind.strokeStyle = trail; behind.lineWidth = 7; behind.lineCap = "round"; behind.beginPath(); behind.moveTo(x, y); behind.lineTo(x - 26, y - 40); behind.stroke();
    star(front, x, y, 8, t * 5);
    face({ look: "surprised", lookX: -4 + fall, lookY: -4 + 7 * fall, tilt: -8, eyes: 1.1 });
    return;
  }
  const wish = t - 1.8;
  if (wish < 0.7) for (const d of dust) { front.globalAlpha = 1 - wish / 0.7; front.beginPath(); front.arc(-33 + d.v * wish * 1.6 * Math.cos(d.a), 10 + d.v * wish * 1.6 * Math.sin(d.a), d.s, 0, 7); front.fill(); }
  front.globalAlpha = 1;
  if (wish < 1) { star(front, -33, 10, 8, 0.2 * Math.sin(wish * 9)); face({ look: "wonder", lookX: -4, lookY: 3, tilt: -10 }); return; }
  if (wish < 3) { const up = ease((wish - 1) / 1.8); star(front, -33 + 33 * up, 10 - 62 * up, 8 + 3 * up, up * 6.28); face({ look: "look", lidLeft: 1, lidRight: 1, tilt: 6 * Math.sin(wish * 2), mouth: 0.8 }); return; }
  const last = ease((wish - 3) / 1.6);
  front.globalAlpha = 1 - last; star(front, 0, -52 - 34 * last, 11 - 7 * last, 6.28 + last * 4);
  face({ look: "happy", y: -7 * Math.abs(Math.sin(last * 6.28)) * (1 - last), lookY: -4 });
}` },
  { id: "made-butterfly", name: "Hold still", reason: "A butterfly took me for a flower.", worn: false, code: `const kind = "scene", name = "Hold still", reason = "A butterfly took me for a flower.", seconds = 9;
const ease = (x) => { const v = Math.max(0, Math.min(1, x)); return v * v * (3 - 2 * v); };
function butterfly(x, y, beat, lean) {
  front.save(); front.translate(x, y); front.rotate(lean); front.strokeStyle = "#7a3b12"; front.lineWidth = 0.8;
  for (const side of [-1, 1]) { front.save(); front.scale(side * (0.25 + 0.75 * Math.abs(Math.cos(beat))), 1);
    front.fillStyle = "#ff9f40"; front.beginPath(); front.ellipse(6.5, -4, 7, 5.2, -0.6, 0, 7); front.fill(); front.stroke();
    front.fillStyle = "#ffc670"; front.beginPath(); front.ellipse(5, 3.6, 4.6, 3.8, 0.7, 0, 7); front.fill(); front.stroke();
    front.fillStyle = "#fff"; front.beginPath(); front.arc(9.5, -5.5, 1.3, 0, 7); front.fill(); front.restore(); }
  front.strokeStyle = "#4a2a14"; front.lineWidth = 2.2; front.lineCap = "round"; front.beginPath(); front.moveTo(0, -4); front.lineTo(0, 5); front.stroke();
  front.lineWidth = 0.8; for (const side of [-1, 1]) { front.beginPath(); front.moveTo(0, -4); front.quadraticCurveTo(side * 2, -8, side * 4, -9); front.stroke(); } front.restore();
}
function draw(t) {
  let x, y, beat = t * 16, lean;
  if (t < 3.4) { const s = ease(t / 3.4); x = -100 + 100 * s + 14 * Math.sin(t * 3) * (1 - s); y = -90 + 61 * s + 16 * Math.sin(t * 4.2) * (1 - s); lean = 0.4 * Math.cos(t * 3); face({ look: t < 1 ? "look" : "wonder", lookX: Math.max(-4, x / 12), lookY: -3.5, tilt: -6 * (1 - s) }); }
  else if (t < 6.2) { const on = t - 3.4; x = 0; y = -29 - (on < 0.3 ? 3 * (1 - on / 0.3) : 0); beat = on * 2.2; lean = 0; face({ look: on < 1 ? "surprised" : "happy", lookY: -4, eyes: on < 1 ? 1.15 : 1, high: 1 - 0.03 * Math.sin(on * 3), browLeft: on < 1 ? -8 : 0, browRight: on < 1 ? 8 : 0 }); }
  else { const s = ease((t - 6.2) / 2.3); x = -92 * s; y = -29 - 88 * s + 10 * Math.sin(t * 5) * s; lean = -0.6; front.globalAlpha = 1 - ease((t - 8) / 0.8); face({ look: t < 8 ? "look" : "sleepy", lookX: -4 * s, lookY: -4, tilt: -12 * s * (1 - ease((t - 8.2) / 0.8)), mouth: 0.8 }); }
  butterfly(x, y, beat, lean);
}` },
  { id: "made-rain", name: "One cloud", reason: "It only rains on me.", worn: false, code: `const kind = "scene", name = "One cloud", reason = "It only rains on me.", seconds = 9;
const ease = (x) => { const v = Math.max(0, Math.min(1, x)); return v * v * (3 - 2 * v); };
const drops = Array.from({ length: 22 }, () => ({ x: -26 + Math.random() * 52, at: Math.random(), v: 0.9 + Math.random() * 0.5 }));
function cloud(x, y, dark) { front.save(); front.translate(x, y); front.shadowColor = "rgba(20, 30, 60, .4)"; front.shadowBlur = 5; front.fillStyle = dark ? "#8b97ab" : "#d5dce8"; front.beginPath(); for (const [cx, cy, r] of [[-18, 3, 10], [-7, -5, 13], [9, -3, 12], [20, 4, 9]]) { front.moveTo(cx + r, cy); front.arc(cx, cy, r, 0, 7); } front.rect(-18, 2, 38, 11); front.fill(); front.restore(); }
function draw(t) {
  const come = ease(t / 1.4), go = ease((t - 7) / 1.6), x = -120 * (1 - come) - 120 * go, open = ease((t - 3.6) / 0.5) * (1 - ease((t - 7.2) / 0.5)), wet = t > 1.7 && t < 6.6;
  const top = open > 0.3 ? -56 : -27;
  if (wet) { front.strokeStyle = "#5b9bea"; front.lineWidth = 2; front.lineCap = "round"; for (const d of drops) { const f = (t * d.v + d.at) % 1, y = -84 + f * 74, end = open > 0.3 ? -46 + (d.x * d.x) / 32 : -20 + (d.x * d.x) / 40; if (y > end) continue; front.globalAlpha = 0.9; front.beginPath(); front.moveTo(d.x, y); front.lineTo(d.x, Math.min(end, y + 6)); front.stroke(); } front.globalAlpha = 1; }
  if (t < 8.7) cloud(x, -92, wet);
  if (open > 0) {
    behind.strokeStyle = "#5a3a22"; behind.lineWidth = 2.6; behind.lineCap = "round"; behind.beginPath(); behind.moveTo(-4, -30 - 20 * open); behind.lineTo(-29, 8); behind.quadraticCurveTo(-32, 15, -36, 9); behind.stroke();
    front.save(); front.translate(-4, -30 - 20 * open); front.rotate(-0.08); front.scale(0.15 + 0.85 * open, open); front.shadowColor = "rgba(10, 20, 40, .35)"; front.shadowBlur = 3;
    for (let i = 0; i < 6; i++) { front.fillStyle = i % 2 ? "#ffd166" : "#ef5d60"; front.beginPath(); front.moveTo(0, -14); front.quadraticCurveTo(-40 + i * 13.4, -8, -40 + i * 13.4, 12); front.quadraticCurveTo(-33 + i * 13.4, 7, -26.6 + i * 13.4, 12); front.quadraticCurveTo(-26.6 + i * 13.4, -8, 0, -14); front.fill(); }
    front.restore();
  }
  if (t < 1.7) face({ look: "look", lookX: -4 * (1 - come), lookY: -4, tilt: -5 });
  else if (t < 3.6) face({ look: "grumpy", tilt: 3 * Math.sin(t * 14), high: 0.95, mouth: 0.7 });
  else if (t < 7) face({ look: "happy", tilt: 5 * Math.sin((t - 3.6) * 3), y: -2 * Math.abs(Math.sin((t - 3.6) * 3)) });
  else face({ look: t < 8.2 ? "wink" : "look", lookX: -3 * (1 - go), lookY: -3 });
}` },
  { id: "made-juggle", name: "Three balls", reason: "I practised this all night.", worn: false, code: `const kind = "scene", name = "Three balls", reason = "I practised this all night.", seconds = 8;
const inks = ["#ef5d60", "#ffd166", "#4db6a9"];
function ball(x, y, ink) { front.shadowColor = "rgba(10, 20, 40, .35)"; front.shadowBlur = 3; front.fillStyle = ink; front.beginPath(); front.arc(x, y, 6, 0, 7); front.fill(); front.shadowBlur = 0; front.fillStyle = "rgba(255, 255, 255, .6)"; front.beginPath(); front.arc(x - 2, y - 2, 1.7, 0, 7); front.fill(); }
const at = (t, i) => { const p = (t * 0.62 + i / 3) % 1, over = p < 0.5, s = over ? p * 2 : (p - 0.5) * 2; return [over ? -34 + 62 * s : 28 - 62 * s, 6 - (over ? 74 : 56) * 4 * s * (1 - s) * 0.95]; };
function draw(t) {
  const last = 4.6;
  if (t < last) { const all = inks.map((_, i) => at(t, i)); all.forEach(([x, y], i) => ball(x, y, inks[i])); const high = all.reduce((a, b) => (b[1] < a[1] ? b : a)); face({ look: t < 3.4 ? "look" : "happy", lookX: high[0] / 9, lookY: -4, tilt: 4 * Math.sin(t * 4), x: 2 * Math.sin(t * 4) }); return; }
  const s = t - last;
  inks.forEach((ink, i) => { const [x, y] = at(last, i); if (i === 0) { const hop = Math.max(0, 1 - s * 1.2); ball(x + (-46 - x) * Math.min(1, s * 2), Math.min(38, y + 160 * s * s) - 16 * hop * Math.abs(Math.sin(s * 8)) * (s > 0.5 ? 1 : 0), ink); return; } front.globalAlpha = Math.max(0, 1 - Math.max(0, s - 2)); ball(x, Math.min(38, y + (90 + i * 25) * Math.max(0, s - 0.25 * i) ** 2), ink); front.globalAlpha = 1; });
  if (s < 1.1) face({ look: "surprised", lookX: -4, lookY: 4, y: s < 0.3 ? -8 * Math.sin(s * 10.4) : 0, eyes: 1.2, browLeft: -10, browRight: 10 });
  else if (s < 2.2) face({ look: "look", lookX: -4 + (s - 1.1) * 8, lookY: 0, tilt: -6 });
  else face({ look: "wink", tilt: 8, lookX: 0 });
}` },
];
