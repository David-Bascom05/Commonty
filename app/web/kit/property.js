import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// One thing's property and what it is now, pressed to change it: `label`,
// `value` (text, or a list of elements and texts; nothing shows `none`),
// `icon`, `key` (the page's own key for it, said in its title), `bare` (the
// label said, not shown), `fixed` (shown, never changed).
// `list`: () => what picker.js takes, opened at it; without one it fires "open"
adopt("property", `
c-property { display: grid; grid-template-columns: 84px minmax(0, 1fr); align-items: center; gap: 8px; min-height: 32px; font: var(--t-sm)/1.35 var(--sans); }
c-property.bare { display: inline-grid; grid-template-columns: minmax(0, 1fr); max-width: 100%; }
c-property .prop-name { color: var(--ink-3); }
c-property .prop-value { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; min-width: 0; min-height: 30px; padding: 4px 8px; border: 1px solid transparent; border-radius: var(--r-sm); color: var(--ink); font: inherit; text-align: left; overflow-wrap: anywhere; }
c-property button { background: none; cursor: pointer; }
c-property.bare button { border-color: var(--edge); background: var(--paper); font-weight: 600; }
c-property button:hover, c-property button[aria-expanded="true"] { background: var(--paper); border-color: var(--edge); }
c-property.bare button:hover { background: var(--panel); }
c-property .prop-none { color: var(--ink-4); }
c-property .prop-value > .icon { width: 16px; height: 16px; color: var(--ink-3); }
@media (pointer: coarse) { c-property .prop-value { min-height: 44px; } }
`);

class Property extends Kit {
  build() {
    const label = this.opt("label", ""), bare = Boolean(this.opt("bare", false)), value = [this._value ?? []].flat().filter((v) => v !== "" && v !== null);
    this.classList.toggle("bare", bare);
    const shown = [this.opt("icon") ? icon(this.opt("icon")) : null, value.length ? value : el("span", { className: "prop-none", text: this.opt("none", bare ? label : "None") })].flat();
    const key = this.opt("key");
    this.button = this.opt("fixed", false) ? null : el("button", { type: "button", className: "prop-value", title: key ? `${label} (${key})` : label, ariaHasPopup: "dialog", ariaExpanded: "false", onclick: () => this.open() }, ...shown);
    this.append(...[bare ? null : el("span", { className: "prop-name", text: label }), this.button ?? el("span", { className: "prop-value" }, ...shown)].filter(Boolean));
    // read out as "Status, Todo": the name first, then what it is
    if (this.button) this.button.ariaLabel = `${label}, ${this.button.textContent}`;
  }
  open() {
    if (!this._list) { this.dispatchEvent(new CustomEvent("open")); return; }
    import("./picker.js").then((m) => { if (this.isConnected) m.picker(this, { label: this.opt("label", ""), ...this._list() }); });
  }
  // told by what is opened at it
  get expanded() { return this.button?.ariaExpanded === "true"; }
  set expanded(v) { if (this.button) this.button.ariaExpanded = String(Boolean(v)); }
  focus(o) { this.button?.focus(o); }
}
prop(Property, "label", "value", "icon", "none", "key", "bare", "fixed", "list");
customElements.define("c-property", Property);
