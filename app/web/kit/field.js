import { Kit, el, prop } from "./dom.js";

// a labelled text field; `value` reads and writes its input, so take() can
// empty a secret one as it reads it. `lines`: that many lines to write in
class Field extends Kit {
  build() {
    this.classList.toggle("mono-input", Boolean(this.opt("mono", false)));
    const lines = Number(this.opt("lines", 0));
    this.input = el(lines ? "textarea" : "input", {
      ...(lines ? { rows: lines } : { type: this.opt("type", "text") }),
      placeholder: this.opt("placeholder", ""),
      autocomplete: this.opt("autocomplete", "off"),
      spellcheck: false,
      required: Boolean(this.opt("required", false)),
      readOnly: Boolean(this.opt("readonly", false)),
    });
    if (this.opt("inputmode")) this.input.inputMode = this.opt("inputmode");
    if (this._initial !== undefined) this.input.value = this._initial;
    this.append(el("label", {}, el("span", { className: "label", text: this.opt("label", "") }), this.input));
  }
  get value() { return this.input ? this.input.value : (this._initial ?? ""); }
  set value(v) { if (this.input) this.input.value = v; else this._initial = v; }
  focus() { this.input?.focus(); }
}
prop(Field, "label", "type", "placeholder", "autocomplete", "mono", "inputmode", "required", "readonly", "lines");
customElements.define("c-field", Field);
