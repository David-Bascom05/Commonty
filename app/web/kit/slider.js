import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A slider: `label`, `min`, `max`, `step`, `value`; `from`: where its fill
// starts (0 in -100 to 100), `format(value)` what is shown and said, `reset`
// the value a double click puts back, `bare` its track alone (the label still
// said). Fires "input" as it moves and "change" when let go (detail: the
// number). The browser's own range: arrows, Page keys, Home, End, touch
adopt("slider", `
c-slider { display: block; width: 100%; min-width: 0; }
c-slider label { display: grid; grid-template-columns: 1fr auto; gap: 4px 12px; font-size: var(--t-sm); }
c-slider .label { font-weight: 600; }
c-slider output { color: var(--ink-3); font-variant-numeric: tabular-nums; white-space: nowrap; }
c-slider input, c-colour .bar input { grid-column: 1 / -1; -webkit-appearance: none; appearance: none; width: 100%; height: 24px; margin: 0; background: none; cursor: pointer; touch-action: pan-y; }
c-slider input::-webkit-slider-runnable-track { height: 4px; border-radius: 2px;
  background: linear-gradient(to right, var(--edge) var(--lo, 0%), var(--accent) var(--lo, 0%), var(--accent) var(--hi, 0%), var(--edge) var(--hi, 0%)); }
c-slider input::-webkit-slider-thumb, c-colour .bar input::-webkit-slider-thumb { -webkit-appearance: none; width: 18px; height: 18px; margin-top: -7px; border-radius: 50%;
  border: 2px solid var(--accent); background: #fff; box-shadow: 0 1px 3px rgba(15, 31, 51, .3); }
c-slider input:active::-webkit-slider-thumb { transform: scale(1.12); }
c-slider input:disabled { opacity: .5; cursor: default; }
@media (pointer: coarse) { c-slider input { height: 44px; } c-slider input::-webkit-slider-thumb { width: 24px; height: 24px; margin-top: -10px; } }
@media (forced-colors: active) { c-slider input { -webkit-appearance: auto; appearance: auto; } }
`);

class Slider extends Kit {
  build() {
    const bare = Boolean(this.opt("bare", false)), label = this.opt("label", "");
    const num = (n, d) => Number(this.opt(n, d));
    this.input = el("input", { type: "range", min: num("min", 0), max: num("max", 100), step: this.opt("step", 1), disabled: Boolean(this._disabled) });
    this.input.value = this._value ?? this.opt("value", 0);
    if (bare) this.input.ariaLabel = label;
    this.out = el("output");
    for (const kind of ["input", "change"]) {
      this.input.addEventListener(kind, (e) => {
        e.stopPropagation();
        this._value = Number(this.input.value);
        this.shows();
        this.dispatchEvent(new CustomEvent(kind, { detail: this._value }));
      });
    }
    this.input.addEventListener("dblclick", () => {
      if (this._reset === undefined || this._reset === this.value) return;
      this.value = this._reset;
      for (const kind of ["input", "change"]) this.dispatchEvent(new CustomEvent(kind, { detail: this._value }));
    });
    this.append(bare ? this.input : el("label", {}, el("span", { className: "label", text: label }), this.out, this.input));
    this.shows();
  }
  shows() {
    const { min, max } = this.input, v = Number(this.input.value);
    const part = (x) => `${Math.max(0, Math.min(1, (x - min) / (max - min || 1))) * 100}%`;
    const from = Number(this._from ?? min);
    this.input.style.setProperty("--lo", part(Math.min(from, v)));
    this.input.style.setProperty("--hi", part(Math.max(from, v)));
    const words = this._format ? this._format(v) : String(v);
    this.out.textContent = words;
    if (this._format) this.input.ariaValueText = words;
  }
  get value() { return this.input ? Number(this.input.value) : Number(this._value ?? 0); }
  set value(v) { this._value = v; if (this.input) { this.input.value = v; this.shows(); } }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.input) this.input.disabled = Boolean(v); }
  focus(o) { this.input?.focus(o); }
}
prop(Slider, "label", "min", "max", "step", "from", "format", "bare");
Object.defineProperty(Slider.prototype, "reset", { get() { return this._reset; }, set(v) { this._reset = v; } });
customElements.define("c-slider", Slider);
