import { Kit, el, prop } from "./dom.js";

// a labelled text field; `value` reads and writes its input, so take() can
// empty a secret one as it reads it. `lines`: that many lines to write in;
// `error`: what is wrong with it (words, or a failure), under it with Copy
// details; `disabled`. `line`: a word of help over it; `min`, `max`,
// `maxlength`: the input's own; `bare`: the label said and not shown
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
      disabled: Boolean(this._disabled),
    });
    if (this.opt("inputmode")) this.input.inputMode = this.opt("inputmode");
    for (const [k, p] of [["min", "min"], ["max", "max"], ["maxlength", "maxLength"]]) if (this.opt(k)) this.input[p] = this.opt(k);
    if (this._initial !== undefined) this.input.value = this._initial;
    const bare = Boolean(this.opt("bare", false)), line = this.opt("line");
    if (bare) this.input.ariaLabel = this.opt("label", "");
    this.append(el("label", {}, bare ? null : el("span", { className: "label", text: this.opt("label", "") }), line ? el("span", { className: "line", text: line }) : null, this.input, this.wrong = el("span", { className: "wrong", role: "alert", hidden: true })));
    this.shows();
  }
  // said without the field being made again: what is typed stays
  shows() {
    if (!this.input) return;
    this.input.disabled = Boolean(this._disabled);
    this.input.ariaInvalid = this._error ? "true" : null;
    const wrong = this._error;
    this.wrong.textContent = wrong ? wrong.text ?? String(wrong) : "";
    if (wrong) import("./failure.js").then((m) => { if (this._error === wrong && !this.wrong.querySelector("button")) this.wrong.append(m.copyDetails(m.failure(wrong))); });
    this.wrong.hidden = !this._error;
  }
  get error() { return this._error ?? null; }
  set error(v) { this._error = v; this.shows(); }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; this.shows(); }
  get value() { return this.input ? this.input.value : (this._initial ?? ""); }
  set value(v) { if (this.input) this.input.value = v; else this._initial = v; }
  focus() { this.input?.focus(); }
}
prop(Field, "label", "type", "placeholder", "autocomplete", "mono", "inputmode", "required", "readonly", "lines", "line", "min", "max", "maxlength", "bare");
customElements.define("c-field", Field);
