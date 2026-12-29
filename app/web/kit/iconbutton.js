import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";
import "./tip.js";

// A button that is only an icon: `icon`, `label` (its name, and its tooltip),
// `size` small (32), usual (40) or large (44); `variant` plain, edge or
// primary; `keys` that do the same, shown in the tooltip; `pressed` true or
// false makes it one that stays down; `expanded` says whether what it shows is
// open; `count` a
// number on its corner; `disabled`, `busy`
adopt("iconbutton", `
c-iconbutton { display: inline-flex; flex: none; }
c-iconbutton button { position: relative; display: grid; place-items: center; width: 40px; height: 40px; padding: 0; border: 1px solid transparent; border-radius: var(--r-sm);
  background: transparent; color: var(--ink-3); cursor: pointer; }
c-iconbutton.small button { width: 32px; height: 32px; } c-iconbutton.large button { width: 44px; height: 44px; }
c-iconbutton button:hover, c-iconbutton button[aria-expanded="true"] { background: var(--panel); color: var(--ink); }
c-iconbutton button:active, c-iconbutton button[aria-pressed="true"] { background: var(--picked); color: var(--head); }
c-iconbutton.edge button { border-color: var(--edge); background: var(--paper); color: var(--head); }
c-iconbutton.edge button:hover { background: var(--panel); }
c-iconbutton.edge button:active, c-iconbutton.edge button[aria-pressed="true"] { background: var(--picked); border-color: var(--head); }
c-iconbutton.primary button { background: var(--green); color: #fff; }
c-iconbutton.primary button:hover, c-iconbutton.primary button:active, c-iconbutton.primary button[aria-pressed="true"] { background: var(--green-dark); color: #fff; }
c-iconbutton.primary button:active, c-iconbutton.primary button[aria-pressed="true"] { box-shadow: inset 0 0 0 2px var(--amber); }
c-iconbutton button:disabled { opacity: .5; cursor: default; }
c-iconbutton button:disabled:not([aria-pressed="true"]):hover { background: transparent; }
c-iconbutton.edge button:disabled:hover { background: var(--paper); } c-iconbutton.primary button:disabled:hover { background: var(--green); }
c-iconbutton .count { position: absolute; top: 2px; right: 2px; min-width: 16px; height: 16px; padding: 0 4px; border-radius: 8px; background: var(--amber); color: #1A1F1C; font: 700 var(--t-xs)/16px var(--sans); }
@media (pointer: coarse) { c-iconbutton.small button::before { content: ""; position: absolute; inset: -6px; } }
@media (forced-colors: active) { c-iconbutton button[aria-pressed="true"] { outline: 2px solid Highlight; } }
`);

class IconButton extends Kit {
  build() {
    for (const c of ["edge", "primary", "small", "large"]) this.classList.toggle(c, c === this.opt("variant") || c === this.opt("size"));
    const label = this.opt("label", "");
    this.button = el("button", { type: "button", ariaLabel: label, ariaKeyShortcuts: this.opt("keys") ?? null, dataset: { tip: label, ...(this.opt("keys") ? { keys: this.opt("keys") } : {}) } });
    this.append(this.button);
    this.shows();
  }
  // what changes without the button being made again, so it keeps its focus
  shows() {
    const b = this.button;
    if (!b) return;
    b.disabled = Boolean(this._disabled) || Boolean(this._busy);
    b.ariaBusy = this._busy ? "true" : null;
    b.ariaPressed = this._pressed === undefined ? null : String(Boolean(this._pressed));
    b.ariaHasPopup = this._popup ?? null;
    b.ariaExpanded = this._popup || this._expanded !== undefined ? String(Boolean(this._expanded)) : null;
    const n = this._count;
    b.replaceChildren(this._busy ? el("span", { className: "c-spin" }) : icon(this.opt("icon", "more"), 20),
      ...(n ? [el("span", { className: "count", text: n > 99 ? "99+" : String(n) })] : []));
  }
  focus(o) { this.button?.focus(o); }
}
prop(IconButton, "icon", "label", "size", "variant", "keys");
for (const name of ["disabled", "busy", "pressed", "count", "popup", "expanded"]) {
  Object.defineProperty(IconButton.prototype, name, {
    get() { return this[`_${name}`]; },
    set(v) { this[`_${name}`] = v; this.shows(); },
  });
}
customElements.define("c-iconbutton", IconButton);
