import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// How far something is: `value` 0 to 1, or null while nobody knows; `label`
// what it is, `text` how much is left ("3 of 12"); `bare` the bar alone;
// `tone` warn when it stopped
adopt("progress", `
c-progress { display: grid; grid-template-columns: 1fr auto; gap: 6px 12px; width: 100%; font-size: var(--t-sm); }
c-progress .label { font-weight: 600; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-progress .text { color: var(--ink-3); font-variant-numeric: tabular-nums; }
c-progress .bar { grid-column: 1 / -1; height: 6px; border-radius: 3px; overflow: hidden; background: var(--line-soft); }
c-progress .bar span { display: block; height: 100%; border-radius: 3px; background: var(--accent); transform-origin: left; transition: transform .2s ease-out; }
c-progress.warn .bar span { background: var(--danger-ink); }
c-progress .bar.going span { width: 40%; animation: c-going 1.2s ease-in-out infinite; }
@keyframes c-going { from { transform: translateX(-100%); } to { transform: translateX(250%); } }
@media (prefers-reduced-motion: reduce) { c-progress .bar span { transition: none; } c-progress .bar.going span { width: 100%; animation: none; opacity: .5; } }
@media (forced-colors: active) { c-progress .bar { border: 1px solid CanvasText; } c-progress .bar span { background: Highlight; } }
`);

class Progress extends Kit {
  build() {
    this.classList.toggle("warn", this.opt("tone") === "warn");
    const label = this.opt("label", ""), bare = Boolean(this.opt("bare", false));
    this.fill = el("span");
    this.bar = el("div", { className: "bar", role: "progressbar", ariaLabel: label, ariaValueMin: "0", ariaValueMax: "100" }, this.fill);
    this.words = el("span", { className: "text" });
    this.append(...(bare ? [this.bar] : [el("span", { className: "label", text: label, title: label }), this.words, this.bar]));
    this.shows();
  }
  // told often: only the bar and the words are written
  shows() {
    if (!this.bar) return;
    const v = this._value ?? null;
    this.bar.classList.toggle("going", v === null);
    this.bar.ariaValueNow = v === null ? null : String(Math.round(v * 100));
    this.fill.style.transform = v === null ? "" : `scaleX(${Math.max(0, Math.min(1, v))})`;
    this.words.textContent = this._text ?? (v === null ? "" : `${Math.round(v * 100)} %`);
  }
  get value() { return this._value ?? null; }
  set value(v) { this._value = v; this.shows(); }
  get text() { return this._text; }
  set text(v) { this._text = v; this.shows(); }
}
prop(Progress, "label", "bare", "tone");
customElements.define("c-progress", Progress);
