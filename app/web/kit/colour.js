// The menu a colour is picked in: a field of saturation and value, hue, opacity, the numbers, the
// colours used lately and the ones the person named. It keeps nothing: what
// it is given it shows, and what changes it says: `onsave({ color, name })`
// for a colour saved or named anew, `onforget(color)` for one removed.
//   const m = colourMenu({ color, alpha, recent, saved, oninput, onchange, onsave, onforget, onpick, solid });
//   host.append(m.el);
// `solid`: one without an opacity.
"use strict";

import { el, icon } from "./dom.js";
import "./tabs.js";
import { two, hex, fromHex, toHsv, fromHsv, toHsl, fromHsl } from "./colours.js";

const lies = (color, alpha) => `linear-gradient(${color}${two(alpha * 255)}, ${color}${two(alpha * 255)}), var(--checks)`;
export function swatch(color, alpha, props = {}) {
  const b = el("button", { type: "button", className: "c-swatch", ariaLabel: color, title: color, ...props });
  b.style.background = lies(color, alpha);
  return b;
}

export function colourMenu({ color, alpha = 1, recent = [], saved = [], oninput, onchange, onsave, onforget, onpick = null, solid = false }) {
  // the hue is kept apart: a grey has none, and must not lose the one picked
  let hsv = toHsv(fromHex(color)), kind = "HEX", list = [...saved];
  const now = () => fromHsv(hsv);
  const said = () => ({ color: hex(now()), alpha });
  const field = el("div", { className: "c-col-field", tabIndex: 0, role: "slider", ariaLabel: "Saturation and brightness" }, el("i"));
  const rail = (label, max, cls) => el("input", { type: "range", min: 0, max, step: 1, className: `c-col-rail ${cls}`, ariaLabel: label });
  const hue = rail("Hue", 359, "hue"), clear = rail("Opacity", 100, "alpha");
  const numbers = el("div", { className: "c-col-numbers" });
  const shown = el("span", { className: "c-col-now" });
  function draw(all = true) {
    const h = hex(now());
    field.style.setProperty("--hue", `hsl(${hsv.h} 100% 50%)`);
    field.firstChild.style.cssText = `left:${hsv.s * 100}%;top:${(1 - hsv.v) * 100}%;background:${h}`;
    field.ariaValueText = `Saturation ${Math.round(hsv.s * 100)} %, brightness ${Math.round(hsv.v * 100)} %`;
    hue.value = String(Math.round(hsv.h));
    clear.value = String(Math.round(alpha * 100));
    clear.style.setProperty("--c", h);
    shown.style.background = lies(h, alpha);
    if (all) fields();
  }
  const set = (c, a = alpha, done = true) => {
    const to = toHsv(c);
    if (!to.s || !to.v) to.h = hsv.h;
    hsv = to;
    alpha = a;
    draw();
    oninput?.(said());
    if (done) onchange?.(said());
  };
  const moved = (done) => { draw(); oninput?.(said()); if (done) onchange?.(said()); };

  function drag(e) {
    const r = field.getBoundingClientRect();
    hsv = { h: hsv.h, s: Math.min(1, Math.max(0, (e.clientX - r.left) / r.width)), v: 1 - Math.min(1, Math.max(0, (e.clientY - r.top) / r.height)) };
    moved(false);
  }
  field.addEventListener("pointerdown", (e) => { field.setPointerCapture(e.pointerId); drag(e); });
  field.addEventListener("pointermove", (e) => { if (field.hasPointerCapture(e.pointerId)) drag(e); });
  field.addEventListener("pointerup", () => onchange?.(said()));
  field.addEventListener("keydown", (e) => {
    const by = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, 1], ArrowDown: [0, -1] }[e.key];
    if (!by) return;
    e.preventDefault();
    e.stopPropagation();
    const step = e.shiftKey ? 0.1 : 0.01;
    hsv = { h: hsv.h, s: Math.min(1, Math.max(0, hsv.s + by[0] * step)), v: Math.min(1, Math.max(0, hsv.v + by[1] * step)) };
    moved(true);
  });
  hue.oninput = () => { hsv = { ...hsv, h: Number(hue.value) }; moved(false); };
  clear.oninput = () => { alpha = Number(clear.value) / 100; moved(false); };
  hue.onchange = clear.onchange = () => onchange?.(said());

  // the numbers: typed in any of the three ways
  function fields() {
    if (numbers.contains(document.activeElement) && document.activeElement.matches("input")) return;
    const c = now();
    const input = (label, value, max, f) => el("label", {}, el("input", { type: "text", inputMode: max ? "numeric" : "text", value: String(value), ariaLabel: label, spellcheck: false,
      onkeydown: (e) => { if (e.key === "Enter") e.target.blur(); },
      onchange: (e) => { const t = e.target.value; e.target.blur(); const n = max ? Number(t) : t; if (max && !(t.trim() && n >= 0 && n <= max)) draw(); else f(n); } }), el("span", { text: label }));
    const opacity = solid ? [] : [input("A %", Math.round(alpha * 100), 100, (n) => set(c, n / 100))];
    if (kind === "HEX") {
      const one = input("HEX", hex(c), 0, (t) => { const to = fromHex(t); if (to) set(to, solid ? 1 : to.a ?? alpha); else draw(); });
      one.className = "wide";
      numbers.replaceChildren(one, ...opacity);
    } else if (kind === "RGB") {
      numbers.replaceChildren(...["r", "g", "b"].map((k) => input(k.toUpperCase(), c[k], 255, (n) => set({ ...c, [k]: Math.round(n) }))), ...opacity);
    } else {
      const l = toHsl(c), h = { h: Math.round(c.r === c.g && c.g === c.b ? hsv.h : l.h) % 360, s: Math.round(l.s * 100), l: Math.round(l.l * 100) };
      const put = (k) => (n) => { const to = { ...h, [k]: n }; hsv = { ...hsv, h: to.h % 360 }; set(fromHsl({ h: to.h, s: to.s / 100, l: to.l / 100 })); };
      numbers.replaceChildren(input("H °", h.h, 360, put("h")), input("S %", h.s, 100, put("s")), input("L %", h.l, 100, put("l")), ...opacity);
    }
  }
  const kinds = el("c-tabs", { tabs: ["HEX", "RGB", "HSL"].map((k) => ({ key: k, label: k })), active: kind, ariaLabel: "Numbers" });
  kinds.addEventListener("change", (e) => { kind = e.detail; fields(); });

  // the colours named by the person
  const names = el("div", { className: "c-col-saved" });
  function named() {
    const save = (s) => { list = list.some((x) => x.color === s.color) ? list.map((x) => (x.color === s.color ? s : x)) : [...list, s]; named(); onsave?.(s); };
    names.replaceChildren(...list.map((s) => {
      const c = fromHex(s.color);
      const name = el("input", { type: "text", value: s.name, maxLength: 40, ariaLabel: "Name", onkeydown: (e) => { if (e.key === "Enter") e.target.blur(); },
        onchange: () => { if (name.value.trim()) save({ ...s, name: name.value.trim() }); else name.value = s.name; } });
      return el("div", {}, swatch(hex(c), c.a ?? 1, { ariaLabel: s.name, title: s.name, onclick: () => set(c, solid ? 1 : c.a ?? 1) }), name,
        el("button", { type: "button", className: "c-col-x", ariaLabel: `Remove ${s.name}`, title: "Remove", onclick: () => { list = list.filter((x) => x !== s); named(); onforget?.(s.color); } }, icon("x", 14)));
    }), el("button", { type: "button", className: "c-col-add", onclick: () => {
      const color = hex(now()) + two(alpha * 255), had = list.findIndex((x) => x.color === color);
      if (had < 0) save({ name: hex(now()), color });
      const n = names.querySelectorAll("input")[had < 0 ? list.length - 1 : had]; n.focus(); n.select();
    } }, icon("plus", 14), "Save this colour"));
  }
  const used = recent.map((r) => ({ hex: r.slice(0, 7), c: fromHex(r) })).filter((r) => r.c);
  const menu = el("div", { className: "c-colour", role: "group", ariaLabel: "Colour" }, field,
    el("div", { className: "c-col-row" }, onpick ? el("button", { type: "button", className: "c-col-pick", ariaLabel: "Pick from the photo", title: "Pick from the photo (I)", onclick: onpick }, icon("dropper", 18)) : null,
      el("div", { className: "c-col-rails" }, hue, solid ? null : clear), shown),
    el("div", { className: "c-col-row" }, kinds), numbers,
    used.length ? el("h3", { text: "Recent" }) : null,
    used.length ? el("div", { className: "c-col-recent" }, ...used.map((r) => swatch(r.hex, r.c.a ?? 1, { onclick: () => set(r.c, solid ? 1 : r.c.a ?? 1) }))) : null,
    el("h3", { text: "Saved" }), names);
  named();
  draw();
  return { el: menu, set: (c, a) => { const to = fromHex(c); hsv = { ...toHsv(to), ...(to.r === to.g && to.g === to.b ? { h: hsv.h } : {}) }; alpha = a ?? alpha; draw(); } };
}
