import { Kit, el, prop } from "./dom.js";

// A PIN typed into one hidden field and shown as filled cells. `value`
// reads and writes the field, so take() empties it as it reads
class Pin extends Kit {
  build() {
    this.input = el("input", { type: "password", inputMode: "numeric", autocomplete: "off", ariaLabel: this.opt("label", "PIN") });
    this.cells = el("span", { className: "cells", ariaHidden: "true" });
    this.input.addEventListener("input", () => this.draw());
    this.input.addEventListener("focus", () => { this.classList.add("focused"); this.draw(); });
    this.input.addEventListener("blur", () => this.classList.remove("focused"));
    this.cells.addEventListener("click", () => this.input.focus());
    this.append(el("label", {}, el("span", { className: "label", text: this.opt("label", "Device PIN") }), this.cells, this.input));
    this.draw();
  }
  draw() {
    // the PIN's length only, never its digits
    const n = this.input.value.length;
    const count = Math.max(6, n + (n >= 6 ? 1 : 0));
    this.cells.style.setProperty("--cells", String(count));
    this.cells.replaceChildren(...Array.from({ length: count }, (_, i) =>
      el("span", { className: `cell${i < n ? " on" : ""}${i === n ? " at" : ""}` })));
  }
  get value() { return this.input ? this.input.value : ""; }
  set value(v) { if (this.input) { this.input.value = v; this.draw(); } }
  focus() { this.input?.focus(); }
}
prop(Pin, "label");
customElements.define("c-pin", Pin);
