import { Kit, el, icon, prop } from "./dom.js";

// a column of sections: [{ key, label, icon, note?, count?, monty? }] (`note`: small, after the label; `count`: how many are in it, said at the end; `monty`: the control id Monty may point at, `apart`: after a line); `active` is a key; picking one
// fires "change". Arrow keys, Home and End move along it, Enter or Space picks
class SideNav extends Kit {
  build() {
    this.role = "tablist";
    this.ariaOrientation = "vertical";
    this.ariaLabel = this.opt("label", "Sections");
    const items = (this._tabs ?? []).map((t) => el("button", {
      type: "button", role: "tab", ariaSelected: String(t.key === this._active), ariaLabel: t.note ? `${t.label}, ${t.note}` : null,
      className: t.apart ? "apart" : "",
      tabIndex: t.key === this._active ? 0 : -1, dataset: { key: t.key, ...(t.monty ? { monty: t.monty } : {}) },
      onclick: () => {
        this.active = t.key;
        this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
      },
    }, ...[t.icon ? icon(t.icon) : null, el("span", { className: "label", text: t.label, title: t.label }), t.note ? el("span", { className: "note", text: t.note }) : null, t.count !== undefined ? el("span", { className: "count", text: String(t.count), ariaLabel: `${t.count}` }) : null, icon("back", 16)].filter(Boolean)));
    if (items.length && !items.some((b) => b.tabIndex === 0)) items[0].tabIndex = 0;
    this.items = items;
    this.append(...items);
    if (this.keys) return;
    this.keys = true;
    this.addEventListener("keydown", (e) => {
      const { items } = this;
      const at = items.indexOf(document.activeElement);
      if (at < 0) return;
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: items.length - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      const next = items[(to + items.length) % items.length];
      for (const b of items) b.tabIndex = b === next ? 0 : -1;
      next.focus();
    });
  }
  // the picked section's button, focused again after the page is drawn anew
  focusActive(how) {
    this.querySelector('[aria-selected="true"]')?.focus(how);
  }
}
prop(SideNav, "tabs", "active", "label");
customElements.define("c-sidenav", SideNav);
