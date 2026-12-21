// The voice orb: an energy core, a liquid shell of ~4,000 points on a
// slowly turning sphere, an inner swarm, sparks thrown off loud syllables,
// a fresnel rim and a faint lens flare, all driven by the real audio level
// (`level(0..1)`, the answer being spoken or the member's voice). Cheap:
// the pixel ratio is capped, nothing is drawn while the page is hidden,
// and with reduced motion one still frame is drawn
"use strict";

export function orb(canvas) {
  const N = 4200;
  const pts = [];
  for (let i = 0; i < N; i++) {
    const y = 1 - (i / (N - 1)) * 2, r = Math.sqrt(1 - y * y), th = i * 2.399963;
    pts.push([Math.cos(th) * r, y, Math.sin(th) * r, Math.random()]);
  }
  const core = Array.from({ length: 700 }, () => [Math.random() * Math.PI * 2, Math.acos(Math.random() * 2 - 1), 0.15 + Math.random() * 0.7, 0.3 + Math.random() * 1.2]);
  let sparks = [], t = 0, level = 0, target = 0, raf = 0, stopped = false;
  const still = matchMedia("(prefers-reduced-motion: reduce)");

  const size = () => {
    const dpr = Math.min(window.devicePixelRatio || 1, 1.5);
    const w = canvas.clientWidth || 500;
    canvas.width = Math.round(w * dpr);
    canvas.height = Math.round(w * dpr);
  };

  function draw() {
    const g = canvas.getContext("2d");
    if (!g) return;
    t += 1 / 60;
    level += (target - level) * (target > level ? 0.4 : 0.07);
    const L = level, W = canvas.width, H = canvas.height, cx = W / 2, cy = H / 2, R = W * 0.27;
    const bg = g.createRadialGradient(cx, cy, 0, cx, cy, W * 0.7);
    bg.addColorStop(0, "#0B1A2E"); bg.addColorStop(1, "#03070D");
    g.globalCompositeOperation = "source-over"; g.fillStyle = bg; g.fillRect(0, 0, W, H);
    g.globalCompositeOperation = "lighter";
    const vg = g.createRadialGradient(cx, cy, R * 0.2, cx, cy, R * 1.9);
    vg.addColorStop(0, `rgba(80,160,255,${0.18 + L * 0.35})`); vg.addColorStop(0.45, `rgba(40,90,180,${0.07 + L * 0.12})`); vg.addColorStop(1, "rgba(0,0,0,0)");
    g.fillStyle = vg; g.fillRect(0, 0, W, H);
    const cg = g.createRadialGradient(cx, cy, 0, cx, cy, R * (0.55 + L * 0.25));
    cg.addColorStop(0, `rgba(255,255,255,${0.75 + L * 0.25})`); cg.addColorStop(0.25, `rgba(150,215,255,${0.45 + L * 0.3})`); cg.addColorStop(0.6, "rgba(40,110,220,.12)"); cg.addColorStop(1, "rgba(0,0,0,0)");
    g.fillStyle = cg; g.beginPath(); g.arc(cx, cy, R, 0, Math.PI * 2); g.fill();
    const px = W / 1000;
    for (const p of core) {
      p[0] += 0.004 * p[3] * (1 + L * 3);
      const rr = R * p[2] * (0.9 + 0.1 * Math.sin(t * 2 + p[3] * 5));
      const x = cx + rr * Math.sin(p[1]) * Math.cos(p[0]), y = cy + rr * Math.cos(p[1]) * 0.98, z = Math.sin(p[1]) * Math.sin(p[0]);
      g.fillStyle = `rgba(170,225,255,${0.25 + 0.35 * (z + 1) / 2})`; g.fillRect(x, y, 1.6 * px, 1.6 * px);
    }
    const ry = t * 0.25, rx = 0.35 + Math.sin(t * 0.2) * 0.1;
    const cyR = Math.cos(ry), syR = Math.sin(ry), cxR = Math.cos(rx), sxR = Math.sin(rx);
    const amp = 0.025 + L * 0.13;
    for (const p of pts) {
      let [x, y, z] = p;
      const s = p[3];
      const n = Math.sin(x * 4.1 + t * 2.1) * Math.sin(y * 3.7 - t * 1.7) + 0.6 * Math.sin(z * 6.3 + y * 2.2 + t * 3.3) + 0.35 * Math.sin((x + z) * 9 - t * 4.7);
      const k = 1 + amp * n;
      x *= k; y *= k; z *= k;
      const X = x * cyR + z * syR;
      let Z = -x * syR + z * cyR;
      const Y = y * cxR - Z * sxR; Z = y * sxR + Z * cxR;
      const per = 1.9 / (2.6 - Z);
      const sx = cx + X * R * 1.33 * per, sy = cy + Y * R * 1.33 * per;
      const depth = (Z + 1) / 2, ridge = Math.max(0, n) * L;
      const a = (0.10 + 0.75 * depth ** 1.6) * (0.75 + 0.25 * s);
      const sz = (0.7 + depth * 1.5) * (1 + ridge * 0.8) * px;
      g.fillStyle = ridge > 0.35 && s > 0.6 ? `rgba(255,196,110,${a})` : `rgba(${150 + depth * 105},${205 + depth * 50},255,${a})`;
      g.fillRect(sx - sz / 2, sy - sz / 2, sz, sz);
      if (L > 0.55 && s > 0.995 && sparks.length < 220) sparks.push([sx, sy, (sx - cx) * 0.012, (sy - cy) * 0.012, 1]);
    }
    sparks = sparks.filter((p) => p[4] > 0.02);
    for (const p of sparks) {
      p[0] += p[2]; p[1] += p[3]; p[2] *= 1.02; p[3] *= 1.02; p[4] *= 0.95;
      g.fillStyle = `rgba(200,235,255,${p[4]})`; g.fillRect(p[0], p[1], 2 * px, 2 * px);
    }
    const rim = g.createRadialGradient(cx, cy, R * 0.98, cx, cy, R * 1.12);
    rim.addColorStop(0, "rgba(120,190,255,0)"); rim.addColorStop(0.6, `rgba(140,205,255,${0.16 + L * 0.25})`); rim.addColorStop(1, "rgba(120,190,255,0)");
    g.fillStyle = rim; g.beginPath(); g.arc(cx, cy, R * 1.12, 0, Math.PI * 2); g.fill();
    const fl = g.createLinearGradient(cx - R * 2, cy, cx + R * 2, cy);
    fl.addColorStop(0, "rgba(120,190,255,0)"); fl.addColorStop(0.5, `rgba(190,230,255,${0.10 + L * 0.25})`); fl.addColorStop(1, "rgba(120,190,255,0)");
    g.fillStyle = fl; g.fillRect(cx - R * 2, cy - 1.5 * px, R * 4, 3 * px);
    g.globalCompositeOperation = "source-over";
  }

  function loop() {
    cancelAnimationFrame(raf);
    if (stopped) return;
    const step = () => {
      if (stopped) return;
      if (!document.hidden) draw();
      if (!still.matches && !document.hidden) raf = requestAnimationFrame(step);
    };
    step();
  }
  const wake = () => { if (!document.hidden) loop(); };
  size();
  still.addEventListener("change", wake);
  document.addEventListener("visibilitychange", wake);
  window.addEventListener("resize", size);
  loop();
  return {
    level(v) { target = Math.max(0, Math.min(1, v)); },
    stop() {
      stopped = true;
      cancelAnimationFrame(raf);
      still.removeEventListener("change", wake);
      document.removeEventListener("visibilitychange", wake);
      window.removeEventListener("resize", size);
    },
  };
}
