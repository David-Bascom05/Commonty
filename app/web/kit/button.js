import { Kit, el, icon, prop } from "./dom.js";

// variant: primary (default), secondary, quiet, danger; size: small, tiny;
// full: as wide as its place; `busy`: a ring turns in it and it cannot be
// pressed; `popup`, `expanded`: what menuButton (menu.js) says of it
class Button extends Kit {
  build() {
    if (this._label === undefined && !this.hasAttribute("label")) this._label = this.textContent.trim();
    for (const c of ["secondary", "quiet", "danger", "small", "tiny"]) this.classList.remove(c);
    const v = this.opt("variant", "primary");
    if (v !== "primary") this.classList.add(v);
    if (this.opt("size")) this.classList.add(this.opt("size"));
    this.classList.toggle("full", this.opt("full", false) !== false && this.opt("full") !== "false");
    const b = el("button", { type: this.opt("type", "button") });
    const i = this.opt("icon");
    if (i) b.append(icon(i));
    b.append(el("span", { text: this.opt("label", "") }));
    this.textContent = "";
    this.append(b);
    this.button = b;
    this.shows();
  }
  shows() {
    const b = this.button;
    if (!b) return;
    b.disabled = Boolean(this._disabled) || Boolean(this._busy);
    b.ariaBusy = this._busy ? "true" : null;
    b.ariaHasPopup = this._popup ?? null;
    b.ariaExpanded = this._popup ? String(Boolean(this._expanded)) : null;
    const spin = b.querySelector(".c-spin");
    if (this._busy && !spin) b.prepend(el("span", { className: "c-spin", ariaHidden: "true" }));
    else if (!this._busy) spin?.remove();
  }
  get disabled() { return Boolean(this._disabled); }
  set disabled(v) { this._disabled = v; this.shows(); }
  get busy() { return Boolean(this._busy); }
  set busy(v) { this._busy = v; this.shows(); }
  get popup() { return this._popup; }
  set popup(v) { this._popup = v; this.shows(); }
  get expanded() { return Boolean(this._expanded); }
  set expanded(v) { this._expanded = v; this.shows(); }
  focus() { this.button?.focus(); }
}
prop(Button, "label", "variant", "icon", "full", "type", "size");
customElements.define("c-button", Button);
