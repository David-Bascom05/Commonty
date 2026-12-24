import { Kit, el, icon, prop } from "./dom.js";
import { adopt } from "./style.js";
import "./list.js";

// Rows and columns, as many rows as there are (list.js draws those in sight).
// `columns` [{ key, label, width ("1fr", "140px"), align "end", wide: true to
// leave it out where it is narrow, sort: true, cell(item) -> text or an
// element }]; `items`; `sort` { key, down }; `chosen(item)` true for a picked
// row; `row` its height; `label`. Fires "pick" (detail: the item) for a row
// pressed, when `picks` is set, and "sort" (detail: { key, down }): the app
// sorts, as it knows what it holds
adopt("table", `
c-table { display: block; width: 100%; font-size: var(--t); }
c-table .head, c-table .c-at { display: grid; grid-template-columns: var(--cols); gap: 16px; align-items: center; padding: 0 20px; }
c-table .head { min-height: 42px; border-bottom: 1px solid var(--line); font-size: var(--t-sm); font-weight: 600; color: var(--ink-2); }
c-table .head button { display: inline-flex; align-items: center; gap: 4px; min-height: 32px; padding: 0; border: 0; background: none; color: inherit; font: inherit; cursor: pointer; }
c-table .head button:hover { color: var(--ink); }
c-table .head .icon { width: 12px; height: 12px; } c-table .head .up .icon { transform: rotate(180deg); }
c-table .cell { min-width: 0; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-table .end { text-align: right; font-variant-numeric: tabular-nums; }
c-table .c-at + .c-at { border-top: 1px solid var(--line-soft); }
c-table.picks .c-at { cursor: pointer; } c-table.picks .c-at:hover { background: var(--panel); }
c-table .c-at.on { background: var(--picked); }
c-table .pick { display: block; width: 100%; padding: 0; border: 0; background: none; color: inherit; font: inherit; font-weight: 500; text-align: left; cursor: pointer; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
c-table .pick::after { content: ""; position: absolute; inset: 0; }
c-table .pick:focus-visible { outline: 0; } c-table .pick:focus-visible::after { outline: 2px solid var(--focus); outline-offset: -2px; border-radius: var(--r-sm); }
c-table .cell button:not(.pick), c-table .cell a { position: relative; z-index: 1; }
@media (max-width: 720px) { c-table .wide { display: none; } c-table .head, c-table .c-at { grid-template-columns: var(--cols-narrow); padding: 0 16px; gap: 12px; } }
@media (forced-colors: active) { c-table .c-at.on { outline: 2px solid Highlight; outline-offset: -2px; } }
`);

class Table extends Kit {
  build() {
    const cols = this._columns ?? [], picks = Boolean(this.opt("picks", false));
    this.role = "table";
    this.ariaLabel = this.opt("label", "") || null;
    this.ariaRowCount = String((this._items?.length ?? 0) + 1);
    this.classList.toggle("picks", picks);
    const width = (c) => (c.width && c.width !== "1fr" ? c.width : "minmax(0, 1fr)");
    this.style.setProperty("--cols", cols.map(width).join(" "));
    this.style.setProperty("--cols-narrow", cols.filter((c) => !c.wide).map(width).join(" "));
    const cls = (c) => `${c.wide ? " wide" : ""}${c.align === "end" ? " end" : ""}`;
    this.head = el("div", { className: "head", role: "row" }, cols.map((c) => {
      const on = this._sort?.key === c.key, down = Boolean(on && this._sort.down);
      const h = el("span", { role: "columnheader", className: cls(c).trim() }, c.sort
        ? el("button", { type: "button", className: on && !down ? "up" : "", onclick: () => this.sorts(c.key, on ? !down : false) }, c.label, on ? icon("down") : null) : c.label);
      if (c.sort) h.ariaSort = on ? (down ? "descending" : "ascending") : "none";
      return h;
    }));
    this.list = el("c-list", { row: this.opt("row", 52), key: this._key, draw: (item) => {
      const cells = cols.map((c, i) => {
        const inner = c.cell ? c.cell(item) : String(item[c.key] ?? "");
        return el("span", { role: "cell", className: `cell${cls(c)}` }, i === 0 && picks
          ? el("button", { type: "button", className: "pick", onclick: () => this.dispatchEvent(new CustomEvent("pick", { detail: item })) }, inner) : inner);
      });
      const f = document.createDocumentFragment();
      f.append(...cells);
      if (this._chosen) queueMicrotask(() => this.marks(item, cells[0].parentElement));
      return f;
    } });
    this.list.setAttribute("role", "rowgroup");
    this.list.items = this._items ?? [];
    this.append(el("div", { role: "rowgroup" }, this.head), this.list);
  }
  sorts(key, down) {
    this.dispatchEvent(new CustomEvent("sort", { detail: { key, down } }));
    [...this.head.children][this._columns.findIndex((c) => c.key === key)]?.querySelector("button")?.focus();
  }
  marks(item, row) {
    if (!row) return;
    const on = Boolean(this._chosen(item));
    row.classList.toggle("on", on);
    row.ariaSelected = String(on);
  }
  // what is chosen changed: only the rows in sight are marked again
  rechoose() { for (const n of this.list?.nodes?.values() ?? []) this.marks(n.item, n); }
  get items() { return this._items; }
  set items(v) { this._items = v; if (this.list) { this.ariaRowCount = String(v.length + 1); this.list.items = v; } }
  get key() { return this._key; }
  set key(v) { this._key = v; if (this.list) this.list.key = v; }
}
prop(Table, "columns", "sort", "label", "row", "chosen", "picks");
customElements.define("c-table", Table);
