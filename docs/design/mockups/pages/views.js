// A database's views: table, board, list, gallery, calendar and timeline, each with
// its own filter, sorting, grouping and shown columns. Only what is on the screen is drawn
"use strict";

// a long list drawn as far as it is seen
class Windowed {
  constructor(box, scroller, high, make) { Object.assign(this, { box, scroller, high, make, items: [], a: -1, b: -1 }); this.run = () => { if (!this.due) { this.due = true; requestAnimationFrame(() => { this.due = false; this.draw(); }); } }; scroller.addEventListener("scroll", this.run, { passive: true }); addEventListener("resize", this.run); }
  set(items) { this.items = items; this.tops = [0]; for (const it of items) this.tops.push(this.tops.at(-1) + this.high(it)); this.a = -1; this.draw(); }
  draw() {
    if (!this.box.isConnected && this.a >= 0) return;
    const n = this.items.length, total = this.tops[n], sr = this.scroller.getBoundingClientRect(), br = this.box.getBoundingClientRect();
    const top = this.box.isConnected ? sr.top - br.top : 0, h = sr.height || 900;
    const at = (y) => { let lo = 0, hi = n; while (lo < hi) { const m = (lo + hi) >> 1; if (this.tops[m + 1] <= y) lo = m + 1; else hi = m; } return lo; };
    const a = Math.max(0, at(top - 400)), b = Math.min(n, at(top + h + 400) + 1);
    if (a === this.a && b === this.b) return;
    this.a = a; this.b = b;
    this.box.replaceChildren(el("div", { style: { height: `${this.tops[a]}px` } }), ...this.items.slice(a, b).map((it, i) => this.make(it, a + i)), el("div", { style: { height: `${total - this.tops[b]}px` } }));
  }
  show(i) { const s = this.scroller, br = this.box.getBoundingClientRect(), sr = s.getBoundingClientRect(), y = br.top + this.tops[i], h = this.high(this.items[i]); if (y < sr.top + 90) s.scrollTop -= sr.top + 90 - y; else if (y + h > sr.bottom - 50) s.scrollTop += y + h - sr.bottom + 50; this.draw(); }
  leave() { this.scroller.removeEventListener("scroll", this.run); removeEventListener("resize", this.run); }
}
const PX = { day: 44, week: 20, month: 7, quarter: 2.6 };

class DbView {
  constructor(db, { inline, page, scroller, readonly, views } = {}) {
    Object.assign(this, { db, inline, page, scroller: scroller ?? document.documentElement, readonly, q: "", shut: new Set(), picked: new Set() });
    this.root = el("section", { className: `dbv${inline ? " inl" : " full"}`, ariaLabel: find(db.id).title || "Database" });
    this.curId = inline?.view;
    if (inline) this.root.addEventListener("keydown", (e) => { if (!e.target.closest(".pop")) e.stopPropagation(); if (mod(e) && ["z", "y"].includes(e.key.toLowerCase()) && !e.target.matches("input, .dbt")) { e.preventDefault(); (e.key.toLowerCase() === "y" || e.shiftKey ? redoLast : undoLast)(); } });
    this.watch = (d) => { if (d.has(`db:${db.id}`) || d.has("tree") && !this.root.contains(document.activeElement)) this.draw(); else if (d.has(db.id)) this.head(); };
    watchers.add(this.watch);
    this.draw();
    later(() => this.win?.draw());
  }
  leave() { watchers.delete(this.watch); this.win?.leave(); }
  get list() { const own = this.inline?.linked && this.inline.views; return own ? this.db.views.filter((v) => own.includes(v.id)) : this.db.views.filter((v) => !v.away); }
  get v() { return this.list.find((v) => v.id === this.curId) ?? this.list[0]; }
  get cols() { return viewCols(this.db, this.v); }
  setView(f) { if (this.readonly) return; const id = this.v.id; editDb(this.db, (d) => f(d.views.find((v) => v.id === id))); }
  go(id) { this.curId = id; const b = this.inline && this.page.blocks.find((x) => x.id === this.inline.id); if (b) b.view = id; this.picked.clear(); this.act = this.to = null; this.month = null; this.draw(true); }

