import { Kit, el, prop } from "./dom.js";

// A device PIN: exactly 6 digits, typed into one hidden field and shown as
// filled cells. `value` reads and writes the field, so take() empties it as
// it reads. A form holding a PIN short of 6 digits does not submit
export const PIN_LENGTH = 6;
const digits = (v) => String(v ?? "").replace(/\D/g, "").slice(0, PIN_LENGTH);

// capture at the document runs before the form's own submit handlers
document.addEventListener("submit", (e) => {
  const short = [...e.target.querySelectorAll("c-pin")].find((p) => !p.complete);
  if (!short) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  short.focus();
}, true);

class Pin extends Kit {
  build() {
    this.input = el("input", { type: "password", inputMode: "numeric", pattern: "[0-9]*", maxLength: PIN_LENGTH, autocomplete: "off", ariaLabel: this.opt("label", "PIN") });
    this.cells = el("span", { className: "cells", ariaHidden: "true" });
    this.input.addEventListener("input", () => {
      const v = digits(this.input.value);
      if (v !== this.input.value) this.input.value = v;
      this.draw();
    });
    this.input.addEventListener("focus", () => { this.classList.add("focused"); this.draw(); });
    this.input.addEventListener("blur", () => this.classList.remove("focused"));
    this.cells.addEventListener("click", () => this.input.focus());
    this.append(el("label", {}, el("span", { className: "label", text: this.opt("label", "Device PIN") }), this.cells, this.input));
    this.draw();
  }
  draw() {
    // the PIN's length only, never its digits
    const n = this.input.value.length;
    this.cells.style.setProperty("--cells", String(PIN_LENGTH));
    this.cells.replaceChildren(...Array.from({ length: PIN_LENGTH }, (_, i) =>
      el("span", { className: `cell${i < n ? " on" : ""}${i === n ? " at" : ""}` })));
  }
  get value() { return this.input ? this.input.value : ""; }
  set value(v) { if (this.input) { this.input.value = digits(v); this.draw(); } }
  get complete() { return this.value.length === PIN_LENGTH; }
  focus() { this.input?.focus(); }
}
prop(Pin, "label");
customElements.define("c-pin", Pin);
