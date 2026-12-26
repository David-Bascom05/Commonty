import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";

// An app's left column. `back`: "Back to <app>" at the top (fires "back");
// `top`: an element there instead (an app's New button). `items`: [{ key,
// label, icon, dot, end, group, gap }]: a heading before the first of each
// `group`, `dot` a coloured square (a space's colour) in place of an icon,
// `end` a short word at the end (a size), `gap` room above. `active` is a
// key; picking one fires "change" (detail: its key). `foot`: elements at the
// bottom (a meter, a link). Arrow keys, Home and End move along the items.
// On a phone, `phone`: "list" (default), the items as rows that each open a
// page, or "strip", one scrolling row across the top
adopt("sidebar", `
c-sidebar { width: 280px; flex-shrink: 0; display: flex; flex-direction: column; gap: 2px; padding: 16px 12px; background: var(--paper); border-right: 1px solid var(--line); overflow-y: auto; }
c-sidebar .top { display: flex; flex-direction: column; margin-bottom: 12px; }
c-sidebar .back { display: flex; align-items: center; gap: 8px; height: 40px; padding: 0 12px; margin-bottom: 10px; border: 1px solid var(--line); border-radius: var(--r-sm); background: var(--paper); font: 700 var(--t-sm) var(--sans); color: var(--accent); cursor: pointer; text-align: left; flex-shrink: 0; }
c-sidebar .back:hover { background: var(--panel); }
c-sidebar .back span { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-sidebar .sb-items { display: flex; flex-direction: column; gap: 2px; }
c-sidebar .sb-items button { display: flex; align-items: center; gap: 12px; min-height: 40px; padding: 0 12px; border: 0; border-radius: var(--r-sm); background: none; font: 500 var(--t) var(--sans); color: var(--ink-3); text-align: left; cursor: pointer; }
c-sidebar .sb-items button:hover { background: var(--panel); color: var(--ink); }
c-sidebar .sb-items button[aria-selected="true"] { background: var(--picked); color: var(--head); font-weight: 600; box-shadow: inset 3px 0 0 var(--accent); }
c-sidebar .sb-items button .icon { color: var(--ink-4); }
c-sidebar .sb-items button[aria-selected="true"] .icon { color: var(--accent); }
c-sidebar .sb-items .i-back { display: none; transform: rotate(180deg); }
c-sidebar .label { flex: 1; min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-sidebar .end { font: 500 var(--t-xs) var(--mono); color: var(--ink-4); white-space: nowrap; }
c-sidebar .group { padding: 14px 12px 6px; font: 700 var(--t-xs) var(--sans); color: var(--ink-3); }
c-sidebar .gap { height: 12px; }
c-sidebar .dot { width: 10px; height: 10px; margin: 0 4px; border-radius: 3px; flex-shrink: 0; background: var(--green); }
c-sidebar .dot.navy { background: var(--navy-2); } c-sidebar .dot.amber { background: var(--amber); }
c-sidebar .dot.teal { background: #1F6F73; } c-sidebar .dot.plum { background: #5B3A6B; }
c-sidebar .fill { flex: 1; min-height: 12px; }
c-sidebar .foot { display: flex; flex-direction: column; gap: 8px; }
@media (max-width: 720px) {
  c-sidebar { width: auto; padding: 16px; border-right: 0; background: none; }
  c-sidebar .sb-items { gap: 0; background: var(--paper); border: 1px solid var(--line); border-radius: var(--r-lg); overflow: hidden; }
  c-sidebar .sb-items button, c-sidebar .sb-items button[aria-selected="true"] { min-height: 56px; padding: 0 16px 0 20px; border-radius: 0; background: none; box-shadow: none; font: 600 var(--t) var(--sans); color: var(--ink); }
  c-sidebar .sb-items > * + * { border-top: 1px solid var(--line-soft); }
  c-sidebar .sb-items .group { padding: 12px 20px 6px; }
  c-sidebar .sb-items .gap { display: none; }
  c-sidebar .sb-items .i-back { display: inline-block; color: var(--ink-off); }
  c-sidebar .fill, c-sidebar .foot { display: none; }
  c-sidebar.strip { width: 100%; min-width: 0; flex-direction: row; align-items: center; gap: 8px; padding: 8px 16px; overflow-x: auto; background: var(--paper); border-bottom: 1px solid var(--line); }
  c-sidebar.strip .top { margin: 0; flex-shrink: 0; }
  c-sidebar.strip .sb-items { flex-direction: row; gap: 6px; background: none; border: 0; border-radius: 0; overflow: visible; }
  c-sidebar.strip .sb-items > * + * { border-top: 0; }
  c-sidebar.strip .sb-items button, c-sidebar.strip .sb-items button[aria-selected="true"] { min-height: 40px; padding: 0 12px; border-radius: 20px; border: 1px solid var(--line); font: 600 var(--t-sm) var(--sans); white-space: nowrap; flex-shrink: 0; }
  c-sidebar.strip .sb-items button[aria-selected="true"] { background: var(--picked); border-color: var(--head); color: var(--head); }
  c-sidebar.strip .label { overflow: visible; }
  c-sidebar.strip .group, c-sidebar.strip .sb-items .i-back { display: none; }
}
@media (forced-colors: active) { c-sidebar .sb-items button[aria-selected="true"] { outline: 2px solid Highlight; outline-offset: -2px; } }
`);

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
    // a strip is wider than a phone and moves sideways: the picked item is in view
    const strip = this.classList.contains("strip");
    if (strip) { this.dataset.sideways = ""; requestAnimationFrame(() => { const on = this.querySelector('.sb-items [aria-selected="true"]'); if (on && this.scrollWidth > this.clientWidth) this.scrollLeft += Math.max(0, on.getBoundingClientRect().right - this.getBoundingClientRect().right + 16); }); }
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