  // ---- the title, the tabs and the tools ----
  draw(fresh) {
    const t0 = performance.now();
    const v = this.v;
    if (!v) return;
    if (!this.top) { this.top = el("div", { className: "dbhead" }); this.chips = el("div", { className: "chipbar" }); this.body = el("div", { className: "dbbody" }); this.root.append(this.top, this.chips, this.body); }
    if (fresh || this.kind !== v.type || this.vid !== v.id) { this.win?.leave(); this.win = null; this.body.replaceChildren(); this.parts = this.parts2 = null; this.kind = v.type; this.vid = v.id; }
    this.body.className = `dbbody v-${v.type}`;
    this.rows = computeRows(this.db, v, this.q);
    this.head(); this.drawChips();
    this[{ table: "table", board: "board", list: "listing", gallery: "gallery", calendar: "calendar", timeline: "timeline" }[v.type]](v);
    this.pickBar();
    DbView.last = performance.now() - t0;
  }
  head() {
    const n = find(this.db.id), v = this.v, ro = this.readonly;
    const typing = this.top.contains(document.activeElement) && document.activeElement.matches("input, .dbt");
    if (typing) return;
    const tabs = el("div", { className: "vtabs", role: "tablist" }, ...this.list.map((x) => el("button", { type: "button", role: "tab", ariaSelected: String(x.id === v.id), className: "vtab", dataset: { v: x.id }, onclick: (e) => { if (x.id !== v.id) this.go(x.id); else if (!ro) this.viewMenu(e.currentTarget); }, onpointerdown: (e) => (ro ? 0 : this.dragTab(e, x.id)) }, icon(VIEWS[x.type][1], 16), el("span", { text: x.name }))),
      ro ? null : btn("plus", "Add a view", (e) => this.newView(e.currentTarget)));
    const on = v.filter.of.length, so = v.sorts.length;
    const tools = el("div", { className: "vtools" },
      ro ? null : btn("filter", "Filter", (e) => { if (on) this.builder(e.currentTarget); else this.pickCol(e.currentTarget, (c) => this.addRule(c)); }, { className: `ib${on ? " on" : ""}` }),
      ro ? null : btn("sort", "Sort", (e) => { if (so) this.sortMenu(e.currentTarget); else this.pickCol(e.currentTarget, (c) => { this.setView((x) => { x.sorts.push({ col: c }); }); }); }, { className: `ib${so ? " on" : ""}` }),
      this.finding ? el("div", { className: "vfind" }, icon("search", 16), el("input", { type: "text", placeholder: "Find", ariaLabel: "Find in this view", value: this.q, oninput: (e) => { this.q = e.target.value; this.draw(); }, onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); this.q = ""; this.finding = false; e.target.blur(); this.draw(); } }, onblur: (e) => { if (!e.target.value) { this.finding = false; setTimeout(() => this.head(), 150); } } })) : btn("search", "Find", () => { this.finding = true; this.head(); this.top.querySelector(".vfind input").focus(); }),
      ro ? null : btn("sliders", "This view", (e) => this.viewMenu(e.currentTarget)),
      ro ? null : el("div", { className: "newb" }, el("button", { type: "button", className: "nb", text: "New", onclick: () => this.make({ top: true, open: true }) }), el("button", { type: "button", className: "nd", ariaLabel: "Templates", onclick: (e) => this.templates(e.currentTarget) }, icon("down", 12))));
    let title = null;
    if (this.inline) {
      const t = el("div", { className: "dbt", contentEditable: ro ? "false" : "plaintext-only", role: "textbox", ariaLabel: "Name of the database", spellcheck: false, dataset: { hint: "Untitled" }, text: n.title, onkeydown: (e) => { if (e.key === "Enter" || e.key === "Escape") { e.preventDefault(); t.blur(); } }, onblur: () => { const x = t.textContent.trim(); if (x !== n.title) setPage(n, { title: x }); } });
      title = el("div", { className: "dbname" }, this.inline.linked ? el("span", { className: "arrow", title: "A view of a database kept elsewhere" }, icon("relation", 14)) : null, n.icon ? el("button", { type: "button", className: "dico", disabled: ro, text: n.icon, ariaLabel: "Icon", onclick: (e) => emojiPicker(e.currentTarget, (g) => setPage(n, { icon: g }), { remove: () => setPage(n, { icon: "" }) }) }) : null, t, btn("expand", "Open as a page", () => openPage(n.id)));
    }
    this.top.replaceChildren(...[title, el("div", { className: "vbar" }, tabs, tools)].filter(Boolean));
    const on_ = tabs.querySelector("[aria-selected=true]"); if (on_) tabs.scrollLeft = Math.max(0, on_.offsetLeft - tabs.offsetLeft - 40);
  }
  dragTab(e, id) { let to = null; drag(e, { scroller: null, move: (m) => { const t = document.elementFromPoint(m.clientX, m.clientY)?.closest(".vtab"); $$(".vtab.over", this.top).forEach((x) => x.classList.remove("over")); if (t && this.top.contains(t)) { t.classList.add("over"); to = t.dataset.v; } }, end: () => { if (to && to !== id) editDb(this.db, (d) => { const l = d.views, a = l.findIndex((x) => x.id === id), z = l.findIndex((x) => x.id === to); l.splice(z, 0, l.splice(a, 1)[0]); }); } }); }
  pickCol(a, run, not = []) { menu(a, this.db.cols.filter((c) => !not.includes(c.id)).map((c) => ({ label: c.name, icon: TYPES[c.type][1], run: () => run(c.id) })), { find: "Which column?" }); }
  newView(a) {
    menu(a, Object.entries(VIEWS).map(([t, [l, i]]) => ({ label: l, icon: i, run: () => {
      const need = (type, make) => this.db.cols.find((c) => (type === "opt" ? c.type === "status" || c.type === "select" : c.type === type))?.id ?? make();
      const v = newView(t);
      editDb(this.db, (d) => {
        if (t === "board") v.group = need("opt", () => { const c = { id: uid(), name: "Status", type: "status", options: statusOptions() }; d.cols.push(c); return c.id; });
        if (t === "calendar" || t === "timeline") v.date = need("date", () => { const c = { id: uid(), name: "Date", type: "date" }; d.cols.push(c); return c.id; });
        d.views.push(v);
      });
      const b = this.inline?.linked && this.page.blocks.find((x) => x.id === this.inline.id);
      if (b) { b.views = [...b.views, v.id]; this.inline.views = b.views; }
      this.go(v.id);
    } })), { width: 200 });
  }
  viewMenu(a) {
    const v = this.v, set = (f) => this.setView(f), db = this.db, col = (id) => colOf(db, id)?.name ?? "None";
    const layouts = Object.entries(VIEWS).map(([t, [l, i]]) => ({ label: l, icon: i, check: v.type === t, run: () => set((x) => { if (x.name === VIEWS[x.type][0]) x.name = l; x.type = t; if (t === "board" && !db.cols.some((c) => c.id === x.group)) { x.group = db.cols.find((c) => c.options)?.id; if (!x.group) { const c = { id: uid(), name: "Status", type: "status", options: statusOptions() }; db.cols.push(c); x.group = c.id; } } if (["calendar", "timeline"].includes(t) && !colOf(db, x.date)) { x.date = db.cols.find((c) => c.type === "date")?.id; if (!x.date) { const c = { id: uid(), name: "Date", type: "date" }; db.cols.push(c); x.date = c.id; } } }) }));
    const groupable = db.cols.filter((c) => !["formula", "rollup", "title", "text", "files", "url", "email", "phone", "id"].includes(c.type));
    menu(a, [{ node: nameField(v.name, (t) => t && set((x) => { x.name = t; }), { ic: VIEWS[v.type][1] }) },
      { label: "Layout", icon: VIEWS[v.type][1], value: VIEWS[v.type][0], sub: layouts },
      { label: "Columns", icon: "eye", value: `${this.cols.length} shown`, find: "Find a column", width: 260, sub: () => [...db.cols.filter((c) => c.type !== "title").map((c) => ({ label: c.name, icon: TYPES[c.type][1], on: !this.v.hidden.includes(c.id), run: () => set((x) => { x.hidden = x.hidden.includes(c.id) ? x.hidden.filter((k) => k !== c.id) : [...x.hidden, c.id]; }) }))] },
      { label: "Filter", icon: "filter", value: v.filter.of.length ? String(v.filter.of.length) : "", run: () => (v.filter.of.length ? this.builder(a) : this.pickCol(a, (c) => this.addRule(c))) },
      { label: "Sort", icon: "sort", value: v.sorts.map((s) => col(s.col)).join(", "), run: () => (v.sorts.length ? this.sortMenu(a) : this.pickCol(a, (c) => set((x) => { x.sorts.push({ col: c }); }))) },
      ["table", "board", "list", "gallery"].includes(v.type) ? { label: "Group by", icon: "group", value: v.group ? col(v.group) : "", sub: [v.type === "board" ? null : { label: "Nothing", check: !v.group, run: () => set((x) => { x.group = null; }) }, ...groupable.map((c) => ({ label: c.name, icon: TYPES[c.type][1], check: v.group === c.id, run: () => set((x) => { x.group = c.id; }) }))] } : null,
      ["calendar", "timeline"].includes(v.type) ? { label: "By date", icon: "calendar", value: col(v.date), sub: db.cols.filter((c) => c.type === "date").map((c) => ({ label: c.name, check: v.date === c.id, run: () => set((x) => { x.date = c.id; }) })) } : null,
      ["gallery", "board"].includes(v.type) ? { label: "Picture on cards", icon: "image", value: { page: "Cover", none: "None" }[v.cover ?? (v.type === "gallery" ? "page" : "none")], sub: [["page", "Cover of the page"], ["none", "None"]].map(([k, l]) => ({ label: l, check: (v.cover ?? (v.type === "gallery" ? "page" : "none")) === k, run: () => set((x) => { x.cover = k; }) })) } : null,
      v.type === "gallery" ? { label: "Card size", icon: "gallery", value: { s: "Small", m: "Medium", l: "Large" }[v.size ?? "m"], sub: [["s", "Small"], ["m", "Medium"], ["l", "Large"]].map(([k, l]) => ({ label: l, check: (v.size ?? "m") === k, run: () => set((x) => { x.size = k; }) })) } : null,
      { line: true }, { label: "Duplicate this view", icon: "copy", run: () => { const n = { ...structuredClone(v), id: uid(), name: `${v.name} (copy)` }; editDb(db, (d) => d.views.splice(d.views.findIndex((x) => x.id === v.id) + 1, 0, n)); if (this.inline?.linked) { const b = this.page.blocks.find((x) => x.id === this.inline.id); b.views = [...b.views, n.id]; this.inline.views = b.views; } this.go(n.id); } },
      this.list.length > 1 ? { label: "Delete this view", icon: "trash", danger: true, run: () => { const next = this.list.find((x) => x.id !== v.id).id; editDb(db, (d) => { d.views = d.views.filter((x) => x.id !== v.id); }); this.go(next); toast(`"${v.name}" is gone, the rows are not`, "Undo", undoLast); } } : null], { width: 260, side: a.closest(".vtools") ? "end" : "below" });
  }

  // ---- filters and sorting ----
  addRule(col) {
    const c = colOf(this.db, col), op = opsFor(c)[0];
    this.setView((v) => { v.filter.of.push({ col, op, val: c.type === "check" ? "yes" : ["select", "status", "multi", "person", "relation"].includes(c.type) ? [] : "" }); });
    drawChanged();
    later(() => $$(".fchip", this.chips).at(-1)?.click());
  }
  sayRule(f) {
    if (f.of) return `${f.of.length} rules`;
    const c = colOf(this.db, f.col); if (!c) return "?";
    if (f.op.includes("empty")) return `${c.name} ${f.op}`;
    const name = (x) => optOf(c, x)?.name ?? PEOPLE[x]?.name ?? find(x)?.title ?? x;
    const v = [f.val].flat().filter((x) => x !== "").map(name).join(", ");
    const day = /^\d{4}-/.test(f.val) ? sayDay(f.val) : v;
    return v ? `${c.name}${["is", "contains", "is within"].includes(f.op) ? ": " : ` ${f.op.replace("is not", "not")} `}${day}` : c.name;
  }
  drawChips() {
    const v = this.v, ro = this.readonly;
    const s = v.sorts.map((x) => colOf(this.db, x.col)?.name).filter(Boolean);
    const out = [s.length ? el("button", { type: "button", className: "fch on", disabled: ro, onclick: (e) => this.sortMenu(e.currentTarget) }, icon("sort", 14), s.length > 1 ? `${s.length} sorts` : `${s[0]} ${v.sorts[0].desc ? "↓" : "↑"}`) : null, s.length && v.filter.of.length ? el("i", { className: "vr" }) : null,
      ...v.filter.of.map((f, i) => el("button", { type: "button", className: `fch fchip${!f.of && !ruleReady(f) ? "" : " on"}`, disabled: ro, onclick: (e) => (f.of ? this.builder(e.currentTarget) : this.ruleMenu(() => this.chips.querySelectorAll(".fchip")[i]?.getBoundingClientRect() ?? this.chips.getBoundingClientRect(), i)) }, icon(f.of ? "filter" : TYPES[colOf(this.db, f.col)?.type ?? "text"][1], 14), this.sayRule(f), icon("down", 12))),
      v.filter.of.length && !ro ? el("button", { type: "button", className: "fch plain", onclick: (e) => this.pickCol(e.currentTarget, (c) => this.addRule(c)) }, icon("plus", 14), "Filter") : null].filter(Boolean);
    this.chips.replaceChildren(...out); this.chips.hidden = !out.length;
  }
  // one rule: how to compare, and with what, in one small menu
  ruleMenu(a, i) {
    const get = () => this.v.filter.of[i], c = colOf(this.db, get().col);
    const foot = el("div", { className: "rfoot" }, el("button", { type: "button", className: "tbtn", text: "And / or", onclick: () => { closePops(); this.builder(typeof a === "function" ? a : a); } }), btn("trash", "Remove", () => { closePops(); this.setView((v) => v.filter.of.splice(i, 1)); }));
    const head = el("div", { className: "rhead" }, el("b", { text: c.name }), el("button", { type: "button", className: "tbtn", onclick: (e) => menu(e.currentTarget, opsFor(c).map((o) => ({ label: o, check: get().op === o, run: () => { this.setView((v) => { v.filter.of[i].op = o; }); later(() => this.ruleMenu(a, i)); } })), { over: pops.length, width: 170 }) }, get().op, icon("down", 12)));
    const put = (val) => this.setView((v) => { v.filter.of[i].val = val; });
    this.valueMenu(a, c, get, put, { head, foot, over: 0 });
  }
  valueMenu(a, c, get, put, { head, foot, over } = {}) {
    const none = get().op.includes("empty"), pre = head ? [{ node: head }] : [];
    if (none) { menu(a, pre, { foot, width: 260, over }); return; }
    if (c.type === "check") { menu(a, () => [...pre, ...[["yes", "Checked"], ["no", "Not checked"]].map(([k, l]) => ({ label: l, check: get().val === k, stay: true, run: () => put(k) }))], { foot, width: 240, over }); return; }
    if (["select", "status", "multi", "person", "relation", "by"].includes(c.type)) {
      const all = c.options ? c.options.map((o) => ({ id: o.id, label: o.name, chip: o.color })) : c.type === "relation" ? rowsOf(dbs.get(c.target)).map((r) => ({ id: r, label: find(r).title || "Untitled", icon: "file" })) : Object.entries(PEOPLE).map(([id, p]) => ({ id, label: p.name, icon: "person" }));
      menu(a, () => [...pre, ...all.map((o) => ({ ...o, id: undefined, on: undefined, check: [get().val].flat().includes(o.id), stay: true, run: () => { const v = [get().val].flat().filter(Boolean); put(v.includes(o.id) ? v.filter((x) => x !== o.id) : [...v, o.id]); } }))].map((x) => { delete x.on; return x; }), { foot, width: 260, over }); return;
    }
    if (["date", "created", "edited"].includes(c.type)) {
      const w = get().op === "is within";
      menu(a, () => [...pre, ...(w ? Object.keys(WITHIN).map((k) => ({ label: k, check: get().val === k, stay: true, run: () => put(k) })) : [{ label: "Today", check: get().val === "today", stay: true, run: () => put("today") }, { label: /^\d{4}/.test(get().val) ? sayDay(get().val, { near: false }) : "A day", icon: "calendar", check: /^\d{4}/.test(get().val), stay: true, run: (r) => dayPicker(r, { a: /^\d{4}/.test(get().val) ? get().val : undefined }, (v) => put(v?.a ?? ""), { over: pops.length }) }])], { foot, width: 260, over }); return;
    }
    const f = el("input", { type: "text", className: "mfind", value: get().val, placeholder: "Value", ariaLabel: "Value", dataset: { first: "1" }, inputMode: c.type === "number" ? "decimal" : "text", onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); closePops(over ?? 0); } } });
    let t = 0; f.addEventListener("input", () => { clearTimeout(t); t = setTimeout(() => put(f.value.trim()), 120); });
    menu(a, [...pre, { node: f }], { foot, width: 260, over });
  }
  // all rules, with groups in groups
  builder(a) {
    const box = el("div", { className: "fbuild" });
    const at = (v, path) => path.reduce((f, i) => f.of[i], v.filter);
    const set = (f) => { this.setView(f); drawChanged(); draw(); };
    const part = (g, path) => el("div", { className: `fgroup d${path.length}` }, ...g.of.map((f, i) => {
      const p = [...path, i], join_ = i === 0 ? el("span", { className: "fjoin", text: "Where" }) : i === 1 ? el("button", { type: "button", className: "fjoin tbtn", onclick: () => set((v) => { const x = at(v, path); x.op = x.op === "or" ? "and" : "or"; }) }, g.op, icon("turn", 12)) : el("span", { className: "fjoin", text: g.op });
      const rm = btn("x", "Remove", () => set((v) => at(v, path).of.splice(i, 1)));
      if (f.of) return el("div", { className: "frow grp" }, join_, part(f, p), rm);
      const c = colOf(this.db, f.col);
      const say = () => { const s = this.sayRule({ ...f, op: "is" }); return s.includes(": ") ? s.slice(s.indexOf(": ") + 2) : "Value"; };
      return el("div", { className: "frow" }, join_, el("button", { type: "button", className: "fcell", onclick: (e) => menu(e.currentTarget, this.db.cols.map((k) => ({ label: k.name, icon: TYPES[k.type][1], run: () => set((v) => Object.assign(at(v, p), { col: k.id, op: opsFor(k)[0], val: k.type === "check" ? "yes" : k.options || ["person", "relation"].includes(k.type) ? [] : "" })) })), { over: pops.length, find: "Which column?" }) }, icon(TYPES[c.type][1], 14), c.name),
        el("button", { type: "button", className: "fcell", text: f.op, onclick: (e) => menu(e.currentTarget, opsFor(c).map((o) => ({ label: o, check: o === f.op, run: () => set((v) => { at(v, p).op = o; }) })), { over: pops.length, width: 170 }) }),
        f.op.includes("empty") ? null : el("button", { type: "button", className: `fcell val${ruleReady(f) ? "" : " none"}`, text: c.type === "check" ? (f.val === "yes" ? "Checked" : "Not checked") : say(), onclick: (e) => { const r = e.currentTarget.getBoundingClientRect(); this.valueMenu(r, c, () => at(this.v, p), (val) => set((v) => { at(v, p).val = val; }), { over: pops.length }); } }), rm);
    }), el("div", { className: "fadd" }, el("button", { type: "button", className: "tbtn", onclick: () => set((v) => at(v, path).of.push({ col: "name", op: "contains", val: "" })) }, icon("plus", 14), "Rule"), path.length < 2 ? el("button", { type: "button", className: "tbtn", onclick: () => set((v) => at(v, path).of.push({ op: "or", of: [{ col: "name", op: "contains", val: "" }] })) }, icon("plus", 14), "Group") : null, !path.length && g.of.length ? el("button", { type: "button", className: "tbtn", text: "Clear", onclick: () => { closePops(); this.setView((v) => { v.filter = { op: "and", of: [] }; }); } }) : null));
    const draw = () => { box.replaceChildren(part(this.v.filter, [])); p?.place(); };
    let p = null; draw();
    p = pop(a, box, { width: 560, label: "Filter" });
  }
  sortMenu(a) {
    const box = el("div", { className: "fbuild" });
    const draw = () => { const l = this.v.sorts; box.replaceChildren(...l.map((s, i) => el("div", { className: "frow", dataset: { i } }, el("button", { type: "button", className: "ib hold", ariaLabel: "Move", title: "Drag to change the order", onclick: () => { if (i) set((v) => v.sorts.splice(i - 1, 0, v.sorts.splice(i, 1)[0])); }, onpointerdown: (e) => { let to = i; drag(e, { move: (m) => { const r = document.elementFromPoint(m.clientX, m.clientY)?.closest(".frow"); if (r) to = Number(r.dataset.i); $$(".frow", box).forEach((x) => x.classList.toggle("over", x === r)); }, end: () => { if (to !== i) set((v) => v.sorts.splice(to, 0, v.sorts.splice(i, 1)[0])); } }); } }, icon("grip", 14)),
      el("button", { type: "button", className: "fcell", onclick: (e) => menu(e.currentTarget, this.db.cols.map((c) => ({ label: c.name, icon: TYPES[c.type][1], run: () => set((v) => { v.sorts[i].col = c.id; }) })), { over: pops.length, find: "Which column?" }) }, colOf(this.db, s.col)?.name ?? "?"),
      el("button", { type: "button", className: "fcell", text: s.desc ? "Going down" : "Going up", onclick: () => set((v) => { v.sorts[i].desc = !s.desc; }) }), btn("x", "Remove", () => set((v) => v.sorts.splice(i, 1))))),
    el("div", { className: "fadd" }, el("button", { type: "button", className: "tbtn", onclick: (e) => menu(e.currentTarget, this.db.cols.filter((c) => !l.some((s) => s.col === c.id)).map((c) => ({ label: c.name, icon: TYPES[c.type][1], run: () => set((v) => v.sorts.push({ col: c.id })) })), { over: pops.length, find: "Which column?" }) }, icon("plus", 14), "Sort"), l.length ? el("button", { type: "button", className: "tbtn", text: "Clear", onclick: () => { closePops(); this.setView((v) => { v.sorts = []; }); } }) : null)); p?.place(); };
    const set = (f) => { this.setView(f); drawChanged(); draw(); };
    let p = null; draw();
    p = pop(a, box, { width: 360, label: "Sort" });
  }

  // ---- rows ----
  // a new row takes on what the view asks of its rows, so that it does not vanish
  defaults(extra = {}) {
    const out = {};
    if (this.v.filter.op === "and") for (const f of this.v.filter.of) { const c = !f.of && colOf(this.db, f.col); if (!c || isMade(c) || !ruleReady(f)) continue; if (c.type === "check") out[c.id] = f.val === "yes"; else if (f.op === "is" && c.options) out[c.id] = [f.val].flat()[0]; else if (f.op === "contains" && ["multi", "person", "relation"].includes(c.type)) out[c.id] = [[f.val].flat()[0]]; else if (f.op === "is" && c.type === "date") out[c.id] = { a: f.val === "today" ? TODAY : f.val }; }
    return { ...out, ...extra };
  }
  make({ cells = {}, group, top, open, after, template, title } = {}) {
    if (this.readonly) return null;
    const g = group !== undefined && colOf(this.db, this.v.group), t = template ?? this.db.templates?.find((x) => x.id === this.db.usual);
    const r = addRow(this.db, { title: title ?? "", icon: t?.icon, blocks: t?.blocks, cells: { ...(t?.cells ?? {}), ...this.defaults(), ...cells, ...(g && !isMade(g) ? { [g.id]: groupValue(g, group, []) } : {}) }, after, before: top ? this.db.rows[0] : undefined });
    drawChanged();
    if (open) openPage(r.id, { side: true, title: true });
    return r;
  }
  templates(a) {
    const db = this.db, l = db.templates ?? [];
    menu(a, [{ head: "Templates" }, ...l.map((t) => ({ label: t.name, glyph: t.icon, note: db.usual === t.id ? "Used for every new row" : undefined, run: () => this.make({ template: t, title: t.name === "Work by a trade" ? "" : t.name, top: true, open: true }), more: (e) => menu(e, [{ label: db.usual === t.id ? "Not for every new row" : "Use for every new row", icon: "star", run: () => { db.usual = db.usual === t.id ? null : t.id; } }, { label: "Edit", icon: "text", run: () => { const r = addPage({ kind: "row", db: db.id, title: t.name, icon: t.icon, cells: { ...t.cells }, blocks: t.blocks, template: t.id, section: find(db.id).section }); openPage(r.id, { side: true }); } }, { label: "Delete", icon: "trash", danger: true, run: () => editDb(db, (d) => { d.templates = d.templates.filter((x) => x.id !== t.id); }) }], { over: pops.length, width: 220 }) })),
      l.length ? { line: true } : null, { label: "Empty", icon: "file", run: () => this.make({ template: {}, top: true, open: true }) }, { label: "New template", icon: "plus", run: () => { const t = { id: uid(), name: "New template", icon: "📄", cells: {}, blocks: [block("text")] }; editDb(db, (d) => (d.templates ??= []).push(t)); const r = addPage({ kind: "row", db: db.id, title: t.name, icon: t.icon, cells: {}, blocks: t.blocks, template: t.id, section: find(db.id).section }); openPage(r.id, { side: true, title: true }); } }], { width: 260, side: "end" });
  }
  rowMenu(id, a) {
    const ids = this.picked.has(id) && this.picked.size > 1 ? [...this.picked] : [id], one = ids.length === 1, db = this.db, i = db.rows.indexOf(id);
    menu(a, [one ? { label: "Open at the side", icon: "side", run: () => openPage(id, { side: true }) } : null, one ? { label: "Open as a page", icon: "expand", run: () => openPage(id) } : null,
      { label: "Edit", icon: "text", find: "Which column?", sub: db.cols.filter((c) => !isMade(c) && c.type !== "title").map((c) => ({ label: c.name, icon: TYPES[c.type][1], run: () => this.editMany(ids, c, a) })) },
      { line: true }, { label: "Duplicate", icon: "copy", hint: "Ctrl+D", run: () => this.copyRows(ids) }, one ? { label: "Insert above", icon: "plus", run: () => { const r = addRow(db, { before: id, cells: this.defaults() }); later(() => this.begin(r.id)); } } : null, one ? { label: "Insert below", icon: "plus", run: () => { const r = addRow(db, { after: id, cells: this.defaults() }); later(() => this.begin(r.id)); } } : null,
      one && i > 0 && this.free() ? { label: "Move up", icon: "move", run: () => moveRow(db, id, this.near(id, -1)) } : null, one && this.free() && this.near(id, 1) ? { label: "Move down", icon: "move", run: () => moveRow(this.db, this.near(id, 1), id) } : null, one ? { label: "Copy link", icon: "link", run: () => toast("Link copied") } : null,
      { line: true }, { label: one ? "Delete" : `Delete ${ids.length}`, icon: "trash", danger: true, hint: "Del", run: () => { this.picked.clear(); trashRows(db, ids); } }], { find: "Find an action", width: 240 });
  }
  free() { return !this.v.sorts.length; }
  near(id, d) { const i = this.rows.indexOf(id); return this.rows[i + d]; }
  copyRows(ids) { for (const id of ids) { const r = find(id); addRow(this.db, { after: id, title: r.title, cells: structuredClone(r.cells), blocks: r.blocks, icon: r.icon }); } }
  editMany(ids, c, a) { const first = ids[0], before = JSON.stringify(cellOf(this.db, first, c)); editValue(a, this.db, c, first, { onclose: () => later(() => { const v = cellOf(this.db, first, c); if (ids.length > 1 && JSON.stringify(v) !== before) setCells(this.db, ids.slice(1).map((row) => ({ row, col: c.id, v }))); }) }); if (c.type === "check" && ids.length > 1) setCells(this.db, ids.slice(1).map((row) => ({ row, col: c.id, v: cellOf(this.db, first, c) }))); }
  begin(id) { this.act = { r: id, c: "name" }; this.mark(); if (this.v.type === "table") this.edit(); else openPage(id, { side: true, title: true }); }
  pickBar() {
    this.root.querySelector(":scope > .pickbar")?.remove();
    const ids = [...this.picked].filter((id) => !find(id)?.trash);
    if (!ids.length) return;
    this.root.append(el("div", { className: "pickbar", role: "toolbar" }, el("b", { text: `${ids.length} chosen` }), el("button", { type: "button", className: "tbtn", onclick: (e) => { const a = e.currentTarget; menu(a, this.db.cols.filter((c) => !isMade(c) && c.type !== "title").map((c) => ({ label: c.name, icon: TYPES[c.type][1], run: () => this.editMany(ids, c, a.getBoundingClientRect()) })), { find: "Which column?" }); } }, icon("text", 16), "Edit"), el("button", { type: "button", className: "tbtn", onclick: () => this.copyRows(ids) }, icon("copy", 16), "Duplicate"), el("button", { type: "button", className: "tbtn danger", onclick: () => { this.picked.clear(); trashRows(this.db, ids); } }, icon("trash", 16), "Delete"), btn("x", "Choose none", () => { this.picked.clear(); this.draw(); })));
  }

  // ---- table ----
  width(c) { return this.v.widths[c.id] ?? (c.type === "title" ? (phone() ? 190 : 260) : ["check"].includes(c.type) ? 90 : ["number", "id"].includes(c.type) ? 120 : ["multi", "relation"].includes(c.type) ? 180 : 150); }
  template() { return `${phone() ? 12 : 48}px ${this.cols.map((c) => `${this.width(c)}px`).join(" ")} ${this.readonly ? 0 : 44}px 1fr`; }
  items() {
    const v = this.v;
    if (!v.group || !colOf(this.db, v.group)) return [...this.rows.map((r) => ({ r })), this.readonly ? null : { add: null }].filter(Boolean);
    return groupRows(this.db, v, this.rows).filter((g) => !g.hidden && (g.rows.length || g.key !== null)).flatMap((g) => [{ g }, ...(this.shut.has(String(g.key)) ? [] : [...g.rows.map((r) => ({ r, g })), ...(this.readonly ? [] : [{ add: g }])])]);
  }
  table(v) {
    const cols = this.cols, tpl = this.template(), ro = this.readonly;
    if (!this.parts) {
      const hd = el("div", { className: "thead" }), rowsEl = el("div", { className: "trows", role: "rowgroup" }), ft = el("div", { className: "tfoot" });
      const tb = el("div", { className: "tbody", tabIndex: 0, role: "grid", ariaLabel: "Rows", onscroll: () => { hd.scrollLeft = ft.scrollLeft = tb.scrollLeft; }, onkeydown: (e) => this.gridKey(e), oncopy: (e) => this.gridCopy(e), onpaste: (e) => this.gridPaste(e), oncut: (e) => { this.gridCopy(e); this.clear(); }, onfocus: () => { if (!this.act && this.rows.length && tb.matches(":focus-visible")) { this.act = { r: this.rows[0], c: "name" }; this.mark(); } } }, rowsEl);
      this.parts = { hd, tb, rowsEl, ft };
      this.body.replaceChildren(hd, tb, ft);
      this.win = new Windowed(rowsEl, this.scroller, (it) => (it.g && it.r === undefined && it.add === undefined ? 44 : this.rowHigh), (it) => this.tableRow(it));
      tb.addEventListener("pointerdown", (e) => this.gridDown(e));
      tb.addEventListener("click", (e) => this.gridClick(e));
      tb.addEventListener("contextmenu", (e) => { const r = e.target.closest(".tr[data-r]"); if (r && !ro) { e.preventDefault(); this.rowMenu(r.dataset.r, { left: e.clientX, right: e.clientX, top: e.clientY, bottom: e.clientY }); } });
    }
    const { hd, tb, ft } = this.parts;
    this.rowHigh = v.wrap?.length ? 60 : phone() ? 44 : 36;
    this.root.style.setProperty("--tpl", tpl);
    this.root.style.setProperty("--rh", `${this.rowHigh}px`);
    const all = this.rows.length && this.rows.every((r) => this.picked.has(r));
    hd.replaceChildren(el("div", { className: "tr", role: "row" }, el("div", { className: "tg" }, ro || phone() ? null : el("input", { type: "checkbox", checked: all, ariaLabel: "Choose all", onchange: () => { if (all) this.picked.clear(); else this.rows.forEach((r) => this.picked.add(r)); this.draw(); } })),
      ...cols.map((c, i) => el("div", { className: `th${i ? "" : " first"}`, role: "columnheader", dataset: { c: c.id } }, el("button", { type: "button", disabled: ro, onclick: (e) => colMenu(this, c, e.currentTarget), onpointerdown: (e) => (i && !ro ? this.dragCol(e, c) : 0) }, icon(TYPES[c.type][1], 14), el("span", { text: c.name || "New column" }), v.sorts.find((s) => s.col === c.id) ? el("small", { text: v.sorts.find((s) => s.col === c.id).desc ? "↓" : "↑" }) : null), ro ? null : el("div", { className: "tsize", onpointerdown: (e) => this.sizeCol(e, c), ondblclick: () => this.setView((x) => { delete x.widths[c.id]; }) }))),
      ro ? el("div") : el("div", { className: "th plus" }, btn("plus", "Add a column", () => this.newCol()))));
    ft.hidden = ro && !Object.keys(v.calc).length;
    ft.replaceChildren(el("div", { className: "tr" }, el("div", { className: "tg" }), ...cols.map((c, i) => { const k = v.calc[c.id], vals = k && this.rows.map((r) => cellOf(this.db, r, c)); const x = k && reduceVals(k, vals, c); return el("button", { type: "button", className: `tf${i ? "" : " first"}${k ? " on" : ""}`, disabled: ro, onclick: (e) => menu(e.currentTarget, calcItems(this, colOf(this.db, c.id)), { width: 190 }) }, k ? el("span", { text: { ...CALCS, ...CALCN, ...CALCD, percent: "Done" }[k].replace(/^Count (?=[^a]|a$)/, "").replace("Count all", "Count").replace(/^./, (x) => x.toUpperCase()) }) : el("span", { className: "hintc", text: "Total" }), k ? el("b", { text: x?.a ? sayDay(x.a) : k === "percent" ? `${x}%` : Object.keys(CALCN).includes(k) ? sayNumber({ format: c.format === "bar" ? "percent" : c.format }, x) : Number(x).toLocaleString("en-GB") }) : null); })));
    const list = this.items();
    this.flat = list.filter((x) => x.r);
    this.win.set(list);
    hd.scrollLeft = ft.scrollLeft = tb.scrollLeft;
    this.mark();
  }
  tableRow(it) {
    if (it.r === undefined && it.add === undefined) { const g = it.g, k = String(g.key), shut = this.shut.has(k); return el("div", { className: "tgroup" }, el("div", { className: "sticky" }, el("button", { type: "button", className: `twist${shut ? "" : " open"}`, ariaLabel: shut ? "Unfold" : "Fold", ariaExpanded: String(!shut), onclick: () => { if (shut) this.shut.delete(k); else this.shut.add(k); this.draw(); } }, icon("tri", 12)), chip(g.label, g.color, colOf(this.db, this.v.group).type === "status" && g.key ? "st" : ""), el("span", { className: "count", text: String(g.rows.length) }), this.readonly ? null : btn("plus", "New here", () => { this.shut.delete(k); const r = this.make({ group: g.key }); this.begin(r.id); }))); }
    if (it.add !== undefined) return el("div", { className: "tr addr" }, el("button", { type: "button", className: "tadd", onclick: () => { const r = this.make(it.add ? { group: it.add.key, after: it.add.rows.at(-1) } : {}); if (this.rows.includes(r.id)) this.begin(r.id); } }, icon("plus", 16), "New"));
    const id = it.r, r = find(id), cols = this.cols, w = this.v.wrap ?? [];
    return el("div", { className: `tr${this.picked.has(id) ? " picked" : ""}`, role: "row", dataset: { r: id } },
      el("div", { className: "tg" }, this.readonly || phone() ? null : [el("button", { type: "button", tabIndex: -1, className: "ib hold", ariaLabel: "Move or change", title: "Drag to move, click for the menu", onclick: (e) => this.rowMenu(id, e.currentTarget), onpointerdown: (e) => { e.stopPropagation(); this.dragRow(e, id); } }, icon("grip", 14)), el("input", { type: "checkbox", tabIndex: -1, checked: this.picked.has(id), ariaLabel: "Choose", onclick: (e) => { const l = this.flat.map((x) => x.r); if (e.shiftKey && this.lastPick) { const a = l.indexOf(this.lastPick), b = l.indexOf(id); l.slice(Math.min(a, b), Math.max(a, b) + 1).forEach((x) => this.picked.add(x)); } else if (this.picked.has(id)) this.picked.delete(id); else this.picked.add(id); this.lastPick = id; this.draw(); } })]),
      ...cols.map((c, i) => el("div", { className: `td t-${c.type}${i ? "" : " first"}${w.includes(c.id) ? " wrapd" : ""}`, role: "gridcell", dataset: { c: c.id } }, i ? showCell(this.db, c, cellOf(this.db, id, c)) : [r.icon ? el("span", { className: "ri", text: r.icon }) : r.blocks.some((b) => len(b.text) || b.type !== "text") ? icon("file", 14) : null, el("span", { className: "tt", text: r.title }), el("button", { type: "button", tabIndex: -1, className: "openr", ariaLabel: `Open ${r.title || "row"}`, onclick: (e) => { e.stopPropagation(); openPage(id, { side: true }); } }, icon("side", 14), "Open")])));
  }
  headAt(id) { return () => (this.body.querySelector(`.thead [data-c="${id}"]`) ?? this.top).getBoundingClientRect(); }
  newCol(at) { const c = addCol(this.db, this.v, { at }); drawChanged(); const tb = this.parts?.tb; if (tb && !at) { tb.scrollLeft = 1e5; this.parts.hd.scrollLeft = tb.scrollLeft; } later(() => colMenu(this, colOf(this.db, c.id), this.parts ? this.headAt(c.id) : this.top, { fresh: true })); }
  shiftCol(id, d) { this.setView((v) => { const ids = this.cols.map((c) => c.id), i = ids.indexOf(id); ids.splice(i + d, 0, ids.splice(i, 1)[0]); v.order = ids; }); }
  sizeCol(e, c) { e.preventDefault(); e.stopPropagation(); const w0 = this.width(c); let w = w0; const v = this.v; drag(e, { hold: 0, move: (m, f) => { w = clamp(Math.round(w0 + m.clientX - f.x), 70, 900); this.root.style.setProperty("--tpl", this.template().replace(/.*/, () => `${phone() ? 12 : 48}px ${this.cols.map((k) => `${k.id === c.id ? w : this.width(k)}px`).join(" ")} ${this.readonly ? 0 : 44}px 1fr`)); }, end: () => this.setView((x) => { x.widths[c.id] = w; }), cancel: () => this.root.style.setProperty("--tpl", this.template()) }); return v; }
  dragCol(e, c) { let to = null, g = null; drag(e, { scroller: this.parts.tb, start: (m) => { g = ghost(c.name, m); }, move: (m) => { g.to(m); $$(".th.dl, .th.dr", this.body).forEach((x) => x.classList.remove("dl", "dr")); const t = document.elementFromPoint(m.clientX, m.clientY)?.closest(".th[data-c], .td[data-c]"); if (!t || !this.root.contains(t)) { to = null; return; } const h = this.body.querySelector(`.thead [data-c="${t.dataset.c}"]`), r = h.getBoundingClientRect(), after = t.dataset.c === "name" || m.clientX > r.left + r.width / 2; h.classList.add(after ? "dr" : "dl"); to = { id: t.dataset.c, after }; }, end: () => { g.gone(); $$(".th.dl, .th.dr", this.body).forEach((x) => x.classList.remove("dl", "dr")); if (to && to.id !== c.id) this.setView((v) => { const ids = this.cols.map((x) => x.id).filter((x) => x !== c.id); ids.splice(ids.indexOf(to.id) + (to.after ? 1 : 0), 0, c.id); v.order = ids; }); }, cancel: () => { g.gone(); this.draw(); } }); }
  dragRow(e, id) {
    const ids = this.picked.has(id) ? [...this.picked] : [id]; let g = null, to = null, ln = null;
    drag(e, { scroller: this.scroller, start: (m) => { g = ghost(ids.length > 1 ? `${ids.length} rows` : find(id).title || "Untitled", m); }, move: (m) => { g.to(m); ln?.remove(); const t = document.elementFromPoint(m.clientX, m.clientY)?.closest(".tr[data-r], .lrow[data-r]"); if (!t || !this.root.contains(t) || ids.includes(t.dataset.r)) { to = null; return; } const r = t.getBoundingClientRect(), below = m.clientY > r.top + r.height / 2; ln = el("div", { className: `dropline ${below ? "below" : "above"}` }); t.append(ln); to = { r: t.dataset.r, below }; },
      end: () => { g.gone(); ln?.remove(); if (to) this.putRows(ids, to.r, to.below); }, cancel: () => { g.gone(); ln?.remove(); } });
  }
  putRows(ids, by, below) {
    const it = this.flat?.find((x) => x.r === by), c = colOf(this.db, this.v.group);
    const list = c && it?.g && !isMade(c) ? ids.filter((r) => { const v = cellOf(this.db, r, c); return !(Array.isArray(v) ? v.includes(it.g.key) : (v ?? null) === it.g.key); }).map((row) => ({ row, col: c.id, v: groupValue(c, it.g.key, []) })) : [];
    if (list.length) setCells(this.db, list);
    if (!this.free()) { if (!list.length) toast("This view is sorted, so rows keep that order", "Stop sorting", () => this.setView((v) => { v.sorts = []; })); return; }
    editDb(this.db, (d) => { const l = d.rows.filter((r) => !ids.includes(r)); l.splice(l.indexOf(by) + (below ? 1 : 0), 0, ...ids); d.rows = l; });
  }

  // cells by keys and mouse
  cell(r, c) { return this.parts?.rowsEl.querySelector(`.tr[data-r="${r}"] > [data-c="${c}"]`); }
  span() { if (!this.act) return null; const l = this.flat.map((x) => x.r), ids = this.cols.map((c) => c.id), t = this.to ?? this.act, a = l.indexOf(this.act.r), b = l.indexOf(t.r), x = ids.indexOf(this.act.c), y = ids.indexOf(t.c); return { rows: l.slice(Math.min(a, b), Math.max(a, b) + 1), cols: ids.slice(Math.min(x, y), Math.max(x, y) + 1) }; }
  mark() {
    if (!this.parts) return;
    $$(".td.act, .td.in", this.parts.rowsEl).forEach((x) => x.classList.remove("act", "in"));
    if (!this.act) return;
    this.cell(this.act.r, this.act.c)?.classList.add("act");
    const s = this.to && this.span(); if (s) for (const r of s.rows) for (const c of s.cols) this.cell(r, c)?.classList.add("in");
  }
  move(dr, dc, { grow } = {}) {
    const l = this.flat.map((x) => x.r), ids = this.cols.map((c) => c.id), from = grow ? this.to ?? this.act : this.act;
    let i = l.indexOf(from.r) + dr, j = ids.indexOf(from.c) + dc;
    if (!grow && Math.abs(dc) === 1 && !dr) { if (j >= ids.length && i < l.length - 1) { j = 0; i++; } else if (j < 0 && i > 0) { j = ids.length - 1; i--; } }
    i = clamp(i, 0, l.length - 1); j = clamp(j, 0, ids.length - 1);
    const n = { r: l[i], c: ids[j] };
    if (grow) this.to = n; else { this.act = n; this.to = null; }
    const k = this.win.items.findIndex((x) => x.r === n.r && x.r !== undefined); if (k >= 0) this.win.show(k);
    const e = this.cell(n.r, n.c), tb = this.parts.tb;
    if (e && j) { const fw = this.width(this.cols[0]) + (phone() ? 12 : 48); if (e.offsetLeft - tb.scrollLeft < fw) tb.scrollLeft = e.offsetLeft - fw; else if (e.offsetLeft + e.offsetWidth > tb.scrollLeft + tb.clientWidth) tb.scrollLeft = e.offsetLeft + e.offsetWidth - tb.clientWidth + 10; } else tb.scrollLeft = 0;
    this.mark();
  }
  edit(text) {
    if (this.readonly || !this.act) return;
    const { r, c } = this.act, col = colOf(this.db, c), tb = this.parts.tb;
    if (!this.cell(r, c)) this.move(0, 0);
    const a = () => (this.cell(r, c) ?? tb).getBoundingClientRect();
    editValue(a, this.db, col, r, { text, onclose: () => { if (document.activeElement === document.body || !document.activeElement || document.activeElement.closest(".pop")) tb.focus({ preventScroll: true }); }, done: (d) => { drawChanged(); tb.focus({ preventScroll: true }); if (d === "down") { const l = this.flat.map((x) => x.r); if (l.at(-1) === r && c === "name" && find(r)?.title) { const n = this.make({}); this.act = { r: n.id, c }; later(() => this.edit()); return; } this.move(1, 0); } else if (d) { this.move(0, d === "right" ? 1 : -1); later(() => this.edit()); } } });
  }
  clear() { const s = this.span(); if (!s || this.readonly) return; setCells(this.db, s.rows.flatMap((row) => s.cols.map((id) => colOf(this.db, id)).filter((c) => !isMade(c)).map((c) => ({ row, col: c.id, v: c.type === "title" ? "" : ["multi", "person", "relation", "files"].includes(c.type) ? [] : c.type === "check" ? false : null })))); }
  gridKey(e) {
    if (e.target !== this.parts.tb) return;
    const stop = () => { e.preventDefault(); e.stopPropagation(); }, k = e.key;
    if (!this.act) { if (k.startsWith("Arrow") && this.rows.length) { stop(); this.act = { r: this.flat[0].r, c: "name" }; this.mark(); } return; }
    const ar = { ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1] }[k];
    if (ar) { stop(); if (k === "ArrowUp" && !e.shiftKey && this.flat[0].r === this.act.r) { this.act = null; this.mark(); this.top.querySelector(".vtab")?.focus(); return; } const far = mod(e) ? 1e5 : 1; if (ar[1] && !e.shiftKey && far === 1) { const ids = this.cols.map((c) => c.id), j = ids.indexOf(this.act.c) + ar[1]; if (j < 0 || j >= ids.length) return; } this.move(ar[0] * far, ar[1] * far, { grow: e.shiftKey }); }
    else if (k === "Tab") { stop(); this.move(0, e.shiftKey ? -1 : 1); }
    else if (k === "Enter" && mod(e)) { stop(); openPage(this.act.r, { side: true }); }
    else if (k === "Enter" && e.shiftKey) { stop(); const r = this.make({ after: this.act.r }); this.begin(r.id); }
    else if (k === "Enter" || k === "F2") { stop(); this.edit(); }
    else if (k === " ") { stop(); const c = colOf(this.db, this.act.c); if (c.type === "check") this.edit(); else openPage(this.act.r, { side: true, keep: true }); }
    else if (k === "Escape") { stop(); if (this.to) this.to = null; else if (this.picked.size) { this.picked.clear(); this.draw(); } else { this.act = null; this.parts.tb.blur(); } this.mark(); }
    else if (k === "Delete" || k === "Backspace") { stop(); if (this.picked.size) { const l = [...this.picked]; this.picked.clear(); trashRows(this.db, l); } else this.clear(); }
    else if (k === "Home" || k === "End") { stop(); this.move(0, k === "Home" ? -1e5 : 1e5); }
    else if (k === "PageDown" || k === "PageUp") { stop(); this.move(k === "PageDown" ? 15 : -15, 0); }
    else if (mod(e) && k.toLowerCase() === "d") { stop(); const s = this.span(); if (s.rows.length > 1) setCells(this.db, s.rows.slice(1).flatMap((row) => s.cols.map((col) => ({ row, col, v: cellOf(this.db, s.rows[0], colOf(this.db, col)) })))); else this.copyRows([this.act.r]); }
    else if (mod(e) && k.toLowerCase() === "a") { stop(); this.act = { r: this.flat[0].r, c: "name" }; this.to = { r: this.flat.at(-1).r, c: this.cols.at(-1).id }; this.mark(); }
    else if (k.length === 1 && !mod(e) && !e.altKey) { const c = colOf(this.db, this.act.c); if (!isMade(c) && !["check", "date", "files"].includes(c.type)) { stop(); this.edit(k); } else if (c.type === "date") { stop(); this.edit(); } }
  }
  gridDown(e) {
    const td = e.target.closest(".td"), r = td?.closest(".tr")?.dataset.r;
    if (!td || !r || e.target.closest("button, input") || e.button) return;
    if (e.shiftKey && this.act) { e.preventDefault(); this.to = { r, c: td.dataset.c }; this.mark(); this.ranged = true; return; }
    this.ranged = false; this.act = { r, c: td.dataset.c }; this.to = null; this.mark();
    if (e.pointerType !== "mouse") return;
    drag(e, { scroller: this.scroller, move: (m) => { const t = document.elementFromPoint(m.clientX, m.clientY)?.closest(".td"); const q = t?.closest(".tr")?.dataset.r; if (q && this.root.contains(t)) { this.to = { r: q, c: t.dataset.c }; this.mark(); } }, end: () => this.parts.tb.focus({ preventScroll: true }) });
  }
  gridClick(e) {
    const td = e.target.closest(".td"), r = td?.closest(".tr")?.dataset.r;
    if (!td || !r || e.target.closest("button, input") || this.ranged) return;
    const c = colOf(this.db, td.dataset.c), rel = e.target.closest(".rel u"), lk = e.target.closest(".lnk");
    if (this.readonly) { openPage(r, { side: true }); return; }
    if (phone() && c.type === "title") { openPage(r); return; }
    if (rel && mod(e)) { const id = (cellOf(this.db, r, c) ?? []).find((x) => find(x)?.title === rel.textContent); if (id) openPage(id, { side: true }); return; }
    if (lk && mod(e)) { toast(`Would open ${lk.textContent}`); return; }
    this.act = { r, c: td.dataset.c }; this.to = null; this.mark(); this.edit();
  }
  gridCopy(e) { if (e.target !== this.parts.tb || !this.act) return; e.preventDefault(); const s = this.span(); const text = s.rows.map((r) => s.cols.map((c) => sayCell(this.db, colOf(this.db, c), cellOf(this.db, r, colOf(this.db, c))).replace(/[\t\n]/g, " ")).join("\t")).join("\n"); this.cclip = { text, rows: s.rows.map((r) => s.cols.map((c) => ({ type: colOf(this.db, c).type, col: c, v: cellOf(this.db, r, colOf(this.db, c)) }))) }; e.clipboardData.setData("text/plain", text); toast(s.rows.length * s.cols.length > 1 ? `${s.rows.length * s.cols.length} cells copied` : "Copied"); }
  gridPaste(e) {
    if (e.target !== this.parts.tb || !this.act || this.readonly) return;
    e.preventDefault();
    const text = e.clipboardData.getData("text/plain").replace(/\r?\n$/, ""), own = this.cclip?.text === text ? this.cclip.rows : null, g = own ?? text.split(/\r?\n/).map((l) => l.split("\t").map((v) => ({ v })));
    const l = this.flat.map((x) => x.r), ids = this.cols, i = l.indexOf(this.act.r), j = ids.findIndex((c) => c.id === this.act.c), s = this.span(), list = [];
    const fill = g.length === 1 && g[0].length === 1 && (s.rows.length > 1 || s.cols.length > 1), R = fill ? s.rows.length : g.length, C = fill ? s.cols.length : g[0].length, base = fill ? { i: l.indexOf(s.rows[0]), j: ids.findIndex((c) => c.id === s.cols[0]) } : { i, j };
    while (l.length < base.i + R && base.i + R - l.length < 1000) l.push(this.make({}).id);
    for (let y = 0; y < R; y++) for (let x = 0; x < C; x++) {
      const c = ids[base.j + x], from = fill ? g[0][0] : g[y][x], row = l[base.i + y];
      if (!c || !row || !from || isMade(c)) continue;
      let v = from.v;
      if (!(own && from.col === c.id)) { const w = own ? sayCell(this.db, colOf(this.db, from.col), from.v) : String(v).trim(); const opt = (n) => (n ? (colOf(this.db, c.id).options ?? []).find((o) => o.name.toLowerCase() === n.toLowerCase()) ?? addOption(this.db, colOf(this.db, c.id), n) : null)?.id ?? null; v = c.type === "number" ? (w === "" || Number.isNaN(parseFloat(w.replace(/[€,]/g, ""))) ? null : parseFloat(w.replace(/[€,]/g, ""))) : c.type === "select" || c.type === "status" ? opt(w) : c.type === "multi" ? w.split(/,\s*/).filter(Boolean).map(opt) : c.type === "date" ? (readDay(w) ? { a: readDay(w) } : null) : c.type === "check" ? /^(yes|true|1|x)$/i.test(w) : c.type === "person" ? Object.entries(PEOPLE).filter(([, p]) => w.includes(p.name)).map(([k]) => k) : c.type === "relation" ? rowsOf(dbs.get(c.target)).filter((q) => w.split(/,\s*/).includes(find(q).title)) : c.type === "files" ? [] : w; }
      list.push({ row, col: c.id, v });
    }
    setCells(this.db, list);
    this.to = { r: l[base.i + R - 1], c: ids[Math.min(ids.length - 1, base.j + C - 1)].id };
  }

  // ---- cards: board, gallery, list ----
  shownOn(id) { return this.cols.slice(1).map((c) => ({ c, v: cellOf(this.db, id, c) })).filter(({ c, v }) => c.type === "check" || !emptyF(v)); }
  card(id, { cover } = {}) {
    const r = find(id), pic = cover && (r.cover || r.blocks.find((b) => b.type === "image")?.pic);
    const e = el("article", { className: `vcard${this.picked.has(id) ? " picked" : ""}`, tabIndex: 0, dataset: { r: id }, ariaLabel: r.title || "Untitled", onclick: (x) => { if (x.target.closest("button")) return; if ((x.shiftKey || mod(x)) && !this.readonly) { if (this.picked.has(id)) this.picked.delete(id); else this.picked.add(id); this.draw(); return; } openPage(id, { side: true }); }, onkeydown: (x) => this.cardKey(x, id), oncontextmenu: (x) => { if (this.readonly) return; x.preventDefault(); this.rowMenu(id, { left: x.clientX, right: x.clientX, top: x.clientY, bottom: x.clientY }); } },
      cover ? el("div", { className: `cpic${pic ? "" : " no"}`, style: pic ? { backgroundImage: `url("${PICS[pic] ?? pic}")` } : {} }) : null,
      el("div", { className: "cbody" }, el("div", { className: "ctitle" }, r.icon ? el("span", { className: "ri", text: r.icon }) : null, el("span", { className: r.title ? "" : "none", text: r.title || "Untitled" })), ...this.shownOn(id).map(({ c, v }) => el("div", { className: `cprop t-${c.type}`, title: c.name }, c.type === "check" ? [showCell(this.db, c, v), el("span", { text: c.name })] : showCell(this.db, c, v)))),
      this.readonly ? null : btn("more", "Change", (x) => this.rowMenu(id, x.currentTarget), { className: "ib cmore", tabIndex: -1 }));
    return e;
  }
  cardKey(e, id) {
    const all = $$(".vcard", this.body), me = e.currentTarget, stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (e.target !== me) return;
    if (e.key === "Enter" || e.key === " ") { stop(); openPage(id, { side: true }); }
    else if (e.key === "Delete" || e.key === "Backspace") { stop(); trashRows(this.db, this.picked.size ? [...this.picked] : [id]); this.picked.clear(); }
    else if (mod(e) && e.key.toLowerCase() === "d") { stop(); this.copyRows([id]); }
    else if (mod(e) && e.key === "/") { stop(); this.rowMenu(id, me); }
    else if (e.key.startsWith("Arrow")) {
      stop();
      const lane = me.closest(".lane");
      if (e.shiftKey && lane && /Left|Right/.test(e.key)) { const l = $$(".lane[data-k]", this.body), n = l[l.indexOf(lane) + (e.key === "ArrowRight" ? 1 : -1)]; if (n) { this.toLane(id, n.dataset.k); drawChanged(); this.body.querySelector(`.vcard[data-r="${id}"]`)?.focus(); } return; }
      const r = me.getBoundingClientRect(), d = { ArrowUp: [0, -1], ArrowDown: [0, 1], ArrowLeft: [-1, 0], ArrowRight: [1, 0] }[e.key];
      const near = all.filter((x) => x !== me).map((x) => ({ x, q: x.getBoundingClientRect() })).filter(({ q }) => (d[0] ? (q.left - r.left) * d[0] > 10 : (q.top - r.top) * d[1] > 4)).sort((a, b) => (d[0] ? Math.abs(a.q.left - r.left) * 3 + Math.abs(a.q.top - r.top) - Math.abs(b.q.left - r.left) * 3 - Math.abs(b.q.top - r.top) : Math.abs(a.q.left - r.left) * 9 + Math.abs(a.q.top - r.top) - Math.abs(b.q.left - r.left) * 9 - Math.abs(b.q.top - r.top)));
      near[0]?.x.focus();
    }
  }
  toLane(id, k) { const c = colOf(this.db, this.v.group), key = k === "null" ? null : k, had = cellOf(this.db, id, c); if (isMade(c)) return; setCells(this.db, [{ row: id, col: c.id, v: Array.isArray(had) ? (key === null ? [] : [key]) : groupValue(c, key, []) }]); }
  dragCard(e, id) {
    const card = e.currentTarget; let g = null, at = null, ln = null; const ids = this.picked.has(id) ? [...this.picked] : [id];
    drag(e, { scroller: this.scroller, start: (m) => { g = card.cloneNode(true); g.className = "vcard ghostc"; g.style.width = `${card.offsetWidth}px`; document.body.append(g); card.classList.add("lifted"); this.gx = m.clientX - card.getBoundingClientRect().left; }, move: (m) => {
      g.style.transform = `translate(${m.clientX - this.gx}px, ${m.clientY - 16}px) rotate(1.5deg)`;
      const b = this.body.querySelector(".lanes"); if (b) { const r = b.getBoundingClientRect(); if (m.clientX > r.right - 40) b.scrollLeft += 12; else if (m.clientX < r.left + 40) b.scrollLeft -= 12; }
      ln?.remove(); ln = null; $$(".lane.over", this.body).forEach((x) => x.classList.remove("over"));
      const under = document.elementFromPoint(m.clientX, m.clientY), lane = under?.closest(".lane"), t = under?.closest(".vcard"); at = null;
      if (lane && this.root.contains(lane)) { lane.classList.add("over"); at = { k: lane.dataset.k }; }
      if (t && this.root.contains(t) && t !== card) { const r = t.getBoundingClientRect(), side = !lane, below = side ? m.clientX > r.left + r.width / 2 : m.clientY > r.top + r.height / 2; ln = el("div", { className: `dropline ${side ? (below ? "right" : "left") : below ? "below" : "above"}` }); t.append(ln); at = { ...(at ?? {}), r: t.dataset.r, below }; }
    }, end: () => { g.remove(); ln?.remove(); $$(".lane.over", this.body).forEach((x) => x.classList.remove("over")); card.classList.remove("lifted"); if (!at) return; const n = undoStack.length; if (at.k !== undefined) ids.forEach((r) => { const c = colOf(this.db, this.v.group), h = cellOf(this.db, r, c), key = at.k === "null" ? null : at.k; const same = Array.isArray(h) ? h.includes(key) || (key === null && !h.length) : c.type === "check" ? (h ? "yes" : "no") === key : (h?.a?.slice(0, 7) ?? h ?? null) === key; if (!same) this.toLane(r, at.k); }); if (at.r && this.free()) editDb(this.db, (d) => { const l = d.rows.filter((r) => !ids.includes(r)); l.splice(l.indexOf(at.r) + (at.below ? 1 : 0), 0, ...ids); d.rows = l; }); const k = undoStack.splice(n); if (k.length) did(() => [...k].reverse().forEach((u) => u.undo()), () => k.forEach((u) => u.redo())); }, cancel: () => { g?.remove(); ln?.remove(); card.classList.remove("lifted"); $$(".lane.over", this.body).forEach((x) => x.classList.remove("over")); } });
  }
  more(box, list, make, step = 40) {
    let n = 0; const end = el("div", { className: "more" });
    const add = () => { end.before(...list.slice(n, n + step).map(make)); n += step; if (n >= list.length) { io.disconnect(); end.remove(); } };
    const io = new IntersectionObserver((l) => { if (l.some((x) => x.isIntersecting)) { add(); if (n < list.length) { io.unobserve(end); io.observe(end); } } }, { root: null, rootMargin: "500px" });
    box.append(end); add(); if (n < list.length) io.observe(end);
  }
  board(v) {
    const c = colOf(this.db, v.group), x0 = this.body.querySelector(".lanes")?.scrollLeft ?? 0;
    if (!c) { this.body.replaceChildren(el("div", { className: "vnone" }, "A board needs a column to group by", el("button", { type: "button", className: "c-btn", text: "Choose one", onclick: (e) => this.pickCol(e.currentTarget, (id) => this.setView((x) => { x.group = id; })) }))); return; }
    const groups = groupRows(this.db, v, this.rows), shown = groups.filter((g) => !g.hidden && (g.key !== null || g.rows.length)), hid = groups.filter((g) => g.hidden), ro = this.readonly;
    const cover = v.cover === "page";
    const lanes = el("div", { className: "lanes" }, ...shown.map((g) => {
      const list = el("div", { className: "cards" });
      this.more(list, g.rows, (r) => { const e = this.card(r, { cover }); if (!ro) e.addEventListener("pointerdown", (x) => { if (!x.target.closest("button")) this.dragCard(x, r); }); return e; }, 30);
      return el("section", { className: `lane l-${g.color}`, dataset: { k: String(g.key) }, ariaLabel: g.label }, el("header", {}, el("button", { type: "button", className: "lname", disabled: ro, onclick: (e) => this.laneMenu(e.currentTarget, c, g) }, chip(g.label, g.color, c.type === "status" && g.key ? "st" : ""), el("span", { className: "count", text: String(g.rows.length) })), el("i", { className: "sp" }), ro ? null : btn("plus", `New in ${g.label}`, () => this.make({ group: g.key, top: true, open: true }))), list, ro ? null : el("button", { type: "button", className: "ladd", onclick: () => this.quickCard(list, g) }, icon("plus", 16), "New"));
    }), !ro && c.options ? el("section", { className: "lane new" }, el("button", { type: "button", className: "ladd", onclick: (e) => { const f = el("input", { type: "text", className: "lin", placeholder: "Name of the group", ariaLabel: "Name of the group", onkeydown: (k) => { if (k.key === "Enter") f.blur(); if (k.key === "Escape") { f.value = ""; f.blur(); } }, onblur: () => { if (f.value.trim()) addOption(this.db, colOf(this.db, c.id), f.value.trim()); else this.draw(); } }); e.currentTarget.replaceWith(f); f.focus(); } }, icon("plus", 16), "Group"), hid.length ? el("div", { className: "hidg" }, el("small", { text: "Hidden" }), ...hid.map((g) => el("button", { type: "button", onclick: () => this.setView((x) => { x.hiddenGroups = (x.hiddenGroups ?? []).filter((k) => k !== String(g.key)); }) }, chip(g.label, g.color), el("span", { className: "count", text: String(g.rows.length) })))) : null) : null);
    this.body.replaceChildren(lanes); lanes.scrollLeft = x0;
  }
  // a card written where it will stand; Enter starts the next
  quickCard(list, g) {
    const f = el("textarea", { rows: 1, placeholder: "Name", ariaLabel: "Name of the new row", onkeydown: (e) => { e.stopPropagation(); if (e.key === "Enter") { e.preventDefault(); const t = f.value.trim(); if (!t) { f.blur(); return; } f.value = ""; this.make({ group: g.key, title: t }); later(() => this.body.querySelector(`.lane[data-k="${g.key}"] .ladd`)?.click()); } else if (e.key === "Escape") { f.value = ""; f.blur(); } }, onblur: () => { const t = f.value.trim(); box.remove(); if (t) this.make({ group: g.key, title: t }); } });
    const box = el("div", { className: "vcard quick" }, f); list.append(box); f.focus(); box.scrollIntoView({ block: "nearest" });
  }
  laneMenu(a, c, g) { menu(a, [c.options && g.key ? { label: "Name and colour", icon: "color", run: () => optionEdit(a.isConnected ? a : this.top, this.db, c.id, g.key) } : null, { label: "Hide", icon: "hide", run: () => this.setView((x) => { x.hiddenGroups = [...(x.hiddenGroups ?? []), String(g.key)]; }) }, g.rows.length ? { label: `Delete ${g.rows.length} rows`, icon: "trash", danger: true, run: () => trashRows(this.db, g.rows) } : null], { width: 210 }); }
  gallery(v) {
    const ro = this.readonly, cover = (v.cover ?? "page") === "page", part = (rows, g) => { const box = el("div", { className: `gal z-${v.size ?? "m"}` }); this.more(box, rows, (r) => { const e = this.card(r, { cover }); if (!ro) e.addEventListener("pointerdown", (x) => { if (!x.target.closest("button")) this.dragCard(x, r); }); return e; }); if (!ro) box.append(el("button", { type: "button", className: "gadd", onclick: () => this.make({ ...(g ? { group: g.key } : {}), open: true }) }, icon("plus", 18), "New")); return box; };
    this.body.replaceChildren(...this.grouped(v, part));
  }
  grouped(v, part) {
    if (!v.group || !colOf(this.db, v.group)) return [part(this.rows)];
    return groupRows(this.db, v, this.rows).filter((g) => g.rows.length && !g.hidden).flatMap((g) => { const k = String(g.key), shut = this.shut.has(k); return [el("div", { className: "tgroup" }, el("div", { className: "sticky" }, el("button", { type: "button", className: `twist${shut ? "" : " open"}`, ariaLabel: "Fold", onclick: () => { if (shut) this.shut.delete(k); else this.shut.add(k); this.draw(); } }, icon("tri", 12)), chip(g.label, g.color), el("span", { className: "count", text: String(g.rows.length) }))), shut ? null : part(g.rows, g)].filter(Boolean); });
  }
  listing() {
    if (!this.parts2) { const box = el("div", { className: "listv" }); this.parts2 = box; this.body.replaceChildren(box); this.win = new Windowed(box, this.scroller, (it) => (it.g && it.r === undefined && it.add === undefined ? 44 : phone() ? 44 : 38), (it) => this.listRow(it)); }
    const l = this.items(); this.flat = l.filter((x) => x.r); this.win.set(l);
  }
  listRow(it) {
    if (it.r === undefined) return this.tableRow(it);
    const id = it.r, r = find(id);
    return el("div", { className: `lrow vcard${this.picked.has(id) ? " picked" : ""}`, tabIndex: 0, dataset: { r: id }, onclick: (e) => { if (!e.target.closest("button")) openPage(id, { side: true }); }, onkeydown: (e) => this.cardKey(e, id), onpointerdown: (e) => { if (!this.readonly && !e.target.closest("button")) this.dragRow(e, id); } }, r.icon ? el("span", { className: "ri", text: r.icon }) : icon("file", 16), el("b", { text: r.title || "Untitled" }), el("i", { className: "sp" }), ...this.shownOn(id).slice(0, phone() ? 1 : 6).map(({ c, v }) => el("span", { className: `lp t-${c.type}` }, showCell(this.db, c, v))), this.readonly ? null : btn("more", "Change", (e) => this.rowMenu(id, e.currentTarget), { className: "ib cmore", tabIndex: -1 }));
  }

  // ---- calendar ----
  calendar(v) {
    const c = colOf(this.db, v.date), ro = this.readonly;
    if (!c) { this.body.replaceChildren(this.needDate()); return; }
    this.month ??= TODAY.slice(0, 7);
    const week = v.span === "week", [y, m] = this.month.split("-").map(Number), first = week ? this.weekDay ?? TODAY : `${this.month}-01`, start = addDays(first, -((new Date(toMs(first)).getUTCDay() + 6) % 7));
    const days = week ? 7 : Math.ceil((daysTo(start, toDay(Date.UTC(y, m, 1)))) / 7) * 7;
    const step = (d) => () => { if (week) { this.weekDay = addDays(first, d * 7); this.month = this.weekDay.slice(0, 7); } else this.month = toDay(Date.UTC(y, m - 1 + d, 1)).slice(0, 7); this.draw(); };
    const dated = this.rows.map((r) => ({ r, d: cellOf(this.db, r, c) })).filter((x) => x.d?.a), none = this.rows.length - dated.length;
    const small = phone(), lanes = week ? 14 : 4;
    const say = new Date(toMs(week ? start : `${this.month}-01`)).toLocaleDateString("en-GB", { month: small ? "short" : "long", year: "numeric", timeZone: "UTC" });
    const bar_ = el("div", { className: "calbar" }, el("b", { text: say }), none ? el("button", { type: "button", className: "tbtn", text: `${none} undated`, onclick: (e) => menu(e.currentTarget, this.rows.filter((r) => !cellOf(this.db, r, c)?.a).map((r) => ({ label: find(r).title || "Untitled", glyph: find(r).icon || undefined, icon: find(r).icon ? undefined : "file", run: () => openPage(r, { side: true }) })), { find: "Find", width: 260 }) }) : null, el("i", { className: "sp" }), el("button", { type: "button", className: "tbtn", onclick: (e) => menu(e.currentTarget, [["month", "Month"], ["week", "Week"]].map(([k, l]) => ({ label: l, check: (v.span ?? "month") === k, run: () => this.setView((x) => { x.span = k; }) })), { width: 140 }) }, week ? "Week" : "Month", icon("down", 12)), btn("back", "Before", step(-1)), el("button", { type: "button", className: "tbtn", text: "Today", onclick: () => { this.month = TODAY.slice(0, 7); this.weekDay = TODAY; this.day = TODAY; this.draw(); } }), btn("back", "After", step(1), { className: "ib flip" }));
    const grid = el("div", { className: `cal${week ? " week" : ""}` }, el("div", { className: "caldays" }, ...["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"].map((d) => el("span", { text: small ? d[0] : d }))));
    const day = this.day ?? TODAY;
    for (let w = 0; w < days / 7; w++) {
      const a = addDays(start, w * 7), z = addDays(a, 6);
      const here = dated.filter((x) => x.d.a <= z && (x.d.b ?? x.d.a) >= a).sort((p, q) => p.d.a.localeCompare(q.d.a) || (q.d.b ?? q.d.a).localeCompare(p.d.b ?? p.d.a));
      const used = [], over = Array(7).fill(0);
      const evs = [];
      for (const x of here) { const s = Math.max(0, daysTo(a, x.d.a)), e = Math.min(6, daysTo(a, x.d.b ?? x.d.a)); let k = used.findIndex((u) => !u.some(([p, q]) => s <= q && e >= p)); if (k < 0) { k = used.length; used.push([]); } used[k].push([s, e]); if (k >= lanes) { for (let i = s; i <= e; i++) over[i]++; continue; } evs.push({ x, s, e, k }); }
      const row = el("div", { className: "calweek" }, ...Array.from({ length: 7 }, (_, i) => { const d = addDays(a, i), n = here.filter((x) => x.d.a <= d && (x.d.b ?? x.d.a) >= d); return el("div", { className: `calday${!week && d.slice(0, 7) !== this.month ? " out" : ""}${d === TODAY ? " now" : ""}${small && d === day ? " picked" : ""}${i > 4 ? " we" : ""}`, dataset: { d }, onclick: (e) => { if (small) { this.day = d; this.draw(); } else if (!ro && e.target === e.currentTarget && !pops.length) this.make({ cells: { [c.id]: { a: d } }, open: true }); } }, el("span", { className: "dn", text: d.slice(8) === "01" && !small ? sayDay(d, { near: false }) : String(Number(d.slice(8))) }), !ro && !small ? btn("plus", `New on ${sayDay(d)}`, () => this.make({ cells: { [c.id]: { a: d } }, open: true })) : null, small && n.length ? el("i", { className: "dots" }, ...n.slice(0, 3).map(() => el("b"))) : null, !small && over[i] ? el("button", { type: "button", className: "calmore", text: `${over[i]} more`, onclick: (e) => menu(e.currentTarget, n.map((x) => ({ label: find(x.r).title || "Untitled", glyph: find(x.r).icon || undefined, icon: find(x.r).icon ? undefined : "file", run: () => openPage(x.r, { side: true }) })), { width: 260 }) }) : null); }),
        ...(small ? [] : evs.map(({ x, s, e, k }) => { const cut_ = [x.d.a < a ? "cl" : "", (x.d.b ?? x.d.a) > z ? "cr" : ""].join(" "); return el("div", { className: `calev vcard ${cut_}${x.d.b ? " long" : ""}`, tabIndex: 0, dataset: { r: x.r }, style: { "--s": s, "--n": e - s + 1, "--k": k }, onclick: (q) => { if (!q.target.closest(".edge")) openPage(x.r, { side: true }); }, onkeydown: (q) => { if (q.altKey && /Left|Right|Up|Down/.test(q.key)) { q.preventDefault(); q.stopPropagation(); const n = { ArrowLeft: -1, ArrowRight: 1, ArrowUp: -7, ArrowDown: 7 }[q.key]; this.shiftDate(x.r, c, n, n); later(() => this.body.querySelector(`.calev[data-r="${x.r}"]`)?.focus()); return; } this.cardKey(q, x.r); }, onpointerdown: (q) => (ro ? 0 : this.dragDay(q, x.r, c)) }, x.d.t ? el("small", { text: x.d.t }) : null, el("span", { text: `${find(x.r).icon ? `${find(x.r).icon} ` : ""}${find(x.r).title || "Untitled"}` }), ...this.shownOn(x.r).slice(0, e > s ? 2 : 0).map(({ c: k2, v: v2 }) => el("span", { className: "evp" }, showCell(this.db, k2, v2))), ro || cut_.includes("cr") ? null : el("i", { className: "edge", onpointerdown: (q) => { q.stopPropagation(); this.dragDay(q, x.r, c, true); } })); })));
      row.style.setProperty("--lanes", String(Math.max(week ? 8 : 2, Math.min(lanes, used.length) + (over.some(Boolean) ? 1 : 0))));
      grid.append(row);
    }
    const onday = small ? el("div", { className: "dayl" }, el("h4", { text: sayDay(day) }), ...dated.filter((x) => x.d.a <= day && (x.d.b ?? x.d.a) >= day).map((x) => this.listRow({ r: x.r })), ro ? null : el("button", { type: "button", className: "tadd", onclick: () => this.make({ cells: { [c.id]: { a: day } }, open: true }) }, icon("plus", 16), "New")) : null;
    this.body.replaceChildren(...[bar_, grid, onday].filter(Boolean));
  }
  needDate() { return el("div", { className: "vnone" }, "This view needs a date column", el("button", { type: "button", className: "c-btn", text: "Add one", onclick: () => editDb(this.db, (d) => { const c = { id: uid(), name: "Date", type: "date" }; d.cols.push(c); d.views.find((x) => x.id === this.v.id).date = c.id; }) })); }
  shiftDate(id, c, a, b) { const d = cellOf(this.db, id, c); if (!d?.a) return; const e = d.b ?? d.a; let n = { ...d, a: addDays(d.a, a), b: addDays(e, b) }; if (n.b < n.a) n = { ...n, b: n.a }; if (n.b === n.a) delete n.b; setCells(this.db, [{ row: id, col: c.id, v: n }], `date-${id}`); }
  dragDay(e, id, c, edge) {
    const day = (m) => { const hit = document.elementsFromPoint(m.clientX, m.clientY).find((x) => x.classList?.contains("calday")); return hit?.dataset.d; };
    const from = day(e); let to = null, g = null;
    drag(e, { scroller: this.scroller, start: (m) => { g = ghost(edge ? "" : find(id).title || "Untitled", m); }, move: (m) => { to = day(m); const n = to && from ? daysTo(from, to) : 0, d = cellOf(this.db, id, c), a = addDays(d.a, edge ? 0 : n), b = addDays(d.b ?? d.a, n); if (edge) g.textContent = `Until ${sayDay(b < d.a ? d.a : b)}`; g.to(m); $$(".calday", this.body).forEach((x) => x.classList.toggle("drop", Boolean(to) && x.dataset.d >= a && x.dataset.d <= b)); }, end: () => { g.gone(); $$(".calday.drop", this.body).forEach((x) => x.classList.remove("drop")); const n = to && from ? daysTo(from, to) : 0; if (n) this.shiftDate(id, c, edge ? 0 : n, n); }, cancel: () => { g?.gone(); $$(".calday.drop", this.body).forEach((x) => x.classList.remove("drop")); } });
  }

  // ---- timeline ----
  timeline(v) {
    const c = colOf(this.db, v.date), ro = this.readonly;
    if (!c) { this.body.replaceChildren(this.needDate()); return; }
    const px = PX[v.scale ?? "week"], ds = this.rows.map((r) => cellOf(this.db, r, c)).filter((d) => d?.a), lo = ds.map((d) => d.a).sort()[0] ?? TODAY, hi = ds.map((d) => d.b ?? d.a).sort().at(-1) ?? TODAY, pad = Math.max(30, Math.ceil(700 / px));
    const start = `${addDays(lo < TODAY ? lo : TODAY, -pad).slice(0, 7)}-01`, n = daysTo(start, addDays(hi > TODAY ? hi : TODAY, pad * 2)), side = v.side === false ? 0 : phone() ? 120 : 240, X = (d) => daysTo(start, d) * px;
    const key = `${this.vid}|${v.scale}|${v.side}|${start}|${n}`, old = this.tl?.key === key ? this.tl.x : null;
    const sc = el("div", { className: "tlscroll", onscroll: () => { this.tl.x = sc.scrollLeft; say.textContent = new Date(toMs(addDays(start, Math.floor(sc.scrollLeft / px)))).toLocaleDateString("en-GB", { month: "long", year: "numeric", timeZone: "UTC" }); } });
    const say = el("b");
    const heads = [];
    for (let d = start; daysTo(start, d) < n;) { const nx = toDay(Date.UTC(Number(d.slice(0, 4)), Number(d.slice(5, 7)), 1)); heads.push(el("div", { className: "tlm", style: { left: `${X(d)}px`, width: `${daysTo(d, nx) * px}px` } }, el("span", { text: new Date(toMs(d)).toLocaleDateString("en-GB", { month: px < 5 ? "short" : "long", ...(d.slice(5, 7) === "01" || d === start ? { year: "numeric" } : {}), timeZone: "UTC" }) }))); d = nx; }
    if (px >= 7) for (let i = 0; i < n; i++) { const d = addDays(start, i), wd = new Date(toMs(d)).getUTCDay(); if (px >= 20 || wd === 1) heads.push(el("div", { className: `tld${d === TODAY ? " now" : ""}${wd % 6 ? "" : " we"}`, style: { left: `${i * px}px`, width: `${px >= 20 ? px : 7 * px}px` }, text: String(Number(d.slice(8))) })); }
    const list = el("div", { className: "tlrows" });
    const items = [...this.rows.map((r) => ({ r })), ...(ro ? [] : [{ add: null }])];
    const jump = (x) => { sc.scrollTo({ left: Math.max(0, x), behavior: "smooth" }); };
    const scale = el("div", { className: "calbar" }, btn("side", side ? "Hide the names" : "Show the names", () => this.setView((x) => { x.side = x.side === false; }), { className: `ib${side ? " on" : ""}` }), say, el("i", { className: "sp" }), el("button", { type: "button", className: "tbtn", onclick: (e) => menu(e.currentTarget, Object.keys(PX).map((k) => ({ label: cap(k), check: (v.scale ?? "week") === k, run: () => this.setView((x) => { x.scale = k; }) })), { width: 140 }) }, cap(v.scale ?? "week"), icon("down", 12)), btn("back", "Before", () => jump(sc.scrollLeft - sc.clientWidth * .7)), el("button", { type: "button", className: "tbtn", text: "Today", onclick: () => jump(X(TODAY) - sc.clientWidth / 3) }), btn("back", "After", () => jump(sc.scrollLeft + sc.clientWidth * .7), { className: "ib flip" }));
    const inner = el("div", { className: "tlin", style: { width: `${n * px + side}px`, "--side": `${side}px`, "--px": `${px}px`, "--we": `${X(addDays(start, (6 - new Date(toMs(start)).getUTCDay() + 7) % 7))}px` } }, el("div", { className: "tlhead" }, el("div", { className: "tlside", text: side ? "Name" : "" }), el("div", { className: "tlh" }, ...heads)), list, el("div", { className: "tlnow", style: { left: `${side + X(TODAY) + px / 2}px` } }));
    if (px < 7) inner.classList.add("far");
    sc.append(inner); this.tl = { key, x: 0 }; this.body.replaceChildren(scale, sc);
    this.win?.leave();
    this.win = new Windowed(list, this.scroller, () => 38, (it) => {
      if (it.add !== undefined) return el("div", { className: "tlrow" }, el("div", { className: "tlside" }, el("button", { type: "button", className: "tadd", onclick: () => this.make({ cells: { [c.id]: { a: TODAY, b: addDays(TODAY, 3) } }, open: true }) }, icon("plus", 16), "New")), el("div", { className: "tlt" }));
      const r = find(it.r), d = cellOf(this.db, it.r, c), w = d?.a ? (daysTo(d.a, d.b ?? d.a) + 1) * px : 0;
      const bar_ = d?.a ? el("div", { className: `tlbar vcard${w < 70 ? " tiny" : ""}`, tabIndex: 0, dataset: { r: it.r }, ariaLabel: `${r.title}, ${sayDate(d)}`, style: { left: `${X(d.a)}px`, width: `${Math.max(w, 8)}px` }, onclick: (e) => { if (!e.target.closest(".edge")) openPage(it.r, { side: true }); }, onkeydown: (e) => { if (e.altKey && /Left|Right/.test(e.key)) { e.preventDefault(); e.stopPropagation(); const q = e.key === "ArrowLeft" ? -1 : 1; this.shiftDate(it.r, c, e.shiftKey ? 0 : q, q); later(() => this.body.querySelector(`.tlbar[data-r="${it.r}"]`)?.focus()); } else this.cardKey(e, it.r); }, onpointerdown: (e) => (ro ? 0 : this.dragBar(e, it.r, c, px)) }, ro ? null : el("i", { className: "edge l", onpointerdown: (e) => { e.stopPropagation(); this.dragBar(e, it.r, c, px, "l"); } }), el("span", { className: "tll" }, r.icon ? `${r.icon} ` : "", r.title || "Untitled", ...this.shownOn(it.r).slice(0, 2).map(({ c: k, v: x }) => el("span", { className: "evp" }, showCell(this.db, k, x)))), ro ? null : el("i", { className: "edge r", onpointerdown: (e) => { e.stopPropagation(); this.dragBar(e, it.r, c, px, "r"); } })) : null;
      return el("div", { className: "tlrow", dataset: { r: it.r } }, el("div", { className: "tlside" }, side ? el("button", { type: "button", onclick: () => { if (d?.a) jump(X(d.a) - 80); else openPage(it.r, { side: true }); } }, r.icon ? el("span", { className: "ri", text: r.icon }) : null, el("span", { text: r.title || "Untitled" })) : null), el("div", { className: `tlt${d?.a ? "" : " free"}`, title: d?.a ? "" : "Click to give it a date", onclick: (e) => { if (ro || d?.a || e.target !== e.currentTarget) return; const a = addDays(start, Math.floor(e.offsetX / px)); setCells(this.db, [{ row: it.r, col: c.id, v: { a, b: addDays(a, px > 20 ? 0 : 3) } }]); } }, bar_));
    });
    this.win.set(items); this.flat = items.filter((x) => x.r);
    const place = () => { sc.scrollLeft = old ?? Math.max(0, X(TODAY) - (sc.clientWidth - side) / 3); sc.onscroll?.(); sc.dispatchEvent(new Event("scroll")); this.win.a = -1; this.win.draw(); };
    if (this.body.isConnected) place(); else later(place);
  }
  dragBar(e, id, c, px, edge) { const b = this.body.querySelector(`.tlbar[data-r="${id}"]`), l0 = b.offsetLeft, w0 = b.offsetWidth; let n = 0, tip = null; drag(e, { hold: edge ? 60 : 250, start: (m) => { tip = ghost("", m); b.classList.add("lifted"); }, move: (m, f) => { n = Math.round((m.clientX - f.x) / px); const d = cellOf(this.db, id, c), len_ = daysTo(d.a, d.b ?? d.a); if (edge === "l") n = Math.min(n, len_); if (edge === "r") n = Math.max(n, -len_); if (edge !== "r") b.style.left = `${l0 + n * px}px`; if (edge) b.style.width = `${w0 + (edge === "r" ? n : -n) * px}px`; tip.textContent = sayDate({ a: addDays(d.a, edge === "r" ? 0 : n), b: addDays(d.b ?? d.a, edge === "l" ? 0 : n) }, { near: false }); tip.to(m); }, end: () => { tip.gone(); if (n) this.shiftDate(id, c, edge === "r" ? 0 : n, edge === "l" ? 0 : n); else this.draw(); }, cancel: () => { tip?.gone(); this.draw(); } }); }
}
