import { Kit, el, icon, prop } from "./dom.js";
import { fromHex, fromParts, hsvToRgb, remember, rgbToHsv, toHex, write } from "./colours.js";
import { popover } from "./popover.js";
import { adopt } from "./style.js";
import "./select.js";
import "./slider.js";

// The colour picker: a field of saturation and value, a hue, with `alpha` how
// much shows through, the colour as HEX, RGB or HSL, and the `recent` and
// `saved` ones. `value` is "#RRGGBB", or "#RRGGBBAA" when it is not whole.
// Fires "input" as it moves, "change" when let go (detail: the hex), and
// "saved" (detail: the list) for the app to keep; it keeps nothing itself.
// c-colourbutton: a swatch that opens one in a popover, the same properties
const CHECKS = "repeating-conic-gradient(#C4CAD2 0 25%, #FFFFFF 0 50%) 0 0 / 10px 10px";
adopt("colour", `
c-colour { display: flex; flex-direction: column; gap: var(--s3); width: 248px; max-width: 100%; }
c-colour .field { position: relative; height: 160px; border-radius: var(--r-sm); cursor: crosshair; touch-action: none;
  background: linear-gradient(to top, #000, transparent), linear-gradient(to right, #fff, transparent), hsl(var(--h, 0), 100%, 50%); }
c-colour .dot { position: absolute; left: 0; top: 0; width: 18px; height: 18px; margin: -9px; border: 2px solid #fff; border-radius: 50%; background: var(--c); box-shadow: 0 0 0 1px rgba(15, 31, 51, .5); pointer-events: none; }
c-colour .bar { position: relative; height: 24px; }
c-colour .bar::before { content: ""; position: absolute; inset: 6px 0; border-radius: 6px; border: 1px solid var(--line); }
c-colour .hue::before { background: linear-gradient(to right, #f00, #ff0, #0f0, #0ff, #00f, #f0f, #f00); }
c-colour .alpha::before { background: linear-gradient(to right, transparent, var(--c)), ${CHECKS}; }
c-colour .bar input { position: relative; display: block; }
c-colour .bar input::-webkit-slider-runnable-track { height: 4px; }
c-colour .code { display: flex; gap: var(--s2); }
c-colour .code input { flex: 1; min-width: 0; height: 36px; padding: 0 10px; border: 1px solid var(--edge); border-radius: var(--r-sm); background: var(--paper); color: var(--ink); font: 500 var(--t-sm) var(--mono); }
c-colour .code input[aria-invalid="true"] { border-color: var(--danger-ink); }
c-colour .label { font-size: var(--t-xs); font-weight: 600; color: var(--ink-3); }
c-colour .set { display: flex; flex-wrap: wrap; gap: 6px; }
c-colour .sw, c-colourbutton .sw { position: relative; width: 25px; height: 25px; padding: 0; border: 1px solid var(--line); border-radius: 6px; cursor: pointer; background: linear-gradient(var(--c), var(--c)), ${CHECKS}; }
c-colour .sw:hover { border-color: var(--ink-3); }
c-colour .sw[aria-pressed="true"] { box-shadow: 0 0 0 2px var(--paper), 0 0 0 4px var(--accent); }
c-colour .sw.add { display: grid; place-items: center; background: none; border-style: dashed; border-color: var(--edge); color: var(--ink-3); }
c-colourbutton { display: inline-flex; }
c-colourbutton .sw { width: 36px; height: 36px; border-radius: var(--r-sm); box-shadow: inset 0 0 0 2px var(--paper); border-color: var(--edge); }
c-colourbutton .sw:disabled { opacity: .5; cursor: default; }
@media (pointer: coarse) { c-colour { width: 300px; } c-colour .bar { height: 32px; } c-colour .bar::before { inset: 9px 0; } c-colour .bar input { height: 32px; } c-colour .sw { width: 32px; height: 32px; } }
@media (forced-colors: active) { c-colour .field, c-colour .dot, c-colour .bar, c-colour .sw, c-colourbutton .sw { forced-color-adjust: none; } }
`);

