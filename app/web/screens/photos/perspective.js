// Crop's perspective (docs/design/photos.md, Crop: the spec): two sliders, Auto,
// and lines drawn along what should be upright or level. What lines come to is
// worked out by the device (photos-render, crop.rs), as for a program; what a
// slider does is drawn here at once, by the same sums (frame.js).
"use strict";

import { el } from "../../kit/dom.js";
import { iconButton } from "../../shared/photo/parts.js";
import { toSource, fromSource, perspective, withPerspective } from "./frame.js";
import { kept, whole } from "./crop.js";

const END = 14; // an end is never nearer to the stage's edge, so it can be taken hold of
const GLASS = 120, LARGER = 3; // the glass beside an end in hand
const SAID = 5000;

export function corrector(ed, invoke) {
  const { stage } = ed;
  let open = false; // the tools are in the strip
  let lines = null; // the lines as they are in hand, before the device has them
  let drawing = null; // a line being drawn or an end being dragged
  let chosen = -1, resting = 0, asked = 0;
  const host = el("div", { className: "ph-guides", hidden: true });
  const glass = el("div", { className: "ph-glass", hidden: true }, el("div", {}), el("i"));
  stage.append(host, glass);

  const now = () => lines ?? perspective(ed.recipe).guides;
  const mid = (v, lo, hi) => Math.max(lo, Math.min(hi, v));
  // a place of the photo on the stage, and back, held on the photo
  const at = ([x, y]) => { const p = fromSource({ x, y }, ed.src, ed.recipe), b = ed.box; return { x: b.x + p.x * b.w, y: b.y + p.y * b.h }; };
  const from = (p) => { const b = ed.box, s = toSource({ x: (p.x - b.x) / b.w, y: (p.y - b.y) / b.h }, ed.src, ed.recipe); return [mid(s.x, 0, 1), mid(s.y, 0, 1)]; };
  const say = (text) => { ed.waits(text); setTimeout(() => ed.waits("", text), SAID); };

  // --- the device
  // `crop` asked of the edit as it is; the answer counts only where nothing
  // was done since
  async function ask(crop) {
    const sent = ed.recipe, mine = ++asked;
    let a;
    try { a = await invoke("photos", { action: { do: "crop", id: ed.id, recipe: sent, crop } }); } catch (e) { if (mine === asked) { lines = null; draw(); } ed.wrong(e); return null; }
    if (mine !== asked) return null;
    lines = null;
    if (ed.recipe !== sent) { draw(); return null; }
    if (a.refused) { say(a.refused); draw(); return null; }
    return a;
  }
  async function auto(what) {
    ed.stepped();
    const a = await ask({ auto: what });
    if (!a) return;
    if (!a.did.clear[what]) { say("No clear lines in this photo"); return; }
    ed.take(a.recipe);
  }
  let working = null; // the device on its way with lines: a save waits for them
  const follow = (list) => (working = followed(list).finally(() => { working = null; }));
  async function followed(list) {
    clearTimeout(resting);
    resting = 0;
    lines = list;
    draw();
    const a = await ask({ guides: list });
    if (a) ed.take(a.recipe);
    else if (chosen >= now().length) choose(-1);
  }
  // put down what the arrow keys moved
  function letGo() { if (resting) { look(null); if (lines) follow(lines); } }

  // --- the strip
  const sliders = [["Up and down", "vertical"], ["Left and right", "horizontal"]].map(([label, key]) => {
    let was = null; // the edit the slider was taken hold of on
    const s = el("c-slider", { label, min: -100, max: 100, from: 0, reset: 0, format: (v) => String(Math.round(v)),
      oninput: (e) => {
        if (!was) { ed.stepped(); was = ed.recipe; }
        stage.classList.add("turning");
        // by hand, lines drawn before are no longer what it follows
        const to = withPerspective(was, { ...perspective(was), [key]: e.detail, guides: [] });
        ed.moved({ ...to, crop: kept(ed.src, was, to) }, was);
      },
      onchange: () => { was = null; stage.classList.remove("turning"); ed.done(); show(); } });
    return Object.assign(s, { key });
  });
  const back = iconButton("Back to Crop", "back", () => { ed.stepped(); use(false); });
  const self = iconButton("Correct by itself", "spark", () => auto("perspective"));
  const add = [["Add an upright line", "upright", "upright"], ["Add a level line", "level-line", "level"]].map(([label, ic, kind]) => iconButton(label, ic, () => put(kind)));
  const drop = iconButton("Remove the line", "trash", () => remove(chosen), { key: "Delete" });
  const line = () => el("i", { className: "ph-ed-line" });
  const tools = el("div", { className: "ph-persp", role: "toolbar", ariaLabel: "Perspective" }, back, self, line(), ...sliders, line(), ...add, drop);
  const button = iconButton("Perspective", "perspective", () => { ed.stepped(); use(true); });

  function use(on) {
    open = on;
    stage.classList.toggle("guiding", on);
    choose(-1);
    ed.tools();
    (on ? back : button).focus({ preventScroll: true });
  }
  function show() {
    const p = perspective(ed.recipe);
    if (chosen >= p.guides.length) chosen = -1;
    for (const s of sliders) s.value = p[s.key];
    drop.disabled = chosen < 0;
    button.classList.toggle("set", Boolean(ed.recipe.tools?.perspective));
  }

  // --- the lines on the photo
  const kind = (g) => (g.kind === "level" ? "Level" : "Upright");
  function parts(i) {
    const bar = el("button", { type: "button", className: "ph-guide", onclick: (e) => { if (e.detail && moved) return; choose(i); turn(i); }, onfocus: () => choose(i) }); // a line on the photo, no button of the kit
    const ends = ["from", "to"].map((end) => el("button", { type: "button", className: "ph-guide-end", dataset: { end }, onfocus: () => choose(i) })); // its end, the same
    for (const b of [bar, ...ends]) b.dataset.line = i;
    return [bar, ...ends];
  }
  function draw() {
    host.hidden = !open || !ed.src || !ed.cutting();
    if (host.hidden) { glass.hidden = true; return; }
    const all = drawing?.fresh ? [...now(), drawing.fresh] : now();
    while (host.childNodes.length > all.length * 3) host.lastChild.remove();
    while (host.childNodes.length < all.length * 3) host.append(...parts(host.childNodes.length / 3));
    const [w, h] = [stage.clientWidth, stage.clientHeight];
    all.forEach((g, i) => {
      const [bar, a, b] = [0, 1, 2].map((k) => host.childNodes[i * 3 + k]), [p, q] = [at(g.from), at(g.to)];
      const long = Math.hypot(q.x - p.x, q.y - p.y);
      bar.style.cssText = `left:${p.x}px;top:${p.y}px;width:${long}px;transform:translateY(-50%) rotate(${Math.atan2(q.y - p.y, q.x - p.x)}rad)`;
      bar.className = `ph-guide ${g.kind ?? ""}${i === chosen ? " chosen" : ""}`;
      bar.title = bar.ariaLabel = `${kind(g)} line: press to make it ${g.kind === "level" ? "upright" : "level"}`;
      [[a, p, "start"], [b, q, "end"]].forEach(([e, c, name]) => {
        e.style.left = `${mid(c.x, END, w - END)}px`;
        e.style.top = `${mid(c.y, END, h - END)}px`;
        e.ariaLabel = `${kind(g)} line ${i + 1}, its ${name}: arrow keys move it`;
        e.classList.toggle("chosen", i === chosen);
      });
    });
  }
  function choose(i) { chosen = i; drop.disabled = i < 0; draw(); }
  const change = (i, to) => now().map((g, k) => (k === i ? { ...g, ...to } : g));
  const turn = (i) => { ed.stepped(); follow(change(i, { kind: now()[i].kind === "level" ? "upright" : "level" })); };
  function remove(i) {
    if (!now()[i]) return;
    ed.stepped();
    const left = now().filter((_, k) => k !== i);
    choose(-1);
    follow(left);
    drop.closest(".ph-ed-strip")?.querySelector(".ph-act")?.focus({ preventScroll: true });
  }
  // a line that is already as it should be: to be moved onto something
  async function put(k) {
    ed.stepped();
    const n = now(), b = ed.box, place = n.filter((g) => g.kind === k).length ? 0.7 : 0.3;
    const [a, c] = k === "upright" ? [[place, 0.2], [place, 0.8]] : [[0.2, place], [0.8, place]];
    await follow([...n, { kind: k, from: from({ x: b.x + a[0] * b.w, y: b.y + a[1] * b.h }), to: from({ x: b.x + c[0] * b.w, y: b.y + c[1] * b.h }) }]);
    host.querySelector(`.ph-guide-end[data-line="${n.length}"]`)?.focus({ preventScroll: true });
  }

  // the photo under an end, larger, on the side the hand is not
  function look(p) {
    glass.hidden = !p;
    if (!p) return;
    const inside = glass.firstChild, w = stage.clientWidth;
    if (!inside.firstChild) { const copy = stage.querySelector(".ph-ed-src > img")?.cloneNode(); if (!copy) { glass.hidden = true; return; } inside.append(copy); }
    const src = stage.querySelector(".ph-ed-src"), b = ed.box, c = ed.recipe.crop ?? whole;
    inside.style.cssText = `width:${src.style.width};height:${src.style.height};filter:${src.style.filter};transform:translate(${GLASS / 2}px, ${GLASS / 2}px) scale(${LARGER}) translate(${b.x - (c.x / c.w) * b.w - p.x}px, ${b.y - (c.y / c.h) * b.h - p.y}px) ${src.style.transform}`;
    glass.style.left = `${mid(p.x - GLASS / 2, 4, w - GLASS - 4)}px`;
    glass.style.top = `${p.y > GLASS + 40 ? p.y - GLASS - 32 : p.y + 32}px`;
  }

  // --- the hands. Heard before Crop's own and the zoom (cropper.js, look.js)
  let moved = false;
  const place = (e) => { const r = stage.getBoundingClientRect(); return { x: e.clientX - r.left, y: e.clientY - r.top }; };
  const hear = (type, f) => stage.addEventListener(type, (e) => { if (open && ed.cutting() && f(e) !== false) e.stopImmediatePropagation(); }, { capture: true, passive: false });
  hear("pointerdown", (e) => {
    if (e.button !== 0) return true;
    if (drawing) { stop(); return true; } // a second finger: nothing is drawn
    letGo();
    ed.stepped();
    moved = false;
    const p = place(e), b = e.target.closest?.(".ph-guide-end, .ph-guide"), i = b ? Number(b.dataset.line) : -1;
    if (b?.classList.contains("ph-guide")) return true; // pressed: its click turns it
    if (b) {
      const c = at(now()[i][b.dataset.end]);
      drawing = { id: e.pointerId, i, end: b.dataset.end, by: { x: c.x - p.x, y: c.y - p.y }, began: p };
      choose(i);
    } else {
      drawing = { id: e.pointerId, i: -1, end: "to", by: { x: 0, y: 0 }, began: p, fresh: null, start: from(p) };
      choose(-1);
    }
    try { stage.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
    return true;
  });
  hear("pointermove", (e) => {
    if (!drawing || e.pointerId !== drawing.id) { stage.dataset.grab = ""; return true; }
    const p = place(e), to = { x: p.x + drawing.by.x, y: p.y + drawing.by.y };
    if (!moved && Math.hypot(p.x - drawing.began.x, p.y - drawing.began.y) < 3) return true;
    moved = true;
    const s = from(to);
    if (drawing.i < 0) {
      const a = at(drawing.start), c = at(s);
      drawing.fresh = { kind: Math.abs(c.y - a.y) >= Math.abs(c.x - a.x) ? "upright" : "level", from: drawing.start, to: s };
    } else lines = change(drawing.i, { [drawing.end]: s });
    draw();
    look(at(s));
    return true;
  });
  function stop() { drawing = null; lines = null; look(null); draw(); }
  const up = (e) => {
    if (!drawing || e.pointerId !== drawing.id) return true;
    const d = drawing;
    drawing = null;
    look(null);
    if (!moved || e.type === "pointercancel") { lines = null; draw(); return true; }
    if (d.i < 0) { const n = now(); chosen = n.length; drop.disabled = false; follow([...n, d.fresh]); } else follow(lines);
    return true;
  };
  hear("pointerup", up);
  hear("pointercancel", up);
  host.addEventListener("keydown", (e) => {
    const b = e.target.closest("[data-line]"), by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }[e.key];
    if (!b) return;
    if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); e.stopPropagation(); remove(Number(b.dataset.line)); return; }
    if (!by || !b.dataset.end) return;
    e.preventDefault();
    e.stopPropagation();
    const i = Number(b.dataset.line), p = at(now()[i][b.dataset.end]), n = e.shiftKey ? 10 : 1, s = from({ x: p.x + by[0] * n, y: p.y + by[1] * n });
    lines = change(i, { [b.dataset.end]: s });
    draw();
    look(at(s));
    clearTimeout(resting);
    // one step once it has rested
    resting = setTimeout(() => { resting = 0; look(null); follow(lines); }, 600);
  });

  return { button, tools, show, draw, auto, get open() { return open; }, close() { letGo(); open = false; stage.classList.remove("guiding"); choose(-1); }, let: letGo, rest: () => working };
}
