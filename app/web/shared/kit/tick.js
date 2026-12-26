import { Kit, el, prop } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";

// A box to tick with nothing beside it, for a line or a cell that has its own
// words: `label` its name, `checked`, `disabled`. Fires "change" (detail: true
// or false). With words of its own, c-check. Drawn here: an engine draws its
// own box in its own size, and cuts what does not fit in the one asked for
adopt("tick", `
c-tick { display: inline-grid; flex: none; width: 18px; height: 18px; }
c-tick input { appearance: none; -webkit-appearance: none; position: relative; width: 18px; height: 18px; margin: 0; border: 2px solid var(--ink-4); border-radius: 4px; background: var(--paper); cursor: pointer; }
c-tick input:hover { border-color: var(--ink-2); }
c-tick input:checked { border-color: var(--accent); background: var(--accent); }
c-tick input::after { content: ""; position: absolute; left: 4px; top: 1px; width: 5px; height: 9px; border: solid var(--paper); border-width: 0 2px 2px 0; transform: rotate(45deg); opacity: 0; }
c-tick input:checked::after { opacity: 1; }
c-tick input:disabled { opacity: .5; cursor: default; }
@media (pointer: coarse) { c-tick input::before { content: ""; position: absolute; inset: -14px; } }
@media (forced-colors: active) { c-tick input { forced-color-adjust: none; border-color: CanvasText; background: Canvas; } c-tick input:checked { background: Highlight; border-color: Highlight; } c-tick input::after { border-color: HighlightText; } }
`);

class Tick extends Kit {
  build() {
    this.input = el("input", { type: "checkbox", ariaLabel: this.opt("label", ""), checked: Boolean(this._checked), disabled: Boolean(this._disabled),
      onchange: (e) => { e.stopPropagation(); this._checked = this.input.checked; this.dispatchEvent(new CustomEvent("change", { detail: this.input.checked })); } });
    this.append(this.input);
  }
  get checked() { return this.input ? this.input.checked : Boolean(this._checked); }
  set checked(v) { this._checked = Boolean(v); if (this.input) this.input.checked = this._checked; }
  focus(o) { this.input?.focus(o); }
}
prop(Tick, "label", "disabled");
customElements.define("c-tick", Tick);
