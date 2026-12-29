import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// One thing's property and what it is now, pressed to change it: `label`,
// `value` (text, or a list of elements and texts; nothing shows `none`),
// `icon`, `key` (the page's own key for it, said in its title), `bare` (a chip:
// the label said, not shown; with nothing in it, its symbol and its name),
// `fixed` (shown, never changed), `compact` (a symbol alone: what the value has
// of elements, a dot or a face, else the icon; the rest is in its title),
// `size` small (24 px, for a row or a card), `mixed` (it stands for several things that differ:
// `value` is then what they have, the first three elements of it shown).
// `list`: () => what picker.js takes, opened at it; without one it fires "open"
adopt("property", `
c-property { display: grid; grid-template-columns: 84px minmax(0, 1fr); align-items: center; gap: 8px; min-height: 32px; font: var(--t-sm)/1.35 var(--sans); }
c-property.bare { display: inline-grid; grid-template-columns: minmax(0, 1fr); max-width: 100%; min-height: 0; vertical-align: middle; }
c-property .prop-name { color: var(--ink-3); }
c-property .prop-value { display: flex; flex-wrap: wrap; align-items: center; gap: 6px; min-width: 0; min-height: 30px; padding: 4px 8px; border: 1px solid transparent; border-radius: var(--r-sm); color: var(--ink); font: inherit; text-align: left; overflow-wrap: anywhere; }
c-property button { background: none; cursor: pointer; }
c-property.bare .prop-value { flex-wrap: nowrap; height: 30px; padding: 0 9px; white-space: nowrap; }
c-property.bare button { border-color: var(--line); background: var(--paper); font-weight: 500; }
c-property button:hover, c-property button[aria-expanded="true"] { background: var(--paper); border-color: var(--edge); }
c-property.bare button:hover, c-property.bare button[aria-expanded="true"] { background: var(--panel); }
c-property .prop-text { min-width: 0; overflow: hidden; text-overflow: ellipsis; }
c-property.compact { display: inline-block; min-height: 0; vertical-align: middle; }
c-property.compact .prop-value { position: relative; flex-wrap: nowrap; justify-content: center; gap: 4px; box-sizing: border-box; min-width: 30px; height: 30px; min-height: 0; padding: 0 6px; }
c-property.compact button { border-color: transparent; background: none; }
c-property.compact button:hover, c-property.compact button[aria-expanded="true"] { background: var(--picked); border-color: transparent; }
c-property.small:is(.bare, .compact) .prop-value { height: 24px; min-width: 24px; padding: 0 4px; gap: 5px; font-size: var(--t-xs); }
c-property.compact.set .prop-value > .icon { color: var(--ink); }
/* several that differ: a bar under the symbol */
c-property.compact.mixed .prop-value::after { content: ""; position: absolute; left: 50%; bottom: 3px; width: 12px; height: 2px; margin-left: -6px; border-radius: 1px; background: var(--ink-3); }
c-property .prop-none { color: var(--ink-4); }
c-property .prop-value > .icon { width: 16px; height: 16px; color: var(--ink-3); }
@media (pointer: coarse) { c-property button.prop-value, c-property.compact button.prop-value { min-width: 44px; min-height: 44px; } }
`);

class Property extends Kit {
  build() {
    const label = this.opt("label", ""), bare = Boolean(this.opt("bare", false)), compact = Boolean(this.opt("compact", false)), mixed = Boolean(this.opt("mixed", false));
    const value = [this._value ?? []].flat().filter((v) => v !== "" && v !== null), marks = value.filter((v) => typeof v !== "string").slice(0, 3);
    for (const [c, on] of Object.entries({ bare, compact, mixed, small: this.opt("size") === "small", set: value.length > 0 })) this.classList.toggle(c, on);
    const none = this.opt("none", bare ? label : "None"), ic = this.opt("icon") ? icon(this.opt("icon")) : null;
    // what it is now, in words: a symbol's mark (a face's letters) is none of them
    const texts = value.filter((v) => typeof v === "string");
    const words = mixed ? "Mixed" : (compact && texts.length ? texts : value.map((v) => (typeof v === "string" ? v : v.textContent))).join(" ").trim() || none;
    // a chip cuts what is too long, elsewhere it goes on in the next line
    const say = (v) => (bare && typeof v === "string" ? el("span", { className: "prop-text", text: v }) : v);
    const shown = (compact ? (marks.length ? marks : [ic])
      : [bare && !mixed && value.some((v) => typeof v !== "string") ? null : ic, ...(mixed ? [...marks, "Mixed"] : value.length ? value.map(say) : [el("span", { className: "prop-none", text: none })])]).filter(Boolean);
    const key = this.opt("key"), title = `${label}${compact ? `: ${words}` : ""}${key ? ` (${key})` : ""}`;
    this.button = this.opt("fixed", false) ? null : el("button", { type: "button", className: "prop-value", title, dataset: key ? { keys: key } : {}, ariaHasPopup: "dialog", ariaExpanded: "false", onclick: () => this.open() }, ...shown);
    this.append(...[bare || compact ? null : el("span", { className: "prop-name", text: label }), this.button ?? el("span", { className: "prop-value", title: compact ? title : "" }, ...shown)].filter(Boolean));
    // read out as "Status, Todo": the name first, then what it is
    if (this.button) this.button.ariaLabel = `${label}, ${words}`;
  }
  open() {
    if (!this._list) { this.dispatchEvent(new CustomEvent("open")); return; }
    import("./picker.js").then((m) => {
      if (!this.isConnected) return;
      const list = this._list();
      this.expanded = Boolean(m.picker(this, { label: this.opt("label", ""), opens: this.opt("key", ""), ...list, onclose: () => { this.expanded = false; list.onclose?.(); } }));
    });
  }
  get expanded() { return this.button?.ariaExpanded === "true"; }
  set expanded(v) { if (this.button) this.button.ariaExpanded = String(Boolean(v)); }
  focus(o) { this.button?.focus(o); }
}
prop(Property, "label", "value", "icon", "none", "key", "bare", "compact", "mixed", "fixed", "list", "size");
customElements.define("c-property", Property);
