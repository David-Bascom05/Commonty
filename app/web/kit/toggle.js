import { Kit, el, prop } from "./dom.js";

// a switch; `onchange` is told the new state
class Toggle extends Kit {
  build() {
    this.button = el("button", {
      type: "button", role: "switch", ariaLabel: this.opt("label", ""),
      ariaChecked: String(Boolean(this._checked)),
      onclick: () => {
        this.checked = !this._checked;
        this.dispatchEvent(new CustomEvent("change", { detail: this._checked }));
      },
    }, el("span", { className: "knob" }));
    this.append(this.button);
  }
  get checked() { return Boolean(this._checked); }
  set checked(v) { this._checked = Boolean(v); if (this.button) this.button.ariaChecked = String(this._checked); }
}
prop(Toggle, "label");
customElements.define("c-toggle", Toggle);
