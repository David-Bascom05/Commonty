// A part the albums screens need that the kit does not have yet, in the
// kit's form so it can move there; it goes when the kit's own lands
"use strict";

import { Kit, el, prop } from "../../kit/dom.js";

// a field that reads as the words it holds until it is typed in; `label`
// names it. "change" fires when it is left changed or Enter is pressed
class InlineField extends Kit {
  build() {
    this.input = el("input", { ariaLabel: this.opt("label", ""), placeholder: this.opt("placeholder", ""), maxLength: 500, // the kit has no field that reads as its words until typed in
      autocomplete: "off", value: this._value ?? "",
      onkeydown: (e) => { if (e.key === "Enter") this.input.blur(); } });
    this.replaceChildren(this.input);
  }
  get value() { return this.input ? this.input.value : (this._value ?? ""); }
  set value(v) { this._value = v; if (this.input) this.input.value = v; }
  focus() { this.input?.focus(); }
  select() { this.input?.select(); }
}
prop(InlineField, "label", "placeholder");

if (!customElements.get("c-inline-field")) customElements.define("c-inline-field", InlineField);
