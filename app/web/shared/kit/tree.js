import { Kit, el, icon, link, prop } from "./dom.js";

// A folder tree beside a file: folders open in place, files are links.
// `items`: the top's entries [{ name, path, dir }]; `load(path)`: a promise
// of a folder's entries; `open`: folder paths to show open; `current`: the
// path shown; `href(path, dir)`: a file's link; `paths`: every file path, or
// a promise of them, for "Go to file"
class Tree extends Kit {
  build() {
    this.role = "navigation";
    this.ariaLabel = "Files";
    this.kids ??= new Map();
    this.opened ??= new Set(this._open ?? []);
    this.find ??= el("input", { type: "search", ariaLabel: "Go to file", placeholder: "Go to file", autocomplete: "off",
      oninput: () => this.draw() });
    this.list = el("div", { className: "rows" });
    this.append(el("label", { className: "find" }, icon("search", 14), this.find), this.list);
    for (const p of this.opened) this.fetch(p);
    this.draw();
  }
  fetch(path) {
    if (this.kids.has(path) || !this._load) return;
    this.kids.set(path, null);
    this._load(path).then((entries) => { this.kids.set(path, entries); this.draw(); })
      .catch(() => { this.kids.delete(path); this.opened.delete(path); this.draw(); });
  }
  row(e, depth) {
    const on = e.path === this.opt("current");
    const inner = [icon(e.dir ? "folder" : "file", 16), el("span", { className: "label", text: e.name, title: e.path ?? e.name })];
    const r = e.dir
      ? el("button", { type: "button", className: "tr dir", ariaExpanded: String(this.opened.has(e.path)), onclick: () => this.toggle(e.path) }, ...inner)
      : link(this._href ? this._href(e.path, false) : "#", { className: "tr file" }, ...inner);
    if (on) { r.classList.add("on"); r.ariaCurrent = "page"; }
    r.style.setProperty("--depth", depth);
    return r;
  }
  toggle(path) {
    if (this.opened.has(path)) this.opened.delete(path);
    else { this.opened.add(path); this.fetch(path); }
    this.draw();
  }
  draw() {
    const q = this.find.value.trim().toLowerCase();
    if (q) {
      Promise.resolve(this._paths ?? []).then((all) => {
        if (this.find.value.trim().toLowerCase() !== q) return;
        const hits = all.filter((p) => p.toLowerCase().includes(q)).slice(0, 200);
        this.list.replaceChildren(...(hits.length ? hits.map((p) => this.row({ name: p, path: p, dir: false }, 0))
          : [el("span", { className: "none", text: "No file matches" })]));
      });
      return;
    }
    const out = [];
    const walk = (entries, depth) => {
      for (const e of entries ?? []) {
        out.push(this.row(e, depth));
        if (e.dir && this.opened.has(e.path)) walk(this.kids.get(e.path), depth + 1);
      }
    };
    walk(this._items, 0);
    this.list.replaceChildren(...out);
  }
}
prop(Tree, "items", "load", "open", "current", "href", "paths");
customElements.define("c-tree", Tree);