class Colour extends Kit {
  build() {
    this.hsv ??= { h: 0, s: 0, v: 0, a: 1 };
    this.kind ??= "hex";
    this.alphaBar = null;
    this.dot = el("span", { className: "dot" });
    this.field = el("div", { className: "field", tabIndex: 0, role: "slider", ariaLabel: "Saturation and brightness", ariaValueMin: "0", ariaValueMax: "100",
      onpointerdown: (e) => this.drag(e), onkeydown: (e) => this.step(e) }, this.dot);
    const bar = (name, label, max, key) => {
      const input = el("input", { type: "range", min: 0, max, step: 1, ariaLabel: label });
      input.addEventListener("input", (e) => { e.stopPropagation(); this.hsv[key] = key === "a" ? input.value / 100 : Number(input.value); this.tell("input"); });
      input.addEventListener("change", (e) => { e.stopPropagation(); this.tell("change"); });
      this[`${name}Bar`] = input;
      return el("div", { className: `bar ${name}` }, input);
    };
    this.code = el("input", { type: "text", ariaLabel: "Colour code", autocomplete: "off", spellcheck: false,
      oninput: (e) => { e.stopPropagation(); const c = this.typed(); this.code.ariaInvalid = String(!c); if (c) { this.hsv = c; this.tell("input", true); } },
      onchange: (e) => { e.stopPropagation(); if (this.typed()) this.tell("change"); else this.shows(); },
      onkeydown: (e) => { if (e.key === "Enter") this.code.blur(); } });
    const kinds = el("c-select", { label: "Written as", bare: true, size: "small", value: this.kind, options: ["hex", "rgb", "hsl"].map((k) => ({ value: k, label: k.toUpperCase() })),
      onchange: (e) => { e.stopPropagation(); this.kind = e.detail; this.shows(); } });
    this.sets = el("div", { className: "sets c-colour-sets" });
    this.append(this.field, bar("hue", "Hue", 360, "h"), ...(this.opt("alpha", false) ? [bar("alpha", "Opacity", 100, "a")] : []),
      el("div", { className: "code" }, kinds, this.code), this.sets);
    this.lists();
    this.shows();
  }
  // the field's edges are read once, as the press starts
  drag(e) {
    if (e.button) return;
    e.preventDefault();
    this.field.focus({ preventScroll: true });
    const r = this.field.getBoundingClientRect();
    const to = (m) => {
      this.hsv.s = Math.max(0, Math.min(1, (m.clientX - r.left) / r.width));
      this.hsv.v = 1 - Math.max(0, Math.min(1, (m.clientY - r.top) / r.height));
      this.tell("input");
    };
    const done = () => { this.field.onpointermove = this.field.onpointerup = this.field.onpointercancel = null; this.tell("change"); };
    try { this.field.setPointerCapture(e.pointerId); } catch { /* the pointer is gone already */ }
    this.field.onpointermove = to;
    this.field.onpointerup = this.field.onpointercancel = done;
    to(e);
  }
  step(e) {
    const by = e.shiftKey ? 0.1 : 0.01;
    const d = { ArrowLeft: [-by, 0], ArrowRight: [by, 0], ArrowUp: [0, by], ArrowDown: [0, -by] }[e.key];
    if (!d) return;
    e.preventDefault();
    e.stopPropagation();
    this.hsv.s = Math.max(0, Math.min(1, this.hsv.s + d[0]));
    this.hsv.v = Math.max(0, Math.min(1, this.hsv.v + d[1]));
    this.tell("input");
    this.tell("change");
  }
  typed() {
    const hex = this.kind === "hex" ? fromHex(this.code.value) : null;
    const c = this.kind === "hex" ? hex && { ...rgbToHsv(hex), a: this.opt("alpha", false) ? hex.a : 1 } : fromParts(this.kind, this.code.value);
    if (!c) return null;
    // a grey has no hue of its own: the bar stays where it was
    return { a: this.hsv.a, ...c, h: c.s ? c.h : this.hsv.h };
  }
  tell(kind, typing = false) {
    this.shows(typing);
    if (kind === "change") { this._recent = remember(this._recent ?? [], this.value); this.lists(); }
    this.dispatchEvent(new CustomEvent(kind, { detail: this.value }));
  }
  shows(typing = false) {
    if (!this.field) return;
    const { h, s, v, a } = this.hsv;
    this.style.setProperty("--h", String(h));
    this.style.setProperty("--c", toHex(hsvToRgb(this.hsv)));
    this.dot.style.left = `${s * 100}%`;
    this.dot.style.top = `${(1 - v) * 100}%`;
    this.field.ariaValueNow = String(Math.round(s * 100));
    this.field.ariaValueText = `Saturation ${Math.round(s * 100)} %, brightness ${Math.round(v * 100)} %`;
    this.hueBar.value = h;
    if (this.alphaBar) this.alphaBar.value = a * 100;
    if (!typing) { this.code.value = write(this.kind, this.hsv); this.code.ariaInvalid = "false"; }
  }
  lists() {
    const swatch = (c) => {
      const b = el("button", { type: "button", className: "sw", ariaLabel: c, title: c, ariaPressed: String(c === this.value), onclick: () => { this.value = c; this.tell("change"); } });
      b.style.setProperty("--c", c);
      return b;
    };
    const saved = this._saved, recent = this._recent ?? [];
    const save = () => { this._saved = saved.includes(this.value) ? saved.filter((c) => c !== this.value) : [...saved, this.value]; this.lists(); this.dispatchEvent(new CustomEvent("saved", { detail: this._saved })); };
    const has = saved?.includes(this.value);
    // pressed from here, it is put back where it was
    const at = [...this.sets.querySelectorAll("button")].indexOf(document.activeElement);
    this.sets.replaceChildren(
      ...(recent.length ? [el("div", { className: "label", text: "Recent" }), el("div", { className: "set" }, recent.map(swatch))] : []),
      ...(saved ? [el("div", { className: "label", text: "Saved" }), el("div", { className: "set" }, saved.map(swatch),
        el("button", { type: "button", className: "sw add", ariaLabel: has ? "Remove this colour from saved" : "Save this colour", onclick: save }, icon(has ? "x" : "plus", 12)))] : []));
    if (at >= 0) { const all = this.sets.querySelectorAll("button"); all[Math.min(at, all.length - 1)]?.focus(); }
  }
  get value() { const c = this.hsv ?? { h: 0, s: 0, v: 0, a: 1 }; return toHex({ ...hsvToRgb(c), a: c.a }); }
  set value(text) {
    const c = fromHex(text ?? "");
    if (!c) return;
    const hsv = rgbToHsv(c);
    this.hsv = { ...hsv, h: hsv.s ? hsv.h : (this.hsv?.h ?? 0), a: c.a };
    this.shows();
    if (this.sets) this.lists();
  }
}
adopt("colour-sets", `.c-colour-sets { display: flex; flex-direction: column; gap: 6px; } .c-colour-sets:empty { display: none; } .c-colour-sets .set + .label { margin-top: 6px; }`);
prop(Colour, "alpha", "recent", "saved");
customElements.define("c-colour", Colour);

