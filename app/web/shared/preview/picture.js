// Pictures in the frame (open.js): one, or one before and after, side by side,
// under a divider, or one over the other. Moved with the hand, closer with the
// wheel or two fingers, both at once.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import "../../kit/iconbutton.js";
import "../../kit/slider.js";

const REST = 90; // ms without a move, then the whole picture and not the small one
const SMALL = 3_000_000;
const LONGEST = 4000; // ms of drawing an SVG may take in all, then its text
const TURN = 12; // ms of it at once

adopt("preview-picture", `
.pv-pic { position: relative; height: min(66vh, 600px); min-height: 220px; overflow: hidden; background: var(--ground); }
.pv-pic canvas { display: block; width: 100%; height: 100%; touch-action: none; cursor: grab; }
.pv-pic canvas.held { cursor: grabbing; } .pv-pic canvas:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-pic .swipe { position: absolute; top: 0; bottom: 0; width: 44px; margin-left: -22px; padding: 0; border: 0; background: none; cursor: ew-resize; touch-action: none; }
.pv-pic .swipe::before { content: ""; position: absolute; left: 21px; top: 0; bottom: 0; width: 2px; background: var(--navy); }
.pv-pic .swipe::after { content: ""; position: absolute; left: 11px; top: 50%; width: 22px; height: 22px; margin-top: -11px; border-radius: 50%; background: var(--navy); box-shadow: 0 0 0 2px #fff; }
.pv-pic .swipe:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-pic .pv-laid { position: absolute; pointer-events: none; touch-action: none; }
.pv-fade { width: 150px; }
@media (max-width: 640px) { .pv-pic { height: min(62vh, 460px); } .pv-fade { width: 110px; } }
:is(.pv.change, .pv.fill) .pv-pic { height: 100%; min-height: 0; }
`);

