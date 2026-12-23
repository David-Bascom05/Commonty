import { Kit, el, icon, prop } from "./dom.js";

// An app's left column. `back`: "Back to <app>" at the top (fires "back");
// `top`: an element there instead (an app's New button). `items`: [{ key,
// label, icon, dot, end, group, gap }]: a heading before the first of each
// `group`, `dot` a coloured square (a space's colour) in place of an icon,
// `end` a short word at the end (a size), `gap` room above. `active` is a
// key; picking one fires "change" (detail: its key). `foot`: elements at the
// bottom (a meter, a link). Arrow keys, Home and End move along the items.
// On a phone, `phone`: "list" (default), the items as rows that each open a
// page, or "strip", one scrolling row across the top
class SideBar extends Kit {
  build() {
    this.classList.toggle("strip", this.opt("phone", "list") === "strip");
    const active = this.opt("active");
    const parts = [];
    if (this.opt("back")) {
      parts.push(el("button", { type: "button", className: "back", onclick: () => this.dispatchEvent(new CustomEvent("back")) },
        icon("back", 18), el("span", { text: this.opt("back") })));
    } else if (this._top) parts.push(el("div", { className: "top" }, this._top));
    const list = el("div", { className: "sb-items", role: "tablist", ariaOrientation: "vertical", ariaLabel: this.opt("label", "Sections") });
    const items = [];
    let group = null;
    for (const t of this._items ?? []) {
      if (t.group && t.group !== group) list.append(el("span", { className: "group", text: t.group }));
      group = t.group ?? null;
      if (t.gap && !t.group) list.append(el("span", { className: "gap", ariaHidden: "true" }));
      const b = el("button", {
        type: "button", role: "tab", ariaSelected: String(t.key === active),
        tabIndex: t.key === active ? 0 : -1, dataset: { key: t.key },
        onclick: () => {
          this.active = t.key;
          this.dispatchEvent(new CustomEvent("change", { detail: t.key }));
        },
      }, t.dot ? el("span", { className: `dot ${t.dot}`, ariaHidden: "true" }) : t.icon ? icon(t.icon) : null,
      el("span", { className: "label", text: t.label, title: t.label }),
      t.end ? el("span", { className: "end", text: t.end }) : null,
      icon("back", 16));
      items.push(b);
      list.append(b);
    }
    if (items.length && !items.some((b) => b.tabIndex === 0)) items[0].tabIndex = 0;
    this.buttons = items;
    parts.push(list, el("span", { className: "fill" }));
    if (this._foot) parts.push(el("div", { className: "foot" }, ...[this._foot].flat()));
    this.append(...parts);
    if (this.keys) return;
    this.keys = true;
    this.addEventListener("keydown", (e) => {
      const at = this.buttons.indexOf(document.activeElement);
      if (at < 0) return;
      const n = this.buttons.length;
      const to = { ArrowDown: at + 1, ArrowUp: at - 1, Home: 0, End: n - 1 }[e.key];
      if (to === undefined) return;
      e.preventDefault();
      const next = this.buttons[(to + n) % n];
      for (const b of this.buttons) b.tabIndex = b === next ? 0 : -1;
      next.focus();
    });
  }
  // the picked item's button, focused again after the page is drawn anew
  focusActive() {
    this.querySelector('.sb-items [aria-selected="true"]')?.focus();
  }
}
prop(SideBar, "items", "active", "label", "back", "top", "foot", "phone");
customElements.define("c-sidebar", SideBar);
