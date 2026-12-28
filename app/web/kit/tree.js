import { Kit, el, icon, link, prop } from "./dom.js";

// Things in folders, for a sidebar: each folder opens and closes in place.
// `items`: the top's entries [{ name, path, dir, kids, icon, mark, fixed }]:
//   `path` tells one from every other, `kids` are the entries in it, `dir` a
//   folder whose entries `load(path)` promises, `mark` a sign (an emoji) in
//   place of the icon, `fixed` one that is not dragged
// `open`: the paths shown open; a Set is the screen's own, kept up to date.
// `current`: the path shown. `label`: what the tree is of.
// `pick(entry)`: pressing a name goes there, a folder's too, and its arrow
//   opens it. Without it a file is a link, `href(path)`, and a folder opens
// `acts(entry)`: buttons at the row's end
// `drag`: rows are drawn with the mouse onto another, or onto what this selector
//   finds (a heading); `move(path, into, place)` is told of it: the path it was
//   let go on (none for a heading) and that element. Never into itself
// `paths`: every file path, or a promise of them, for "Go to file"; one with
// `more` set is not all yet, and is asked again
// `change(path, { name, mark })` shows another name or sign in its row.
// Up, Down, Home, End; Right opens and goes in, Left closes and goes out
const FAR = 5; // so many pixels are a drag and no press

// A press whose row is made anew before the release (an answer came) has no
// click from the browser: it is given to the same place of the new row
const PLACES = [".twist", ".name"];
function pressed(d) {
  const path = d.target.closest(".leaf")?.dataset.path, place = PLACES.find((c) => d.target.closest(c));
  if (d.button || d.pointerType !== "mouse" || path === undefined || !place) return;
  const done = () => { document.removeEventListener("pointerup", up, true); document.removeEventListener("pointercancel", done, true); };
  const up = (u) => {
    done();
    if (d.target.isConnected || Math.hypot(u.clientX - d.clientX, u.clientY - d.clientY) >= FAR) return;
    const now = document.elementFromPoint(u.clientX, u.clientY)?.closest(`c-tree ${place}`);
    if (now?.closest(".leaf").dataset.path === path) now.click();
  };
  document.addEventListener("pointerup", up, true);
  document.addEventListener("pointercancel", done, true);
}

