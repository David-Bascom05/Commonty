import { FOCUSABLE, Kit, el, prop } from "./dom.js";
import { lay } from "./lines.js";
import { adopt } from "./style.js";

// The one long list: only what is near the window exists, however many there
// are. `items` or `groups` [{ title, items }]; `draw(item, i)` makes one's
// insides; `row` a line's height. A grid: `min` the narrowest a thing may
// be, `gap`, and `ratio` for a height that follows the width (width × ratio +
// `row`). It scrolls with whatever it is in. One stop for Tab; the arrows,
// Page keys, Home and End move the focus, wherever that is. `key(item)`: the
// same thing in a list read again, which keeps the focus and, when it is the
// very same object, its elements. `show(i)` scrolls to one, `redraw(item)`
adopt("list", `
c-list { display: block; position: relative; width: 100%; }
c-list > .c-at { position: absolute; left: 0; top: 0; }
c-list > .c-head { position: absolute; left: 0; right: 0; top: 0; display: flex; align-items: center; font: 700 var(--t-md) var(--sans); color: var(--ink); }
c-list.lines > .c-at { right: 0; }
c-list.lines > .c-at > button, c-list.lines > .c-at > a { width: 100%; height: 100%; }
`);

const SPARE = 400; // px drawn past the window's edges

