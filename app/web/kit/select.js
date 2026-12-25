import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// One of a list, in the system's own list (its keyboard, touch and screen
// reader): `options` [{ value, label, disabled }], or [{ title, options }]
// for groups; `value`; `label`, said alone and not shown with `bare`;
// `line`: a word of help over it;
// `size` small. Fires "change" (detail: the value)
adopt("select", `
c-select { display: block; width: 100%; }
c-select.bare { display: inline-block; width: auto; max-width: 100%; }
c-select label { display: flex; flex-direction: column; gap: 6px; }
c-select .label { font-size: var(--t-sm); font-weight: 600; }
c-select .line { font-size: var(--t-sm); color: var(--ink-3); }
c-select .box { position: relative; display: block; }
c-select select { -webkit-appearance: none; appearance: none; width: 100%; height: 46px; padding: 0 38px 0 14px; border: 1px solid var(--edge); border-radius: var(--r);
  background: var(--paper); color: var(--ink); font: var(--t) var(--sans); text-overflow: ellipsis; cursor: pointer; }
c-select.small select { height: 36px; padding: 0 32px 0 12px; border-radius: var(--r-sm); font: 600 var(--t-sm) var(--sans); }
c-select select:hover { background: var(--panel); }
c-select select:disabled { opacity: .5; cursor: default; }
c-select .icon { position: absolute; right: 12px; top: 50%; width: 14px; height: 14px; margin-top: -7px; pointer-events: none; color: var(--ink-3); }
c-select option, c-select optgroup { background: #fff; color: #1A1F1C; }
`);

class Select extends Kit {
  build() {
    const bare = Boolean(this.opt("bare", false)), label = this.opt("label", "");
    this.classList.toggle("bare", bare);
    this.classList.toggle("small", this.opt("size") === "small");
    const one = (o) => el("option", { value: o.value, text: o.label ?? o.value, disabled: Boolean(o.disabled) });
    this.select = el("select", { disabled: Boolean(this._disabled), onchange: (e) => {
      e.stopPropagation();
      this._value = this.select.value;
      this.dispatchEvent(new CustomEvent("change", { detail: this._value }));
    } }, (this._options ?? []).map((o) => (o.options ? el("optgroup", { label: o.title }, o.options.map(one)) : one(o))));
    if (this._value !== undefined) this.select.value = this._value;
    if (bare) this.select.ariaLabel = label;
    const line = this.opt("line"), box = el("span", { className: "box" }, this.select, icon("down"));
    this.append(bare ? box : el("label", {}, el("span", { className: "label", text: label }), line ? el("span", { className: "line", text: line }) : null, box));
  }
  get value() { return this.select ? this.select.value : this._value; }
  set value(v) { this._value = v; if (this.select) this.select.value = v; }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.select) this.select.disabled = Boolean(v); }
  focus(o) { this.select?.focus(o); }
}
prop(Select, "options", "label", "bare", "size", "line");
customElements.define("c-select", Select);