class Tree extends Kit {
  build() {
    this.kids ??= new Map();
    this.opened ??= this._open instanceof Set ? this._open : new Set(this._open ?? []);
    this.list = el("div", { className: "rows", role: "tree", ariaLabel: this.opt("label", "Files"), onkeydown: (e) => this.key(e), onpointerdown: pressed });
    if (this._paths) {
      this.find ??= el("input", { type: "search", ariaLabel: "Go to file", placeholder: "Go to file", autocomplete: "off",
        oninput: () => this.draw() });
      this.append(el("label", { className: "find" }, icon("search", 14), this.find));
    }
    this.append(this.list);
    for (const p of this.opened) this.fetch(p);
    this.draw();
  }
  // the row with the keyboard, before the rows are made anew
  hold() { this.had ||= Boolean(this.list?.contains(document.activeElement)); }
  fetch(path) {
    if (this.kids.has(path) || !this._load) return;
    this.kids.set(path, null);
    this._load(path).then((entries) => { this.kids.set(path, entries); this.draw(); })
      .catch(() => { this.kids.delete(path); this.opened.delete(path); this.draw(); });
  }
  within(e) { return e.kids ?? this.kids.get(e.path) ?? []; }
  row(e, depth) {
    const { path } = e, on = path === this.opt("current"), folder = e.kids ? e.kids.length > 0 : Boolean(e.dir), open = folder && this.opened.has(path);
    const inner = [e.mark ? el("span", { className: "mark", text: e.mark, ariaHidden: "true" }) : icon(e.icon ?? (e.dir ? "folder" : "file"), 16), el("span", { className: "label", text: e.name, title: this._pick ? e.name : path })];
    const goes = !this._pick && !e.dir;
    const name = goes ? link(this._href ? this._href(path, false) : "#", { className: "name", tabIndex: -1 }, ...inner)
      : el("span", { className: "name", onclick: () => (this._pick ? this._pick(e) : this.toggle(path)) }, ...inner);
    const acts = this._acts?.(e);
    const r = el("div", { className: `leaf${e.dir ? " dir" : ""}${on ? " on" : ""}`, role: "treeitem", tabIndex: -1, ariaLabel: e.name, ariaLevel: String(depth + 1), dataset: { path }, onfocus: () => this.stand(path) },
      el("span", { className: "twist", hidden: !folder, ariaHidden: "true", onclick: () => this.toggle(path) }, icon("back", 14)), name,
      acts ? el("span", { className: "acts" }, acts) : null);
    if (folder) r.ariaExpanded = String(open);
    if (on) r.ariaCurrent = "page";
    r.style.setProperty("--depth", depth);
    if (this._drag) this.drags(r, e);
    return r;
  }
  // whether what is held can go in here: not where it is, nor into itself
  takes(from, path) {
    if (this.up.get(from)?.path === path) return false;
    for (let x = path; x !== undefined; x = this.up.get(x)?.path) if (x === from) return false;
    return true;
  }
  drags(r, e) {
    r.classList.add("takes");
    if (e.fixed) return;
    r.addEventListener("pointerdown", (d) => {
      if (d.button || d.pointerType !== "mouse") return;
      let over = null, far = false;
      const mark = (to) => { over?.classList.remove("over"); over = to; over?.classList.add("over"); };
      const move = (m) => {
        if (!far && Math.hypot(m.clientX - d.clientX, m.clientY - d.clientY) < FAR) return;
        far = true;
        r.classList.add("moved");
        const at = document.elementFromPoint(m.clientX, m.clientY)?.closest(`c-tree .takes, ${this._drag}`);
        mark(at && (at.dataset.path === undefined || this.takes(e.path, at.dataset.path)) ? at : null);
      };
      const end = () => {
        for (const [type, f] of on) document.removeEventListener(type, f, true);
        mark(null);
        r.classList.remove("moved");
      };
      const up = () => {
        const to = over;
        end();
        if (!far) return;
        // it was no press on the name: the click of this release goes nowhere, the next press's does
        const stop = (c) => { c.preventDefault(); c.stopPropagation(); off(); };
        const off = () => { document.removeEventListener("click", stop, true); document.removeEventListener("pointerdown", off, true); };
        document.addEventListener("click", stop, true);
        document.addEventListener("pointerdown", off, true);
        setTimeout(off);
        if (to) this._move?.(e.path, to.dataset.path, to);
      };
      const key = (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); end(); } };
      const on = [["pointermove", move], ["pointerup", up], ["pointercancel", end], ["keydown", key]];
      for (const [type, f] of on) document.addEventListener(type, f, true);
    });
  }
  toggle(path) {
    this.hold();
    if (this.opened.has(path)) this.opened.delete(path);
    else { this.opened.add(path); this.fetch(path); }
    this.draw();
  }
  change(path, now) {
    const find = (entries) => { for (const e of entries) { if (e.path === path) return e; const x = find(this.within(e)); if (x) return x; } return null; };
    const e = find(this._items ?? []);
    if (e) { Object.assign(e, now); this.draw(); }
  }
  // the one row Tab comes to
  stand(path) {
    const rows = [...this.list.children].filter((r) => r.dataset.path !== undefined);
    const to = rows.find((r) => r.dataset.path === path) ?? rows.find((r) => r.classList.contains("on")) ?? rows[0];
    for (const r of rows) r.tabIndex = r === to ? 0 : -1;
    this.at = to?.dataset.path;
    return to;
  }
  key(e) {
    const r = e.target;
    if (!r.classList.contains("leaf") || e.ctrlKey || e.metaKey || e.altKey) return;
    const rows = [...this.list.children], i = rows.indexOf(r), { path } = r.dataset, open = r.ariaExpanded;
    const go = (to) => to?.focus();
    const does = {
      ArrowDown: () => go(rows[i + 1]), ArrowUp: () => go(rows[i - 1]), Home: () => go(rows[0]), End: () => go(rows.at(-1)),
      ArrowRight: () => (open === "false" ? this.toggle(path) : open === "true" && Number(rows[i + 1]?.ariaLevel) > Number(r.ariaLevel) && go(rows[i + 1])),
      ArrowLeft: () => (open === "true" ? this.toggle(path) : go(rows.find((x) => x.dataset.path === this.up.get(path)?.path))),
      Enter: () => r.querySelector(".name").click(), " ": () => r.querySelector(".name").click(),
    }[e.key];
    if (!does) return;
    e.preventDefault();
    e.stopPropagation();
    does();
  }
  put(rows) {
    this.hold();
    this.list.replaceChildren(...rows);
    const to = this.stand(this.at);
    if (this.had) to?.focus({ preventScroll: true });
    this.had = false;
  }
  draw() {
    const q = this.find?.value.trim().toLowerCase();
    this.up = new Map(); // the folder each is in
    if (q) {
      Promise.resolve(this._paths ?? []).then((all) => {
        if (this.find.value.trim().toLowerCase() !== q) return;
        const hits = all.filter((p) => p.toLowerCase().includes(q)).slice(0, 200);
        this.put(hits.length ? hits.map((p) => this.row({ name: p, path: p, dir: false }, 0))
          : [el("span", { className: "none", text: all.more ? "More files are loading…" : "No file matches" })]);
        if (all.more) setTimeout(() => { if (this.isConnected && this.find.value.trim().toLowerCase() === q) this.draw(); }, 1000);
      });
      return;
    }
    const out = [];
    const walk = (entries, depth, parent) => {
      for (const e of entries) {
        if (parent) this.up.set(e.path, parent);
        out.push(this.row(e, depth));
        if (this.opened.has(e.path)) walk(this.within(e), depth + 1, e);
      }
    };
    walk(this._items ?? [], 0, null);
    this.put(out);
  }
}
prop(Tree, "items", "load", "open", "current", "label", "href", "pick", "acts", "drag", "move", "paths");
customElements.define("c-tree", Tree);
