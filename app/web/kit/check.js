import { Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A box to tick: `label`, a `line` more, `checked`, `some` when only part of
// what it stands for is on, `disabled`. With `group` (a name) it is one of
// several, `value` which. `bare`: the label said and not shown. Fires "change" (detail: true or false; its value in
// a group). For a setting that acts at once, c-toggle
adopt("check", `
c-check { display: block; }
c-check label { display: flex; align-items: flex-start; gap: 10px; padding: 6px 0; font-size: var(--t); cursor: pointer; }
c-check input { flex: none; width: 18px; height: 18px; margin: 2px 0 0; accent-color: var(--green); cursor: inherit; }
c-check .line { display: block; font-size: var(--t-sm); color: var(--ink-3); }
c-check.off label { opacity: .5; cursor: default; }
@media (pointer: coarse) { c-check label { padding: 11px 0; } }
`);

class Check extends Kit {
  build() {
    const group = this.opt("group"), line = this.opt("line"), bare = Boolean(this.opt("bare", false));
    this.classList.toggle("off", Boolean(this._disabled));
    this.input = el("input", { type: group ? "radio" : "checkbox", name: group, value: this.opt("value", "on"), checked: Boolean(this._checked), disabled: Boolean(this._disabled), indeterminate: Boolean(this._some),
      onchange: (e) => {
        e.stopPropagation();
        this._some = false;
        this.dispatchEvent(new CustomEvent("change", { detail: group ? this.opt("value") : this.input.checked }));
      } });
    if (bare) this.input.ariaLabel = this.opt("label", "");
    this.append(el("label", {}, this.input, bare ? null : el("span", {}, this.opt("label", ""), line ? el("span", { className: "line", text: line }) : null)));
  }
  // what is ticked stays through a change to the rest (dom.js, update)
  hold() { if (this.input) this._checked = this.input.checked; }
  // the browser unticks the others of a group by itself
  get checked() { return this.input ? this.input.checked : Boolean(this._checked); }
  set checked(v) { this._checked = v; this._some = false; if (this.input) { this.input.checked = Boolean(v); this.input.indeterminate = false; } }
  focus(o) { this.input?.focus(o); }
}
prop(Check, "label", "bare", "line", "group", "value", "some", "disabled");
customElements.define("c-check", Check);
