import { Kit, el, prop } from "./dom.js";

// a labelled text field; `value` reads and writes its input, so take() can
// empty a secret one as it reads it. `lines`: that many lines to write in;
// `error`: what is wrong with it (words, or a failure), under it with Copy
// details; `disabled`. `line`: a word of help over it; `min`, `max`, `step`,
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
    for (const [k, p] of [["min", "min"], ["max", "max"], ["step", "step"], ["maxlength", "maxLength"]]) {
      const v = this.opt(k);
      if (v !== undefined && v !== null) this.input[p] = v;
    }
    if (this._initial !== undefined) this.input.value = this._initial;
    const bare = Boolean(this.opt("bare", false)), line = this.opt("line");
    if (bare) this.input.ariaLabel = this.opt("label", "");
    // a secret is nowhere but in its input, which take() empties
    this._initial = undefined;
    this.append(el("label", {}, bare ? null : el("span", { className: "label", text: this.opt("label", "") }), line ? el("span", { className: "line", text: line }) : null, this.input));
    // beside the label: a press on it is not the field's, nor its words the name
    this.append(this.wrong = el("div", { className: "wrong", hidden: true }, el("span", { role: "alert" })));
    this.shows();
  }
  hold() { if (this.input) this._initial = this.input.value; }
  // said without the field being made again: what is typed stays
  shows() {
    if (!this.input) return;
    this.input.disabled = Boolean(this._disabled);
    this.input.ariaInvalid = this._error ? "true" : null;
    const wrong = this._error;
    this.input.ariaDescribedByElements = wrong ? [this.wrong.firstChild] : null;
    this.wrong.hidden = !wrong;
    this.wrong.firstChild.textContent = wrong ? wrong.text ?? String(wrong) : "";
    while (this.wrong.children.length > 1) this.wrong.lastChild.remove();
    if (wrong) import("./failure.js").then((m) => { if (this._error !== wrong || this.wrong.children.length > 1) return; const f = m.failure(wrong); this.wrong.firstChild.textContent = f.text; this.wrong.append(...m.beside(f)); });
  }
  get error() { return this._error ?? null; }
  set error(v) { this._error = v; this.shows(); }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; this.shows(); }
  get value() { return this.input ? this.input.value : (this._initial ?? ""); }
  set value(v) { if (this.input) this.input.value = v; else this._initial = v; }
  focus() { this.input?.focus(); }
}
prop(Field, "label", "type", "placeholder", "autocomplete", "mono", "inputmode", "required", "readonly", "lines", "line", "min", "max", "step", "maxlength", "bare");
customElements.define("c-field", Field);