class ColourButton extends Kit {
  build() {
    this.button = el("button", { type: "button", className: "sw", disabled: Boolean(this._disabled), onclick: () => this.pick() });
    this.button.ariaHasPopup = "dialog";
    this.append(this.button);
    this.shows();
  }
  shows() {
    if (!this.button) return;
    this.button.style.setProperty("--c", this.value);
    this.button.ariaLabel = `${this.opt("label", "Colour")}: ${this.value}`;
  }
  // the picker is made only now
  pick() {
    const c = el("c-colour", { alpha: this._alpha, recent: this._recent, saved: this._saved, value: this.value });
    for (const kind of ["input", "change"]) {
      c.addEventListener(kind, (e) => {
        this._value = e.detail;
        this._recent = c.recent;
        this.shows();
        this.dispatchEvent(new CustomEvent(kind, { detail: e.detail }));
      });
    }
    c.addEventListener("saved", (e) => { this._saved = e.detail; this.dispatchEvent(new CustomEvent("saved", { detail: e.detail })); });
    popover(this, { label: this.opt("label", "Colour"), body: c });
  }
  get value() { return this._value ?? "#000000"; }
  set value(v) { this._value = v; this.shows(); }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.button) this.button.disabled = Boolean(v); }
}
for (const name of ["alpha", "recent", "saved"]) Object.defineProperty(ColourButton.prototype, name, { get() { return this[`_${name}`]; }, set(v) { this[`_${name}`] = v; } });
prop(ColourButton, "label");
customElements.define("c-colourbutton", ColourButton);
