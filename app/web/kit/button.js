import { Kit, el, icon, prop } from "./dom.js";

// variant: primary (default), secondary, quiet, danger; size: small, tiny;
// full: as wide as its place; busy: at work, and not to be pressed
class Button extends Kit {
  build() {
    if (this._label === undefined && !this.hasAttribute("label")) this._label = this.textContent.trim();
    for (const c of ["secondary", "quiet", "danger", "small", "tiny"]) this.classList.remove(c);
    const v = this.opt("variant", "primary");
    if (v !== "primary") this.classList.add(v);
    if (this.opt("size")) this.classList.add(this.opt("size"));
    this.classList.toggle("full", this.opt("full", false) !== false && this.opt("full") !== "false");
    const b = el("button", { type: this.opt("type", "button"), disabled: Boolean(this._disabled || this._busy), ariaBusy: this._busy ? "true" : null });
    const i = this.opt("icon");
    if (this._busy) b.append(el("span", { className: "c-spin" })); else if (i) b.append(icon(i));
    this.words = el("span", { text: this.opt("label", "") });
    b.append(this.words);
    this.textContent = "";
    this.append(b);
    this.button = b;
  }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; if (this.button) this.button.disabled = Boolean(v || this._busy); }
  // other words on the same button, so it keeps its focus
  get label() { return this.opt("label"); }
  set label(v) { this._label = v; if (this.words) this.words.textContent = v ?? ""; }
  focus() { this.button?.focus(); }
}
prop(Button, "busy", "variant", "icon", "full", "type", "size");
customElements.define("c-button", Button);
