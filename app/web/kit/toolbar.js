import { FOCUSABLE, Kit, el, prop } from "./dom.js";
import { adopt } from "./style.js";

// A row of tools, one stop for Tab and arrow keys along it: `items` the
// controls, null for a line between two groups, "fill" for the space that
// pushes the rest to the end; `label` its name. Too narrow, it scrolls
adopt("toolbar", `
c-toolbar { display: flex; align-items: center; gap: 4px; min-width: 0; padding: 6px; overflow-x: auto; scrollbar-width: none; }
c-toolbar > * { flex: none; }
c-toolbar .line { width: 1px; height: 24px; margin: 0 6px; background: var(--line); }
c-toolbar .fill { flex: 1; }
`);

class Toolbar extends Kit {
  build() {
    this.role = "toolbar";
    this.ariaLabel = this.opt("label", "Tools");
    this.append(...(this._items ?? []).map((i) => (i === null ? el("span", { className: "line" }) : i === "fill" ? el("span", { className: "fill" }) : i)));
    if (this.keys) return;
    this.keys = true;
    // one stop, settled when the focus comes: its tools may have changed
    this.addEventListener("focusin", (e) => { for (const b of this.stops()) b.tabIndex = b === e.target ? 0 : -1; });
    this.addEventListener("keydown", (e) => {
      const by = { ArrowRight: 1, ArrowLeft: -1, Home: "first", End: "last" }[e.key];
      // these keys are a field's own
      if (by === undefined || e.target.matches("input, select, textarea")) return;
      const all = this.stops(), at = all.indexOf(e.target);
      if (at < 0) return;
      e.preventDefault();
      const to = by === "first" ? 0 : by === "last" ? all.length - 1 : (at + by + all.length) % all.length;
      all[to].focus();
    });
    queueMicrotask(() => { this.stops().forEach((b, i) => { b.tabIndex = i ? -1 : 0; }); });
  }
  // fields keep a Tab stop of their own, as arrows cannot leave them
  // (and one that is hidden is none, once the row is on the page)
  stops() {
    const all = [...this.querySelectorAll(`${FOCUSABLE}, button[tabindex="-1"]:not(:disabled)`)].filter((x) => !x.matches("input, select, textarea"));
    return this.offsetParent ? all.filter((x) => x.offsetParent) : all;
  }
}
prop(Toolbar, "items", "label");
customElements.define("c-toolbar", Toolbar);