export function make({ of, root, body, size, tools, offer, plainly }) {
  const canvas = el("canvas", { tabIndex: 0, role: "img" }), pen = canvas.getContext("2d");
  const names = el("div", { className: "pv-names", hidden: true }, el("span", { text: "Before" }), el("span", { text: "After" }));
  const divider = el("div", { className: "swipe", hidden: true, tabIndex: 0, role: "slider", ariaLabel: "Before to the left, after to the right" });
  const stage = el("div", { className: "pv-pic" }, canvas, names, divider);
  const fade = el("c-slider", { className: "pv-fade", hidden: true, bare: true, label: "How much of the picture after is seen", min: 0, max: 100, value: 50 });
  fade.addEventListener("input", () => stir());
  let pics = {}, done = null, turn = 0, way = "now", over = false, asked = 0, resting = 0, still = false, moving = false, at = null, fitted = true, share = 0.5;

  const both = () => [pics.old, pics.now].filter(Boolean);
  const high = () => Math.max(...both().map((p) => p.h)), wide = () => Math.max(...both().map((p) => p.w));
  const place = () => ({ w: stage.clientWidth, h: stage.clientHeight });
  // where the pictures may be: [x, y, w, h] for each
  function panes() {
    const { w, h } = place();
    if (way !== "beside") return [[0, 0, w, h]];
    return getComputedStyle(names).flexDirection === "column" ? [[0, 0, w, h / 2], [0, h / 2, w, h / 2]] : [[0, 0, w / 2, h], [w / 2, 0, w / 2, h]];
  }
  // `at`: the point of the picture in the middle of its pane, and its scale
  function fit() {
    const [[, , w, h]] = panes();
    if (!w || !h) return;
    const k = Math.min((w - 32) / wide(), (h - (way === "beside" ? 88 : 32)) / high());
    // a small picture as it is, a drawing as large as there is room
    at = { x: wide() / 2, y: high() / 2, k: Math.max(1e-4, pics.now?.slices || pics.old?.slices ? k : Math.min(k, 1)) };
    fitted = true;
    stir();
  }
  function closer(by, px, py) {
    const [x, y, w, h] = panes().find(([l, t, pw, ph]) => px >= l && px < l + pw && py >= t && py < t + ph) ?? panes()[0];
    const dx = px - x - w / 2, dy = py - y - h / 2, k = Math.min(64, Math.max(Math.min(1, 40 / Math.max(wide(), high())), at.k * by));
    at = { x: at.x + dx / at.k - dx / k, y: at.y + dy / at.k - dy / k, k };
    fitted = false;
    stir();
  }
  function shift(dx, dy) {
    at.x = Math.min(wide(), Math.max(0, at.x - dx / at.k));
    at.y = Math.min(high(), Math.max(0, at.y - dy / at.k));
    fitted = false;
    stir();
  }

  function paint(p, [x, y, w, h], clear = 1) {
    if (!p) return;
    const dpr = canvas.width / place().w, k = at.k * dpr, left = (x + w / 2) * dpr - at.x * k, top = (y + h / 2) * dpr - at.y * k;
    pen.save();
    pen.beginPath();
    pen.rect(x * dpr, y * dpr, w * dpr, h * dpr);
    pen.clip();
    pen.globalAlpha = clear;
    // only what is in the pane is taken from the picture
    const sx = Math.max(0, (x * dpr - left) / k), sy = Math.max(0, (y * dpr - top) / k), ex = Math.min(p.w, ((x + w) * dpr - left) / k), ey = Math.min(p.h, ((y + h) * dpr - top) / k);
    if (ex > sx && ey > sy) {
      const ink = p.ink && p.ink.at === [x, y, w, h, left, top, k].join() ? p.ink.c : null;
      if (ink) pen.drawImage(ink, x * dpr, y * dpr);
      else {
        const from = p.small && (p.slices || moving || k * p.w <= p.small.width) ? p.small : p.whole, s = from.width / p.w, t = from.height / p.h;
        pen.imageSmoothingEnabled = k < 3 || Boolean(p.slices);
        pen.imageSmoothingQuality = moving ? "low" : "high";
        pen.drawImage(from, sx * s, sy * t, (ex - sx) * s, (ey - sy) * t, left + sx * k, top + sy * k, (ex - sx) * k, (ey - sy) * k);
      }
    }
    pen.restore();
  }
  // what is behind a picture one can see through
  let squares = null;
  function back(p, [x, y, w, h]) {
    if (!p) return;
    const dpr = canvas.width / place().w, k = at.k * dpr;
    if (!squares) {
      const c = Object.assign(document.createElement("canvas"), { width: 16, height: 16 }), q = c.getContext("2d");
      q.fillStyle = "#fff"; q.fillRect(0, 0, 16, 16); q.fillStyle = "#e6eaef"; q.fillRect(0, 0, 8, 8); q.fillRect(8, 8, 8, 8);
      squares = pen.createPattern(c, "repeat");
    }
    pen.save();
    pen.beginPath();
    pen.rect(x * dpr, y * dpr, w * dpr, h * dpr);
    pen.clip();
    pen.fillStyle = squares;
    pen.fillRect((x + w / 2) * dpr - at.x * k, (y + h / 2) * dpr - at.y * k, p.w * k, p.h * k);
    pen.restore();
  }
  function draw() {
    asked = 0;
    const { w, h } = place();
    if (!w || !h || !at) return;
    const dpr = Math.min(2, window.devicePixelRatio || 1), cw = Math.round(w * dpr), ch = Math.round(h * dpr);
    if (canvas.width !== cw || canvas.height !== ch) { canvas.width = cw; canvas.height = ch; }
    pen.clearRect(0, 0, cw, ch);
    const areas = panes();
    if (way === "beside") { back(pics.old, areas[0]); paint(pics.old, areas[0]); back(pics.now, areas[1]); paint(pics.now, areas[1]); }
    else if (way === "swipe") {
      const cut = w * share, half = (a, b) => { pen.save(); pen.beginPath(); pen.rect(a * dpr, 0, (b - a) * dpr, ch); pen.clip(); };
      half(0, cut); back(pics.old, areas[0]); paint(pics.old, areas[0]); pen.restore();
      half(cut, w); back(pics.now, areas[0]); paint(pics.now, areas[0]); pen.restore();
      divider.style.left = `${cut}px`;
      divider.ariaValueNow = String(Math.round(share * 100));
    } else if (way === "over") { const f = (fade.value ?? 50) / 100; back(pics.old, areas[0]); back(pics.now, areas[0]); paint(pics.old, areas[0], 1); if (f > 0) paint(pics.now, areas[0], f); }
    else { const p = pics.now ?? pics.old; back(p, areas[0]); paint(p, areas[0]); }
    if (laid) {
      const p = pics.now ?? pics.old;
      laid.style.cssText = `left:${w / 2 - at.x * at.k}px;top:${h / 2 - at.y * at.k}px;width:${p.w * at.k}px;height:${p.h * at.k}px`;
    }
    still = !moving;
    if (still && both().some((p) => p.slices)) sharpen();
  }
  // An SVG at the scale it is looked at, drawn a slice at a time while the
  // smaller one is shown; a move ends it
  async function sharpen() {
    const mine = turn, dpr = canvas.width / place().w, k = at.k * dpr, areas = panes();
    let some = false;
    for (const [i, p] of (way === "beside" ? [[0, pics.old], [1, pics.now]] : [[0, pics.old], [0, pics.now]])) {
      if (!p?.slices || k * p.w <= p.small.width) continue;
      const [x, y, w, h] = areas[i], left = (x + w / 2) * dpr - at.x * k, top = (y + h / 2) * dpr - at.y * k, as = [x, y, w, h, left, top, k].join();
      if (p.ink?.at === as) continue;
      still = false;
      const c = await inked(p, Math.ceil(w * dpr), Math.ceil(h * dpr), k, left - x * dpr, top - y * dpr, () => !over && turn === mine).catch(() => null); // too long to draw sharp: the smaller one stays
      if (over || turn !== mine) return;
      if (c) { if (p.ink) p.ink.c.width = p.ink.c.height = 0; p.ink = { at: as, c }; some = true; }
    }
    still = true;
    if (some) asked ||= requestAnimationFrame(draw);
  }
  function stir() {
    if (over) return;
    still = false;
    turn++;
    moving = both().some((p) => p.small);
    clearTimeout(resting);
    if (moving) resting = setTimeout(() => { moving = false; asked ||= requestAnimationFrame(draw); }, REST);
    asked ||= requestAnimationFrame(draw);
  }

  const down = new Map(), local = (e) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  canvas.addEventListener("pointerdown", (e) => { down.set(e.pointerId, local(e)); canvas.setPointerCapture(e.pointerId); canvas.classList.add("held"); });
  canvas.addEventListener("pointermove", (e) => {
    const was = down.get(e.pointerId), now = local(e);
    if (!was || !at) return;
    if (down.size === 2) {
      const [, other] = [...down].find(([id]) => id !== e.pointerId), far = (a) => Math.max(1, Math.hypot(a[0] - other[0], a[1] - other[1]));
      closer(far(now) / far(was), (now[0] + other[0]) / 2, (now[1] + other[1]) / 2);
      shift((now[0] - was[0]) / 2, (now[1] - was[1]) / 2);
    } else shift(now[0] - was[0], now[1] - was[1]);
    down.set(e.pointerId, now);
  });
  for (const end of ["pointerup", "pointercancel"]) canvas.addEventListener(end, (e) => { down.delete(e.pointerId); if (!down.size) canvas.classList.remove("held"); });
  canvas.addEventListener("wheel", (e) => { if (!at) return; e.preventDefault(); closer(Math.exp(-e.deltaY * (e.deltaMode ? 0.05 : 0.0015)), ...local(e)); }, { passive: false });
  canvas.addEventListener("dblclick", () => fit());
  canvas.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: [40, 0], ArrowRight: [-40, 0], ArrowUp: [0, 40], ArrowDown: [0, -40] }[e.key], { w, h } = place();
    if (step) shift(...step);
    else if (e.key === "+" || e.key === "=") closer(1.25, w / 2, h / 2);
    else if (e.key === "-") closer(0.8, w / 2, h / 2);
    else if (e.key === "0") fit();
    else return;
    e.preventDefault();
  });
  // what lies on the one picture, moved with it: its text (shared/reading). A
  // wheel or a finger on that is the picture's all the same
  let laid = null;
  function onIt() {
    if (!laid) {
      laid = el("div", { className: "pv-laid" });
      laid.addEventListener("wheel", (e) => { e.preventDefault(); canvas.dispatchEvent(new WheelEvent("wheel", e)); }, { passive: false });
      laid.addEventListener("pointerdown", (e) => canvas.dispatchEvent(new PointerEvent("pointerdown", e)));
      canvas.after(laid);
      stir();
    }
    return laid;
  }
  const cutAt = (v) => { share = Math.min(1, Math.max(0, v)); stir(); };
  divider.addEventListener("pointerdown", (e) => divider.setPointerCapture(e.pointerId));
  divider.addEventListener("pointermove", (e) => { if (divider.hasPointerCapture(e.pointerId)) cutAt(local(e)[0] / place().w); });
  divider.addEventListener("keydown", (e) => { const by = { ArrowLeft: -0.02, ArrowRight: 0.02, Home: -1, End: 1 }[e.key]; if (by) { e.preventDefault(); cutAt(share + by); } });
  const looks = new ResizeObserver(() => { if (at && fitted) fit(); else if (at) stir(); });
  looks.observe(stage);

  // An SVG is drawn by the browser as images, where it runs nothing and fetches
  // nothing: never into the page, and never the file itself (read/svg.js). Null
  // where `go` says to stop
  async function inked(p, w, h, k, x, y, go) {
    const c = Object.assign(document.createElement("canvas"), { width: w, height: h }), q = c.getContext("2d", { willReadFrequently: true });
    let spent = 0, began = performance.now();
    for (const image of p.images) {
      if (!go()) { c.width = c.height = 0; return null; }
      const was = performance.now();
      q.drawImage(image, x, y, p.w * k, p.h * k);
      q.getImageData(0, 0, 1, 1); // drawn by now, and not when it is next asked for
      const now = performance.now();
      spent += now - was;
      if (spent > LONGEST) { c.width = c.height = 0; throw Object.assign(new Error("too long"), { said: "This drawing takes too long to be shown here." }); }
      if (now - began > TURN) { await new Promise((r) => setTimeout(r, 0)); began = performance.now(); }
    }
    return c;
  }
  async function drawing(p) {
    if (!p?.slices) return;
    p.images = [];
    for (const src of p.slices) {
      const image = el("img", { src });
      await image.decode();
      await new Promise((r) => setTimeout(r, 0)); // each is read by the browser in one go: the page has its turn between
      if (over) return;
      p.images.push(image);
    }
    p.slices.length = 0;
    const k = Math.min(Math.sqrt(SMALL / 2 / (p.w * p.h)), 4096 / p.w, 4096 / p.h);
    p.small = await inked(p, Math.max(1, Math.round(p.w * k)), Math.max(1, Math.round(p.h * k)), k, 0, 0, () => !over);
  }
  const said = (p) => `${Math.round(p.w).toLocaleString("en")} × ${Math.round(p.h).toLocaleString("en")}`;
  function ready() {
    body.replaceChildren(stage);
    tools.replaceChildren(fade,
      el("c-iconbutton", { icon: "minus", label: "Farther", size: "small", onclick: () => closer(0.8, place().w / 2, place().h / 2) }),
      el("c-iconbutton", { icon: "plus", label: "Closer", size: "small", onclick: () => closer(1.25, place().w / 2, place().h / 2) }),
      el("c-iconbutton", { icon: "full", label: "Fit", size: "small", onclick: fit }));
    const { old, now } = pics;
    size.textContent = old && now && said(old) !== said(now) ? `${said(old)} → ${said(now)}` : said(now ?? old);
    root.view = { onIt: old && now || (now ?? old).images ? null : onIt, camera: () => at, fit, closer, get still() { return still; } };
    offer(old && now ? [["beside", "Side by side"], ["swipe", "Swipe"], ["over", "Overlay"]] : [["now", !of.change ? "Picture" : of.old ? "Before" : "After"]]);
  }

  return {
    heard(data) {
      pics = { old: data.old, now: data.now };
      if (!of.now && of.old) pics = { old: data.now };
      if (both().some((p) => p.slices)) {
        Promise.all(both().map(drawing)).then(() => { if (!over) { ready(); done?.(); } }, (e) => { console.warn("preview:", e); plainly(e.said ?? "This drawing can't be shown on this device, or is damaged."); });
        return new Promise((r) => { done = () => r("done"); });
      }
      ready();
      return "done";
    },
    show(next) {
      way = next;
      names.hidden = way !== "beside";
      divider.hidden = way !== "swipe";
      fade.hidden = way !== "over";
      canvas.ariaLabel = way === "now" ? of.name : `${of.name} before and after`;
      fit();
    },
    leave() {
      over = true;
      cancelAnimationFrame(asked);
      clearTimeout(resting);
      looks.disconnect();
      for (const p of both()) {
        for (const b of [p.whole, p.small]) if (b?.close) b.close(); else if (b) b.width = b.height = 0;
        for (const image of p.images ?? []) image.removeAttribute("src");
        p.images = p.slices = null;
        if (p.ink) p.ink.c.width = p.ink.c.height = 0;
      }
      pics = {};
      squares = null;
      canvas.width = canvas.height = 0;
    },
  };
}