class List extends Kit {
  build() {
    this.role = this.getAttribute("role") ?? "list";
    this.ariaLabel = this.opt("label", "") || null;
    this.nodes = new Map();
    this.heads = new Map();
    this.active ??= 0;
    this.scroller = this.finds();
    const on = this.scroller === document.scrollingElement ? window : this.scroller;
    on.addEventListener("scroll", this.moved = () => this.soon(), { passive: true });
    this.off = () => on.removeEventListener("scroll", this.moved);
    // sizes are told, not asked for: the width once as it is first shown
    this.sizes ??= new ResizeObserver((all) => {
      let anew = false;
      for (const s of all) if (s.target === this && Math.abs(s.contentRect.width - this.wide) > 0.5) { this.wide = s.contentRect.width; anew = true; }
      this.soon(anew);
    });
    this.sizes.observe(this);
    if (this.scroller !== document.scrollingElement) this.sizes.observe(this.scroller);
    if (!this.keys) { this.keys = true; this.addEventListener("keydown", (e) => this.key_(e)); this.addEventListener("focusin", (e) => this.focused(e)); }
    this.wide = this.clientWidth;
    this.lays();
    this.fill();
  }
  connectedCallback() {
    if (this.built) { this.built = false; this.replaceChildren(); }
    super.connectedCallback();
  }
  disconnectedCallback() { this.off?.(); this.sizes?.disconnect(); cancelAnimationFrame(this.frame); this.frame = 0; }
  finds() {
    for (let up = this.parentElement; up && up !== document.body; up = up.parentElement) if (/auto|scroll/u.test(getComputedStyle(up).overflowY)) return up;
    return document.scrollingElement;
  }
  lays() {
    const groups = this._groups ?? [{ items: this._items ?? [] }];
    this.all = this._groups ? groups.flatMap((g) => g.items) : groups[0].items;
    const min = Number(this._min ?? 0), gap = Number(this._gap ?? 0);
    this.cols = min ? Math.max(1, Math.floor((this.wide + gap) / (min + gap))) : 1;
    this.each = (this.wide - gap * (this.cols - 1)) / this.cols;
    this.high = Number(this._row ?? 48) + (this._ratio ? Math.round(this.each * this._ratio) : 0);
    this.lines = lay({ counts: groups.map((g) => g.items.length), cols: this.cols, row: this.high, gap, head: this._groups ? 48 : 0 });
    this.classList.toggle("lines", !min);
    this.style.height = `${this.lines.height}px`;
  }
  // one draw a frame, however many scroll events came in it
  soon(anew = false) {
    this.anew ||= anew;
    this.frame ||= requestAnimationFrame(() => {
      this.frame = 0;
      if (this.anew) { this.anew = false; this.lays(); this.putAll(); }
      this.fill();
    });
  }
  put(node, i) {
    const { y, col } = this.lines.at(i);
    node.style.transform = `translate(${col * (this.each + Number(this._gap ?? 0))}px, ${y}px)`;
    node.style.height = `${this.high}px`;
    if (this._min) node.style.width = `${this.each}px`;
  }
  putAll() {
    for (const [i, n] of this.nodes) this.put(n, i);
    for (const h of this.heads.values()) h.remove();
    this.heads.clear();
  }
  make(i) {
    const n = el("div", { className: "c-at", role: this.role === "rowgroup" ? "row" : "listitem" }, this._draw(this.all[i], i));
    n.item = this.all[i];
    return n;
  }
  numbers(n, i) {
    if (this.role === "rowgroup") n.ariaRowIndex = String(i + 2);
    else { n.ariaPosInSet = String(i + 1); n.ariaSetSize = String(this.all.length); }
    const f = n.querySelector(FOCUSABLE) ?? n.querySelector("[tabindex='-1']");
    if (f) f.tabIndex = i === this.active ? 0 : -1;
  }
  // the two places are read before anything is written
  fill() {
    if (!this.built || !this._draw) return;
    const top = this.scroller === document.scrollingElement ? 0 : this.scroller.getBoundingClientRect().top;
    const from0 = top - this.getBoundingClientRect().top, h = this.scroller.clientHeight;
    const { from, to, gFrom, gTo } = this.lines.between(from0 - SPARE, from0 + h + SPARE);
    this.first = from;
    this.page = Math.max(1, Math.floor(h / (this.high + Number(this._gap ?? 0))) - 1) * this.cols;
    // the one that has the focus stays, wherever it is scrolled to, and the
    // one Tab comes to is always there
    const keep = this.all.length ? Math.min(this.active, this.all.length - 1) : -1;
    this.active = Math.max(0, keep);
    const want = (i) => (i >= from && i < to) || i === keep;
    for (const [i, n] of this.nodes) if (!want(i)) { n.remove(); this.nodes.delete(i); }
    const order = [];
    if (keep >= 0 && keep < from) order.push(keep);
    for (let i = from; i < to; i++) order.push(i);
    if (keep >= to) order.push(keep);
    let before = null;
    for (const i of order) {
      let n = this.nodes.get(i);
      if (!n) { n = this.make(i); this.nodes.set(i, n); this.put(n, i); }
      const next = before ? before.nextSibling : this.firstChild;
      if (next !== n) this.insertBefore(n, next);
      if (n.no !== i || n.of !== this.all.length) { n.no = i; n.of = this.all.length; this.numbers(n, i); }
      before = n;
    }
    if (!this._groups) return;
    for (const [g, x] of this.heads) if (g < gFrom || g >= gTo) { x.remove(); this.heads.delete(g); }
    for (let g = gFrom; g < gTo; g++) {
      if (this.heads.has(g) || !this._groups[g]) continue;
      const x = el("div", { className: "c-head", role: "heading", ariaLevel: "2", text: this._groups[g].title });
      x.style.cssText = `height: 48px; transform: translateY(${this.lines.groups[g].y}px)`;
      this.heads.set(g, x);
      this.append(x);
    }
  }
  // other things to show: what is the same object keeps its elements
  takes() {
    if (!this.built) return;
    const id = this._key ?? ((x) => x), held = this.contains(document.activeElement);
    const was = this.all[this.active] === undefined ? undefined : id(this.all[this.active]);
    const old = new Map([...this.nodes.values()].map((n) => [n.item, n]));
    this.lays();
    const at = was === undefined ? -1 : this.all.findIndex((x) => id(x) === was);
    this.active = at >= 0 ? at : Math.min(this.active, Math.max(0, this.all.length - 1));
    const now = new Map();
    this.all.forEach((x, i) => { const n = old.get(x); if (n) { now.set(i, n); old.delete(x); this.put(n, i); } });
    for (const n of old.values()) n.remove();
    this.nodes = now;
    this.putAll();
    this.fill();
    if (held && !this.contains(document.activeElement)) this.focusOn(this.active);
  }
  redraw(item) {
    const i = this.all.indexOf(item), n = this.nodes.get(i);
    if (!n) return;
    const held = n.contains(document.activeElement);
    n.replaceChildren(this._draw(item, i));
    this.numbers(n, i);
    if (held) this.focusOn(i);
  }
  main(i) { const n = this.nodes.get(i); return n?.querySelector(FOCUSABLE) ?? n?.querySelector("[tabindex='-1']"); }
  focused(e) {
    const n = e.target.closest(".c-at");
    if (!n || n.no === this.active) return;
    const was = this.active;
    this.active = n.no;
    for (const i of [was, this.active]) if (this.nodes.has(i)) this.numbers(this.nodes.get(i), i);
  }
  show(i) {
    const { y } = this.lines.at(i), s = this.scroller;
    const top = s === document.scrollingElement ? 0 : s.getBoundingClientRect().top;
    const at = this.getBoundingClientRect().top - top + y;
    if (at < 0) s.scrollTop += at - 8;
    else if (at + this.high > s.clientHeight) s.scrollTop += at + this.high - s.clientHeight + 8;
    this.fill();
  }
  focusOn(i) {
    if (!this.all.length) return;
    this.show(i);
    this.main(i)?.focus({ preventScroll: true });
  }
  key_(e) {
    const n = e.target.closest(".c-at");
    if (!n || e.altKey || e.ctrlKey || e.metaKey || e.target !== this.main(n.no)) return;
    const { cols } = this, i = n.no;
    const to = { ArrowDown: i + cols, ArrowUp: i - cols, PageDown: i + this.page, PageUp: i - this.page, Home: 0, End: this.all.length - 1,
      ...(this._min ? { ArrowRight: i + 1, ArrowLeft: i - 1 } : {}) }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    const there = Math.max(0, Math.min(this.all.length - 1, to));
    if (there !== i) this.focusOn(there);
  }
}
prop(List, "label", "row", "min", "gap", "ratio", "draw");
for (const name of ["items", "groups"]) Object.defineProperty(List.prototype, name, { get() { return this[`_${name}`]; }, set(v) { this[`_${name}`] = v; this.takes(); } });
Object.defineProperty(List.prototype, "key", { get() { return this._key; }, set(v) { this._key = v; } });
customElements.define("c-list", List);
