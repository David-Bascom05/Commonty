// A page's lines. Each is one editable run of text; the page draws only the
// stretches near the screen (CHUNK blocks at a time), and a change redraws only
// the blocks it touched
"use strict";

const CHUNK = 40;
const KINDS = [
  { head: "Basic" },
  { type: "text", label: "Text", icon: "text", words: "plain paragraph", key: "0" },
  { type: "page", label: "Page", icon: "file", words: "sub-page subpage new", note: "Inside this one" },
  { type: "todo", label: "To-do", icon: "todo", words: "checkbox check box task checklist tick", hint: "[]", key: "4" },
  { type: "h1", label: "Heading 1", icon: "h1", words: "title big # h1", hint: "#", key: "1" },
  { type: "h2", label: "Heading 2", icon: "h2", words: "subtitle ## h2", hint: "##", key: "2" },
  { type: "h3", label: "Heading 3", icon: "h3", words: "small ### h3", hint: "###", key: "3" },
  { type: "bullet", label: "Bulleted list", icon: "bullets", words: "points unordered ul", hint: "-", key: "5" },
  { type: "number", label: "Numbered list", icon: "numbers", words: "ordered ol 1.", hint: "1.", key: "6" },
  { type: "toggle", label: "Toggle", icon: "toggle", words: "fold collapse details hide", hint: ">", key: "7" },
  { type: "quote", label: "Quote", icon: "quote", words: "cite", hint: "\"" },
  { type: "callout", label: "Callout", icon: "callout", words: "box note tip info warning" },
  { type: "divider", label: "Divider", icon: "divider", words: "line rule separator hr", hint: "---" },
  { type: "table", label: "Table", icon: "table", words: "simple grid rows", note: "Plain, without views" },
  { type: "code", label: "Code", icon: "code", words: "snippet program ```", hint: "```", key: "8" },
  { type: "cols2", label: "2 columns", icon: "columns", words: "side by side layout two" },
  { type: "cols3", label: "3 columns", icon: "columns", words: "side by side layout three" },
  { type: "toc", label: "Table of contents", icon: "toc", words: "outline headings toc" },
  { type: "crumb", label: "Breadcrumb", icon: "back", words: "path" },
  { head: "Files" },
  { type: "image", label: "Picture", icon: "image", words: "photo image upload device png jpg", note: "From this device or Photos" },
  { type: "video", label: "Video", icon: "film", words: "movie film clip mp4" },
  { type: "audio", label: "Sound", icon: "sound", words: "audio music voice mp3" },
  { type: "file", label: "File", icon: "clip", words: "attachment upload document" },
  { type: "pdf", label: "PDF", icon: "file", words: "document upload" },
  { type: "bookmark", label: "Bookmark", icon: "bookmark", words: "link web url site preview" },
  { head: "Databases" },
  ...Object.entries(VIEWS).map(([k, [l, i]]) => ({ type: `db-${k}`, label: k === "table" ? "Database" : l, icon: k === "table" ? "sliders" : i, words: `${k} view database`, note: k === "table" ? "A table with views" : undefined })),
  { type: "linked", label: "Linked view", icon: "relation", words: "existing database view of", note: "Of a database you have" },
  { head: "In the line" },
  { type: "@page", label: "Link to a page", icon: "relation", words: "mention [[ link", hint: "@" },
  { type: "@date", label: "Date", icon: "calendar", words: "today tomorrow day reminder" },
  { type: "@person", label: "Person", icon: "person", words: "mention someone" },
  { type: "@emoji", label: "Emoji", icon: "smile", words: "icon smiley", hint: ":" },
];
const TURN = ["text", "h1", "h2", "h3", "page", "todo", "bullet", "number", "toggle", "quote", "callout", "code"];
const kindOf = (t) => KINDS.find((k) => k.type === t);
const TEXTY = new Set(["text", "h1", "h2", "h3", "todo", "bullet", "number", "toggle", "quote", "callout", "code"]);
const LISTY = new Set(["bullet", "number", "todo", "toggle"]);
const HINT = { h1: "Heading 1", h2: "Heading 2", h3: "Heading 3", bullet: "List", number: "List", todo: "To-do", toggle: "Toggle", quote: "Quote", callout: "Type something", code: "Code" };
const LANGS = ["Plain", "Bash", "C", "CSS", "Go", "HTML", "Java", "JavaScript", "JSON", "Lean", "Markdown", "Nix", "Python", "Rust", "SQL", "TypeScript", "YAML"];
let lastColor = null;
let clip = null;   // blocks as last copied, beside the text on the clipboard

class Editor {
  constructor(page, { readonly = false, scroller } = {}) {
    this.page = page; this.readonly = readonly; this.scroller = scroller;
    this.els = new Map(); this.sel = new Set(); this.chunks = [];
    this.root = el("div", { className: `blocks${readonly ? " ro" : ""}`, tabIndex: -1, ariaLabel: "Page" });
    this.io = new IntersectionObserver((l) => { for (const x of l) { const c = x.target.chunk; if (!c) continue; if (x.isIntersecting) this.fill(c); else if (this.chunks.length > 4) this.drain(c); } }, { root: scroller ?? null, rootMargin: "1200px 0px" });
    if (!readonly) this.listen();
    this.draw();
  }
  get blocks() { return this.page.blocks; }
  set blocks(l) { this.page.blocks = l; }
  at(id) { return this.blocks.findIndex((b) => b.id === id); }
  get(id) { return this.blocks.find((b) => b.id === id); }
  txt(id) { return this.els.get(id)?.querySelector(":scope > .bb > .txt, :scope > .bb .txt"); }
  // the block and what stands further in under it
  end(i) { const b = this.blocks[i]; let j = i + 1; while (j < this.blocks.length && (this.blocks[j].lv ?? 0) > (b.lv ?? 0) && (this.blocks[j].col?.g ?? null) === (b.col?.g ?? null) && (this.blocks[j].col?.i ?? 0) === (b.col?.i ?? 0)) j++; return j; }

  // every change goes through here, so that it can be taken back
  edit(f, { focus, tag } = {}) {
    if (this.page.locked) return;
    const a = this.blocks, was = this.where();
    this.blocks = a.map((b) => b);
    f(this.blocks);
    this.blocks = normal(this.blocks);
    const b = this.blocks, now = focus;
    const page = this.page;
    did(() => { page.blocks = a; changed(page.id); if (was) later(() => editorOf(page)?.focus(was.id, was.s)); }, () => { page.blocks = b; changed(page.id); if (now) later(() => editorOf(page)?.focus(now.id, now.at ?? 0)); }, tag);
    page.at = 0;
    this.draw();
    if (focus) this.focus(focus.id, focus.at ?? 0, focus.to);
    changed(page.id);
  }
  // one block replaced by a changed copy, the old one kept for undo
  set(list, id, more) { const i = list.findIndex((b) => b.id === id); if (i >= 0) list[i] = { ...list[i], ...more }; return i; }
  prop(id, more, tag) { this.edit((l) => this.set(l, id, more), { tag }); }

  // ---- drawing ----
  seen() {
    const out = []; let shut = null;
    for (const b of this.blocks) {
      if (shut !== null) { if ((b.lv ?? 0) > shut) continue; shut = null; }
      out.push(b);
      if (b.type === "toggle" && !b.open) shut = b.lv ?? 0;
    }
    return out;
  }
  draw() {
    this.stop?.();
    const seen = this.seen(), num = new Map(), run = [];
    for (const b of seen) {
      const l = (b.lv ?? 0) + (b.col ? 100 * (b.col.i + 1) : 0);
      for (const k in run) if (Number(k) > l && Math.floor(k / 100) === Math.floor(l / 100)) delete run[k];
      if (b.type === "number") num.set(b.id, run[l] = (run[l] ?? 0) + 1); else delete run[l];
    }
    this.num = num;
    // stretches of about CHUNK blocks that never cut a row of columns
    const parts = []; let cur = [];
    seen.forEach((b, i) => { if (cur.length >= CHUNK && !(b.col && seen[i - 1]?.col?.g === b.col.g)) { parts.push(cur); cur = []; } cur.push(b); });
    parts.push(cur);
    // columns are drawn as one row of their own
    while (this.chunks.length > parts.length) { const c = this.chunks.pop(); this.io.unobserve(c.el); c.el.remove(); }
    parts.forEach((list, i) => {
      let c = this.chunks[i];
      if (!c) { const e = el("div", { className: "chunk" }); c = { el: e, on: i < 2, h: 0 }; e.chunk = c; this.chunks.push(c); this.root.append(e); this.io.observe(e); }
      const same = c.list && c.list.length === list.length && c.list.every((b, k) => b === list[k]);
      c.list = list;
      if (c.on) this.sync(c); else { if (!same) c.h = 0; c.el.style.height = `${c.h || list.length * 34}px`; }
    });
    const live = new Set(this.blocks.map((b) => b.id));
    for (const [id, e] of this.els) if (!live.has(id)) { e.remove(); this.els.delete(id); }
    for (const id of [...this.sel]) if (!live.has(id)) this.sel.delete(id);
    this.marks();
  }
  fill(c) { if (c.on) return; c.on = true; c.el.style.height = ""; this.sync(c); }
  drain(c) { if (!c.on || c.el.contains(document.activeElement)) return; c.h = c.el.offsetHeight; c.on = false; c.el.style.height = `${c.h}px`; for (const b of c.list) this.els.delete(b.id); c.el.replaceChildren(); }
  sync(c) {
    const want = [];
    let row = null;
    for (const b of c.list) {
      const e = this.ensure(b);
      if (!b.col) { row = null; want.push(e); continue; }
      if (row?.g !== b.col.g) {
        const had = [...c.el.children].find((x) => x.dataset.cols === b.col.g);
        row = { g: b.col.g, el: had ?? el("div", { className: "cols", dataset: { cols: b.col.g } }), cols: [] };
        want.push(row.el);
      }
      (row.cols[b.col.i] ??= []).push(e);
      const g = row, w = this.page.widths?.[b.col.g];
      g.put = () => {
        const parts = [];
        g.cols.forEach((list, i) => { const x = g.el.querySelector(`:scope > .colm[data-i="${i}"]`) ?? el("div", { className: "colm", dataset: { i: String(i) } }); x.style.flexGrow = String(w?.[i] ?? 1); put(x, list); if (i) parts.push(g.el.querySelector(`:scope > .colgrip[data-i="${i}"]`) ?? this.colGrip(g.g, i)); parts.push(x); });
        put(g.el, parts);
      };
      (c.rows ??= new Map()).set(b.col.g, row);
    }
    for (const r of c.rows?.values() ?? []) if (want.includes(r.el)) r.put();
    c.rows = null;
    put(c.el, want);
  }
  colGrip(g, i) {
    return el("div", { className: "colgrip", dataset: { i: String(i) }, onpointerdown: (e) => {
      if (this.readonly) return;
      e.preventDefault();
      const row = e.target.parentNode, list = [...row.querySelectorAll(":scope > .colm")], ws = list.map((x) => x.offsetWidth), had = this.page.widths;
      drag(e, { hold: 0, move: (m, f) => { const d = clamp(m.clientX - f.x, 90 - ws[i - 1], ws[i] - 90); const n = [...ws]; n[i - 1] += d; n[i] -= d; list.forEach((x, k) => { x.style.flexGrow = String(n[k] / 100); }); this.page.widths = { ...had, [g]: n.map((x) => x / 100) }; },
        end: () => { const now = this.page.widths, p = this.page; const to = (w) => () => { p.widths = w; const ed = editorOf(p); if (ed) for (const c of ed.chunks) if (c.on) ed.sync(c); }; did(to(had), to(now)); } });
    } });
  }
  // a block's element: kept while its look is the same, its text put in when that changed elsewhere
  ensure(b) {
    let e = this.els.get(b.id);
    const look = `${b.type}|${b.type === "number" ? this.num.get(b.id) : ""}|${b.checked ?? ""}|${b.open ?? ""}|${b.tone ?? ""}|${b.icon ?? ""}|${b.lang ?? ""}|${b.wrap ?? ""}|${b.fg ?? ""}|${b.bg ?? ""}|${b.pic ?? b.src ?? ""}|${b.w ?? ""}|${b.al ?? ""}|${b.cap ?? ""}|${b.name ?? ""}|${b.url ?? ""}|${b.head ?? ""}|${b.side ?? ""}|${b.page ?? ""}|${b.db ?? ""}|${b.type === "toggle" && b.open ? this.end(this.at(b.id)) - this.at(b.id) === 1 : ""}`;
    if (!e || e.look !== look || (b.type === "table" && e.rows !== b.rows)) {
      const n = this.make(b);
      n.look = look; n.rows = b.rows; n.text = b.text;
      if (e?.isConnected) e.replaceWith(n);
      this.els.set(b.id, e = n);
    } else if (e.text !== b.text) {
      const t = this.txt(b.id);
      if (t) { const at = document.activeElement === t ? selIn(t) : null; paint(t, b.text); if (at) selectIn(t, at.s, at.e); if (b.type === "code") this.shine(e, b); }
      e.text = b.text;
    }
    e.style.setProperty("--lv", b.lv ?? 0);
    return e;
  }
  make(b) {
    const ro = this.readonly || this.page.locked;
    const e = el("div", { className: `blk k-${b.type}${b.checked ? " checked" : ""}${b.fg ? ` fg-${b.fg}` : ""}${b.bg ? ` bg-${b.bg}` : ""}`, dataset: { id: b.id } });
    const bb = el("div", { className: "bb" });
    e.append(bb);
    if (TEXTY.has(b.type)) {
      const t = el("div", { className: "txt", contentEditable: ro ? "false" : "true", spellcheck: b.type !== "code", role: "textbox", ariaMultiline: "true", ariaLabel: kindOf(b.type)?.label ?? "Text", dataset: { hint: HINT[b.type] ?? "Type / for commands", soft: b.type === "text" ? "1" : "" } });
      paint(t, b.text);
      if (b.type === "bullet") bb.append(el("span", { className: `mark dot d${(b.lv ?? 0) % 3}`, ariaHidden: "true" }));
      if (b.type === "number") bb.append(el("span", { className: "mark", text: `${numeral(this.num.get(b.id) ?? 1, b.lv ?? 0)}.` }));
      if (b.type === "todo") bb.append(el("button", { type: "button", className: "tick", role: "checkbox", ariaChecked: String(Boolean(b.checked)), ariaLabel: "Done", disabled: ro, onclick: () => this.prop(b.id, { checked: !this.get(b.id).checked }) }, icon("check", 14)));
      if (b.type === "toggle") bb.append(el("button", { type: "button", className: `twist${b.open ? " open" : ""}`, ariaLabel: b.open ? "Fold" : "Unfold", ariaExpanded: String(Boolean(b.open)), onclick: () => this.fold(b.id) }, icon("tri", 12)));
      if (b.type === "callout") { bb.classList.add(`tone-${b.tone ?? "grey"}`); bb.append(el("button", { type: "button", className: "cico", ariaLabel: "Icon", disabled: ro, text: b.icon ?? "💡", onclick: (ev) => emojiPicker(ev.currentTarget, (g) => this.prop(b.id, { icon: g })) })); }
      if (b.type === "code") {
        const shine = el("pre", { className: "shine", ariaHidden: "true" });
        bb.append(el("div", { className: "cbar" }, el("button", { type: "button", className: "tbtn", text: b.lang ?? "Plain", disabled: ro, onclick: (ev) => menu(ev.currentTarget, LANGS.map((l) => ({ label: l, check: l === (b.lang ?? "Plain"), run: () => this.prop(b.id, { lang: l }) })), { find: "Find a language", width: 200 }) }),
          btn("wrap", "Wrap lines", () => this.prop(b.id, { wrap: !this.get(b.id).wrap })), btn("copy", "Copy", () => { navigator.clipboard?.writeText(raw(this.get(b.id).text)).catch(() => {}); toast("Copied"); })),
        el("div", { className: `cwrap${b.wrap ? " wrapped" : ""}` }, shine, t));
        this.shine(e, b);
      } else bb.append(t);
      if (b.type === "toggle" && b.open && !ro) { const i = this.at(b.id); if (i >= 0 && this.end(i) === i + 1) e.append(el("button", { type: "button", className: "inside", text: "Empty. Click to write inside", onclick: () => this.insert(b.id, block("text", "", { lv: (b.lv ?? 0) + 1 })) })); }
    } else bb.append(...[(OTHER[b.type] ?? OTHER.unknown)(this, b, ro)].flat().filter(Boolean));
    return e;
  }
  shine(e, b) { const s = e.querySelector(".shine"); if (s) s.replaceChildren(...tokens(raw(b.text), b.lang)); }
  fold(id) { const b = this.get(id); const i = this.at(id); this.blocks = this.blocks.map((x) => (x.id === id ? { ...x, open: !x.open } : x)); this.draw(); changed(this.page.id); return i; }

  // ---- the cursor ----
  where() { const t = document.activeElement?.closest?.(".txt"); const id = t && this.root.contains(t) ? t.closest(".blk").dataset.id : null; const s = id && selIn(t); return s ? { id, ...s } : null; }
  focus(id, at = 0, to) {
    this.pick([]);
    const i = this.at(id), b = this.blocks[i];
    if (!b) return;
    const c = this.chunks.find((x) => x.list.includes(b));
    if (c && !c.on) this.fill(c);
    const t = this.txt(id);
    if (!t) { this.pick([id]); return; }
    const n = len(b.text);
    selectIn(t, at === "end" ? n : Math.min(at, n), to === undefined ? undefined : Math.min(to, n));
    const r = t.getBoundingClientRect(), s = (this.scroller ?? document.documentElement).getBoundingClientRect();
    if (r.bottom > s.bottom - 60 || r.top < s.top + 50) t.scrollIntoView({ block: "nearest" });
  }
  // blocks chosen as wholes
  pick(ids, from) {
    this.sel = new Set(ids);
    if (from) this.from = from;
    if (this.sel.size) { this.root.focus({ preventScroll: true }); getSelection().removeAllRanges(); hideBar(); }
    this.marks();
  }
  marks() { for (const [id, e] of this.els) e.classList.toggle("sel", this.sel.has(id)); phoneBar(); }
  // those picked, each with what is under it, in the page's order
  whole(ids = [...this.sel]) { const out = new Set(); for (const id of ids) { const i = this.at(id); if (i < 0) continue; for (let j = i; j < this.end(i); j++) out.add(this.blocks[j].id); } return this.blocks.filter((b) => out.has(b.id)); }

  // ---- what a person does to blocks ----
  insert(after, nb, { before = false } = {}) {
    const a = this.get(after);
    if (a?.col && !nb.col) nb.col = a.col;
    this.edit((l) => { const i = l.findIndex((b) => b.id === after); l.splice(i < 0 ? l.length : before ? i : (nb.lv ?? 0) > (a?.lv ?? 0) ? i + 1 : this.end(i), 0, nb); if (a?.type === "toggle" && (nb.lv ?? 0) > (a.lv ?? 0)) this.set(l, a.id, { open: true }); }, { focus: { id: nb.id } });
    return nb;
  }
  remove(ids) {
    const dead = this.whole(ids), set = new Set(dead.map((b) => b.id)), i = this.at(dead[0]?.id);
    const prev = this.seen().filter((b) => !set.has(b.id)), k = prev.filter((b) => this.at(b.id) < i).at(-1) ?? prev[0];
    this.edit((l) => { for (let j = l.length - 1; j >= 0; j--) if (set.has(l[j].id)) l.splice(j, 1); if (!l.length) l.push(block("text")); }, { focus: k && TEXTY.has(k.type) ? { id: k.id, at: "end" } : undefined });
    if (!k) this.focus(this.blocks[0].id);
    // the pages whose lines went are in the trash, and say so
    const subs = dead.filter((b) => b.type === "page" && find(b.page)?.parent === this.page.id);
    if (subs.length) { const u = undoStack.pop(); const to = (t) => () => { subs.forEach((b) => { find(b.page).trash = t; }); changed("tree"); }; to(TODAY)(); did(() => { to(null)(); u.undo(); }, () => { u.redo(); to(TODAY)(); }); toast(`"${find(subs[0].page).title || "Untitled"}" is in the trash`, "Undo", undoLast); }
  }
  double(ids) { const src = this.whole(ids), copy = cloneBlocks(src).map((c, i) => ({ ...c, col: src[i].col })), last = this.at(src.at(-1).id); this.edit((l) => l.splice(last + 1, 0, ...copy)); this.pick(copy.map((b) => b.id)); }
  shift(ids, d) {
    const w = this.whole(ids), i = this.at(w[0].id), p = this.blocks[i - 1];
    const max = p && (p.col?.g ?? null) === (w[0].col?.g ?? null) && (p.col?.i ?? 0) === (w[0].col?.i ?? 0) ? (p.lv ?? 0) + 1 : 0;
    const lv = clamp((w[0].lv ?? 0) + d, 0, max), k = lv - (w[0].lv ?? 0);
    if (!k) return;
    const f = this.where();
    this.edit((l) => { for (const b of w) this.set(l, b.id, { lv: Math.max(0, (b.lv ?? 0) + k) }); if (d > 0) for (let j = i - 1; j >= 0; j--) if ((l[j].lv ?? 0) === lv - 1) { if (l[j].type === "toggle") l[j] = { ...l[j], open: true }; break; } }, { focus: f && { id: f.id, at: f.s } });
    if (!f) this.pick(ids);
  }
  nudge(ids, d) {
    const w = this.whole(ids), a = this.at(w[0].id), z = this.at(w.at(-1).id) + 1, l = this.blocks, f = this.where();
    let to;
    if (d < 0) { if (a === 0) return; to = a - 1; while (to > 0 && (l[to].lv ?? 0) > (w[0].lv ?? 0)) to--; } else { if (z >= l.length) return; to = this.end(z); }
    const lead = d < 0 ? l[to] : l[to - 1];
    this.edit((x) => { const m = x.splice(a, z - a).map((b) => ({ ...b, col: lead.col })); x.splice(d < 0 ? to : to - (z - a), 0, ...m); }, { focus: f && { id: f.id, at: f.s } });
    if (!f) this.pick(ids);
  }
  // `at`: { id, side: "above" | "below" | "left" | "right", lv }
  moveTo(ids, at) {
    const w = this.whole(ids), set = new Set(w.map((b) => b.id));
    if (set.has(at.id)) return;
    const d = (at.lv ?? 0) - (w[0].lv ?? 0);
    this.edit((l) => {
      for (let j = l.length - 1; j >= 0; j--) if (set.has(l[j].id)) l.splice(j, 1);
      const i = l.findIndex((b) => b.id === at.id), t = l[i];
      if (at.side === "left" || at.side === "right") {
        if (t.col) { // one more column in that row
          const n = t.col.i + (at.side === "right" ? 1 : 0), g = t.col.g;
          l.forEach((b, k) => { if (b.col?.g === g && b.col.i >= n) l[k] = { ...b, col: { g, i: b.col.i + 1 } }; });
          const m = w.map((b) => ({ ...b, lv: Math.max(0, (b.lv ?? 0) - (w[0].lv ?? 0)), col: { g, i: n } }));
          let k = l.findIndex((b) => b.col?.g === g && b.col.i > n);
          if (k < 0) k = l.findLastIndex((b) => b.col?.g === g) + 1;
          l.splice(k, 0, ...m);
          if (this.page.widths) delete this.page.widths[g];
        } else {
          const g = uid(); let z = i + 1; while (z < l.length && (l[z].lv ?? 0) > (t.lv ?? 0) && !l[z].col) z++;
          const own = l.splice(i, z - i).map((b) => ({ ...b, lv: (b.lv ?? 0) - (t.lv ?? 0), col: { g, i: at.side === "left" ? 1 : 0 } }));
          const m = w.map((b) => ({ ...b, lv: (b.lv ?? 0) - (w[0].lv ?? 0), col: { g, i: at.side === "left" ? 0 : 1 } }));
          l.splice(i, 0, ...(at.side === "left" ? [...m, ...own] : [...own, ...m]));
        }
        return;
      }
      let k = i;
      if (at.side === "below") { k = i + 1; if ((at.lv ?? 0) <= (t.lv ?? 0)) while (k < l.length && (l[k].lv ?? 0) > (at.lv ?? 0) && l[k].col?.g === t.col?.g && l[k].col?.i === t.col?.i) k++; else if (t.type === "toggle") l[i] = { ...t, open: true }; }
      l.splice(k, 0, ...w.map((b) => ({ ...b, lv: Math.max(0, (b.lv ?? 0) + d), col: at.out ? undefined : t.col })));
    });
    this.pick(ids);
  }
  // into another page, at its end
  send(ids, to) {
    const w = this.whole(ids), t = find(to), here = this.page, a = here.blocks, b = t.blocks, d = w[0].lv ?? 0, set = new Set(w.map((x) => x.id));
    const sub = w.filter((x) => x.type === "page" && find(x.page)?.parent === here.id).map((x) => find(x.page)).filter((n) => !isUnder(to, n.id));
    const go = () => { here.blocks = normal(a.filter((x) => !set.has(x.id))); if (!here.blocks.length) here.blocks = [block("text")]; t.blocks = [...b, ...w.map((x) => ({ ...x, lv: (x.lv ?? 0) - d, col: undefined }))]; sub.forEach((n) => { n.parent = to; }); changed(here.id, to, "tree"); };
    go(); did(() => { here.blocks = a; t.blocks = b; sub.forEach((n) => { n.parent = here.id; }); changed(here.id, to, "tree"); }, go);
    toast(`Moved to "${t.title || "Untitled"}"`, "Undo", undoLast);
  }
  turn(ids, type) {
    const list = this.whole(ids).filter((b) => ids.includes(b.id));
    if (type === "page") {
      // each becomes a page of its own, with what stood under it inside
      const made = [];
      this.edit((l) => { for (const b of list) { const i = l.findIndex((x) => x.id === b.id); if (i < 0 || b.type === "page") continue; const under = l.slice(i + 1, this.end.call({ blocks: l }, i)); const n = addPage({ title: plain(b.text), parent: this.page.id, section: this.page.section, blocks: under.map((x) => ({ ...x, lv: (x.lv ?? 0) - (b.lv ?? 0) - 1, col: undefined })) }); made.push(n); l.splice(i, 1 + under.length, { id: b.id, type: "page", page: n.id, lv: b.lv, col: b.col, text: [] }); } });
      changed("tree");
      return;
    }
    const f = this.where();
    this.edit((l) => { for (const b of list) if (TEXTY.has(b.type) && type !== b.type) this.set(l, b.id, { type, ...(type === "toggle" ? { open: true } : {}), ...(type === "code" ? { text: T(raw(b.text)), lang: b.lang ?? "Plain" } : {}) }); }, { focus: f && { id: f.id, at: f.s, to: f.e } });
    if (!f) this.pick(ids);
  }
  // a kind from the menu, put where the line is (or under it, when it has words)
  async make2(kind, id, anchor) {
    const b = this.get(id);
    if (!b) return;
    if (kind.startsWith("@")) { later(() => inlinePick(this, id, kind)); return; }
    const empty = b.type === "text" && !len(b.text), base = { lv: b.lv, col: b.col };
    if (TEXTY.has(kind)) { if (empty || kind !== "text") { this.edit((l) => this.set(l, id, { type: kind, ...(kind === "toggle" ? { open: true } : {}), ...(kind === "callout" ? { icon: "💡", tone: "grey" } : {}) }), { focus: { id, at: "end" } }); } else this.insert(id, block("text", "", base)); return; }
    const put = (nb, focus) => {
      const all = [nb].flat().map((x) => ({ ...base, ...x }));
      const next = block("text", "", base);
      this.edit((l) => { const i = l.findIndex((x) => x.id === id), last = i === l.length - 1; if (empty) l.splice(i, 1, ...all); else l.splice(this.end(i), 0, ...all); if (last || focus === "next") { const k = l.findIndex((x) => x.id === all.at(-1).id); if (!l[k + 1]) l.splice(k + 1, 0, next); } });
      return all[0];
    };
    if (kind === "page") { const n = addPage({ parent: this.page.id, section: this.page.section }); put(block("page", "", { page: n.id })); const u = undoStack.pop(); did(() => { n.trash = TODAY; u.undo(); changed("tree"); }, () => { n.trash = null; u.redo(); changed("tree"); }); changed("tree"); openPage(n.id, { title: true }); return; }
    if (kind === "divider") { const d = put(block("divider"), "next"), nx = this.blocks.slice(this.at(d.id)).find((x) => TEXTY.has(x.type)); if (nx) this.focus(nx.id); return; }
    if (kind === "table") { const t = put(block("table", "", { head: true, rows: Array.from({ length: 3 }, () => [[], [], []]) })); later(() => this.els.get(t.id)?.querySelector("[contenteditable]")?.focus()); return; }
    if (kind.startsWith("cols")) { const g = uid(), n = Number(kind[4]), l = Array.from({ length: n }, (_, i) => block("text", "", { col: { g, i }, lv: 0 })); put(l); this.focus(l[0].id); return; }
    if (kind === "toc" || kind === "crumb") { put(block(kind)); return; }
    if (kind === "linked") { menu(anchor ?? caretAnchor(this, id), [...dbs.values()].filter((d) => !gone(find(d.id))).map((d) => ({ label: find(d.id).title || "Untitled", glyph: find(d.id).icon, run: () => { const v = newView("table"); editDb(d, (x) => { x.views.push({ ...v, away: this.page.id }); }); put(block("db", "", { db: d.id, view: v.id, views: [v.id], linked: true })); } })), { find: "Which database?" }); return; }
    if (kind.startsWith("db-")) {
      const type = kind.slice(3), day = uid(), st = uid();
      const cols = [{ id: "name", name: "Name", type: "title" }, ...(type === "calendar" || type === "timeline" ? [{ id: day, name: "Date", type: "date" }] : type === "board" ? [{ id: st, name: "Status", type: "status", options: statusOptions() }] : [{ id: uid(), name: "Tags", type: "multi", options: [] }])];
      const d = makeDb({ parent: this.page.id, section: this.page.section }, cols, [newView(type, { ...(type === "board" ? { group: st } : {}), ...(type === "calendar" || type === "timeline" ? { date: day } : {}) })]);
      if (type === "table") for (let i = 0; i < 3; i++) d.rows.push(addPage({ kind: "row", db: d.id, cells: {}, no: i + 1, made: TODAY, section: this.page.section }).id);
      const x = put(block("db", "", { db: d.id, view: d.views[0].id, views: d.views.map((v) => v.id) }));
      changed("tree"); later(() => this.els.get(x.id)?.querySelector(".dbt")?.focus()); return;
    }
    // files: chosen in place, at the line
    mediaPicker(anchor ?? caretAnchor(this, id), kind, (m) => put(block(m.type, "", m)));
  }

  // ---- keys and typing ----
  listen() {
    const R = this.root;
    R.addEventListener("input", (e) => { const t = e.target.closest(".txt"); if (t) this.typed(t, e); });
    R.addEventListener("beforeinput", (e) => { if (e.inputType === "historyUndo" || e.inputType === "historyRedo") { e.preventDefault(); (e.inputType === "historyUndo" ? undoLast : redoLast)(); } });
    R.addEventListener("compositionstart", () => { this.composing = true; });
    R.addEventListener("compositionend", (e) => { this.composing = false; const t = e.target.closest(".txt"); if (t) this.typed(t, e); });
    R.addEventListener("keydown", (e) => this.key(e));
    R.addEventListener("paste", (e) => this.paste(e));
    R.addEventListener("copy", (e) => this.copy(e));
    R.addEventListener("cut", (e) => { if (this.sel.size) { this.copy(e); this.remove([...this.sel]); } });
    R.addEventListener("focusin", (e) => { const t = e.target.closest(".txt"); if (t) { if (this.sel.size) this.pick([]); active = this; } phoneBar(); });
    R.addEventListener("focusout", () => setTimeout(phoneBar, 30));
    R.addEventListener("click", (e) => {
      const a = e.target.closest("a[href]"), m = e.target.closest(".at-page"), c = e.target.closest("[data-cm]"), d = e.target.closest(".at-date");
      if (m) { e.preventDefault(); openPage(JSON.parse(m.dataset.at).id); }
      else if (d && !this.readonly) { const t = d.closest(".txt"), id = t.closest(".blk").dataset.id, o = JSON.parse(d.dataset.at); dayPicker(d, { a: o.d, t: o.t }, (v) => { const at = offsetIn(t, d, 0); this.edit((l) => { const b = this.get(id); this.set(l, id, { text: join(cut(b.text, 0, at), v ? [{ t: OBJ, at: { k: "date", d: v.a, t: v.t } }] : [], cut(b.text, at + 1)) }); }); }); }
      else if (a) { e.preventDefault(); linkBox(this, a); }
      else if (c && getSelection().isCollapsed) showComments(this.page, c.dataset.cm);
    });
    // pressed in one block and drawn over others: whole blocks are chosen
    R.addEventListener("pointerdown", (e) => {
      active = this;
      if (e.pointerType !== "mouse" || e.button || e.target.closest("button, input, .dbv, .colgrip, .media, .grip2, .stbl")) return;
      const from = this.blockAt(e.clientY, e.clientX);
      const t = e.target.closest(".txt");
      if (e.shiftKey && this.where() && from && this.where().id !== from.id) { e.preventDefault(); this.range(this.where().id, from.id); return; }
      if (e.shiftKey && this.sel.size && from) { e.preventDefault(); this.range(this.from, from.id); return; }
      if (this.sel.size) this.pick([]);
      let on = false;
      const move = (m) => { const b = this.blockAt(m.clientY, m.clientX); if (!b || !from) return; if (!on && (b.id === from.id || (t && Math.abs(m.clientY - e.clientY) < 8))) return; on = true; m.preventDefault(); this.range(from.id, b.id); };
      const up = () => { removeEventListener("pointermove", move); removeEventListener("pointerup", up); };
      addEventListener("pointermove", move); addEventListener("pointerup", up);
    });
    R.addEventListener("dragstart", (e) => e.preventDefault());
    R.addEventListener("pointermove", (e) => { if (e.pointerType === "mouse" && !document.body.classList.contains("dragging")) showGrip(this, this.blockAt(e.clientY, e.clientX)); });
    // files dropped from outside the window
    R.addEventListener("dragover", (e) => { if ([...e.dataTransfer.types].includes("Files")) { e.preventDefault(); const b = this.blockAt(e.clientY, e.clientX); if (b) dropLine(this, { id: b.id, side: "below", lv: b.lv ?? 0 }); } });
    R.addEventListener("dragleave", () => dropLine(null));
    R.addEventListener("drop", (e) => { if (!e.dataTransfer.files.length) return; e.preventDefault(); dropLine(null); const b = this.blockAt(e.clientY, e.clientX) ?? this.blocks.at(-1); this.files(b.id, e.dataTransfer.files); });
  }
  files(after, files) { const l = [...files].map(fileBlock); const a = this.get(after); this.edit((x) => x.splice(this.end(this.at(after)), 0, ...l.map((b) => ({ ...b, lv: a?.lv, col: a?.col })))); }
  range(a, z) { const s = this.seen(), i = s.findIndex((b) => b.id === a), j = s.findIndex((b) => b.id === z); if (i < 0 || j < 0) return; this.pick(s.slice(Math.min(i, j), Math.max(i, j) + 1).map((b) => b.id), a); this.to = z; }
  blockAt(y, x) {
    let best = null, gap = 1e9;
    for (const c of this.chunks) {
      if (!c.on) continue;
      const r = c.el.getBoundingClientRect();
      if (y < r.top - 40 || y > r.bottom + 40) continue;
      for (const b of c.list) {
        const q = this.els.get(b.id)?.getBoundingClientRect();
        if (!q || !q.height) continue;
        let d = y < q.top ? q.top - y : y > q.bottom ? y - q.bottom : 0;
        if (b.col) { const m = this.els.get(b.id).closest(".colm").getBoundingClientRect(); if (x < m.left - 40 || x > m.right + 8) d += 60; }
        if (d < gap) { gap = d; best = b; }
      }
    }
    return gap < 60 ? best : null;
  }
  typed(t, e) {
    if (this.composing) return;
    const id = t.closest(".blk").dataset.id, b = this.get(id);
    if (!b) return;
    let runs = readRuns(t), at = selIn(t)?.s ?? 0;
    if (t.childNodes.length === 1 && t.firstChild.tagName === "BR") t.replaceChildren();
    const save = (text, more = {}) => {
      const page = this.page, old = b.text, i = this.at(id), nb = { ...b, ...more, text };
      this.blocks[i] = nb; this.els.get(id).text = text;
      const c = this.chunks.find((x) => x.list.includes(b)); if (c) c.list[c.list.indexOf(b)] = nb;
      const put = (v) => () => { page.blocks = page.blocks.map((x) => (x.id === id ? { ...x, text: v } : x)); changed(page.id); later(() => editorOf(page)?.focus(id, "end")); };
      did(put(old), put(text), `type-${id}`);
      page.at = 0; page.touched = true;
    };
    if (b.type === "code") { save(runs); this.shine(this.els.get(id), { ...b, text: runs }); return; }
    const words = raw(runs), typed = e.data ?? "";
    // a line's start makes a kind
    if (b.type === "text" || (b.type === "bullet" && /^\[.?\]\s/.test(words))) {
      const m = /[\s`-]$/.test(typed || " ") && lineMd(words);
      if (m && at <= m.n) {
        const rest = cut(runs, m.n);
        save(runs);
        if (m.type === "divider") { const nx = block("text", "", { lv: b.lv, col: b.col }); this.edit((l) => { const i = this.set(l, id, { type: "divider", text: [] }); l.splice(i + 1, 0, nx); }, { focus: { id: nx.id } }); }
        else this.edit((l) => this.set(l, id, { type: m.type, text: rest, ...(m.more ?? {}), ...(m.type === "code" ? { lang: "Plain" } : {}) }), { focus: { id, at: 0 } });
        return;
      }
    }
    if (typed && "*_`~".includes(typed.at(-1))) {
      const m = inlineMd(runs, at);
      if (m) { save(runs); this.edit((l) => this.set(l, id, { text: m.runs }), { focus: { id, at: m.at } }); getSelection().collapseToEnd?.(); this.plainNext = { id, at: m.at }; return; }
    }
    // right after `code` or **bold** what follows is plain
    if (this.plainNext?.id === id && typed && at === this.plainNext.at + typed.length) { runs = join(cut(runs, 0, at - typed.length), [{ t: typed }], cut(runs, at)); paint(t, runs); selectIn(t, at); }
    this.plainNext = null;
    save(runs);
    const before = words.slice(0, at);
    if (typed === "/" && /(^|\s)\/$/.test(before)) openSlash(this, id, at - 1);
    else if (typed === "@" && /(^|[\s(])@$/.test(before)) openAt(this, id, at - 1, 1);
    else if (typed === "[" && before.endsWith("[[")) openAt(this, id, at - 2, 2);
    else if (/[a-z]/i.test(typed) && /(^|\s):[a-z]{2}$/i.test(before)) openEmoji(this, id, at - 3);
    else quick?.type(before, at);
  }
  key(e) {
    if (e.isComposing) return;
    if (this.sel.size && !e.target.closest(".txt, input")) { this.pickKey(e); return; }
    const t = e.target.closest(".txt");
    if (!t) return;
    if (quick?.ed === this && quick.key(e)) return;
    const id = t.closest(".blk").dataset.id, b = this.get(id), i = this.at(id), s = selIn(t) ?? { s: 0, e: 0 }, n = len(b.text), one = s.s === s.e;
    const stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (mod(e) && !e.altKey) {
      const k = e.key.toLowerCase();
      const mark = !e.shiftKey ? { b: "b", i: "i", u: "u", e: "c" }[k] : { s: "s", x: "s" }[k];
      if (mark) { stop(); this.mark(mark); return; }
      if (k === "k" && !e.shiftKey && !one) { stop(); linkBox(this); return; }
      if (k === "m" && e.shiftKey) { stop(); newComment(this); return; }
      if (k === "h" && e.shiftKey) { stop(); if (lastColor) this.mark(...lastColor); return; }
      if (k === "a") { if (s.s === 0 && s.e === n) { stop(); this.pick([id], id); } return; }
      if (k === "/") { stop(); blockMenu(this, [id], t); return; }
      if (k === "enter") { stop(); if (b.type === "todo") this.prop(id, { checked: !b.checked }); else if (b.type === "toggle") this.fold(id); this.focus(id, s.s); return; }
    }
    if (blockKeys(this, e, [id])) return;
    if (e.key === "Escape") { stop(); this.pick([id], id); return; }
    if (e.key === "Enter" && e.shiftKey && b.type !== "code") { stop(); this.put([{ t: "\n" }]); return; }
    if (e.key === "Enter") {
      stop();
      if (b.type === "code") { const pad = /[^\n]*$/.exec(raw(b.text).slice(0, s.s))[0].match(/^\s*/)[0]; this.put([{ t: `\n${pad}` }]); return; }
      if (!n && b.type !== "text") { if ((b.lv ?? 0) > 0 && LISTY.has(b.type)) this.shift([id], -1); else this.edit((l) => this.set(l, id, { type: "text" }), { focus: { id } }); return; }
      const head = cut(b.text, 0, s.s), tail = cut(b.text, s.e), same = LISTY.has(b.type);
      if (s.s === 0 && n && one) { this.insert(id, block(same ? b.type : "text", "", { lv: b.lv, col: b.col }), { before: true }); this.focus(id, 0); return; }
      const inside = b.type === "toggle" && b.open, nb = block(inside ? "text" : same ? b.type : "text", tail, { lv: (b.lv ?? 0) + (inside ? 1 : 0), col: b.col, ...(b.type === "toggle" && !inside ? { open: false } : {}) });
      this.edit((l) => { this.set(l, id, { text: head }); l.splice(b.type === "toggle" && !b.open ? this.end(i) : i + 1, 0, nb); }, { focus: { id: nb.id } });
      return;
    }
    if (e.key === "Tab" && !quick) { stop(); if (b.type === "code") { if (!e.shiftKey) this.put([{ t: "  " }]); } else this.shift([id], e.shiftKey ? -1 : 1); return; }
    if (e.key === "Backspace" && one && s.s === 0) {
      stop();
      if (b.type !== "text") { this.edit((l) => this.set(l, id, { type: "text" }), { focus: { id } }); return; }
      if (b.lv) { this.shift([id], -1); return; }
      const p = this.seen()[this.seen().indexOf(b) - 1];
      if (!p) { if (n) titleFocus(this); return; }
      if (!TEXTY.has(p.type)) { if (!n) { const u = p.id; this.edit((l) => l.splice(i, 1)); this.pick([u], u); } else this.pick([p.id], p.id); return; }
      if (!n && this.end(i) === i + 1) { this.edit((l) => l.splice(i, 1), { focus: { id: p.id, at: "end" } }); return; }
      const at = len(p.text);
      this.edit((l) => { this.set(l, p.id, { text: join(p.text, b.text) }); l.splice(l.findIndex((x) => x.id === id), 1); }, { focus: { id: p.id, at } });
      return;
    }
    if (e.key === "Delete" && one && s.s === n) { const q = this.seen()[this.seen().indexOf(b) + 1]; if (q && TEXTY.has(q.type)) { stop(); this.edit((l) => { this.set(l, id, { text: join(b.text, q.text) }); l.splice(l.findIndex((x) => x.id === q.id), 1); }, { focus: { id, at: n } }); } return; }
    if ((e.key === "ArrowUp" || e.key === "ArrowDown") && !e.altKey && !mod(e)) {
      const up = e.key === "ArrowUp";
      if (!(up ? onFirstLine(t) : onLastLine(t))) return;
      if (e.shiftKey) { if (!one || !n) { stop(); const l = this.seen(), k = l.indexOf(b); this.range(id, (l[k + (up ? -1 : 1)] ?? b).id); } return; }
      stop(); this.step(id, up, caretRect(t).left);
      return;
    }
    if (e.key === "ArrowLeft" && one && s.s === 0 && !e.shiftKey) { const p = this.seen()[this.seen().indexOf(b) - 1]; stop(); if (p) this.focus(p.id, "end"); else titleFocus(this); }
    if (e.key === "ArrowRight" && one && s.s === n && !e.shiftKey) { const q = this.seen()[this.seen().indexOf(b) + 1]; if (q) { stop(); this.focus(q.id, 0); } }
  }
  step(id, up, x) {
    const l = this.seen(), n = l[l.findIndex((b) => b.id === id) + (up ? -1 : 1)];
    if (!n) { if (up) titleFocus(this); return; }
    this.focus(n.id, up ? "end" : 0);
    const t = this.txt(n.id);
    if (!t || !len(n.text)) return;
    const c = caretRect(t), y = c.top + c.height / 2;
    const p = document.caretRangeFromPoint?.(x, y) ?? (() => { const q = document.caretPositionFromPoint?.(x, y); if (!q) return null; const r = document.createRange(); r.setStart(q.offsetNode, q.offset); return r; })();
    if (p && t.contains(p.startContainer)) selectIn(t, offsetIn(t, p.startContainer, p.startOffset));
  }
  pickKey(e) {
    const l = this.seen(), ids = [...this.sel], stop = () => { e.preventDefault(); e.stopPropagation(); };
    if (e.key === "ArrowUp" || e.key === "ArrowDown") {
      if (mod(e) && e.shiftKey) { stop(); this.nudge(ids, e.key === "ArrowUp" ? -1 : 1); return; }
      stop(); const d = e.key === "ArrowUp" ? -1 : 1, i = l.findIndex((b) => b.id === (e.shiftKey ? this.to ?? ids.at(-1) : d < 0 ? ids[0] : ids.at(-1))), n = l[i + d];
      if (!n) return;
      if (e.shiftKey) this.range(this.from ?? ids[0], n.id); else { this.pick([n.id], n.id); this.to = n.id; }
      this.els.get(n.id)?.scrollIntoView({ block: "nearest" });
    } else if (e.key === "Enter" && !mod(e)) { stop(); const b = this.get(ids[0]); if (TEXTY.has(b.type)) this.focus(b.id, "end"); else if (b.type === "page") openPage(b.page); else this.insert(b.id, block("text", "", { lv: b.lv, col: b.col })); }
    else if (e.key === "Backspace" || e.key === "Delete") { stop(); this.remove(ids); }
    else if (e.key === "Escape") { stop(); this.pick([]); this.root.blur(); }
    else if (e.key === "Tab") { stop(); this.shift(ids, e.shiftKey ? -1 : 1); }
    else if (mod(e) && e.key.toLowerCase() === "a") { stop(); this.pick(l.map((b) => b.id), l[0].id); }
    else if (mod(e) && e.key === "/") { stop(); blockMenu(this, ids, this.els.get(ids[0])); }
    else if (mod(e) && e.key === "Enter") { stop(); this.edit((x) => ids.forEach((id) => { const b = this.get(id); if (b.type === "todo") this.set(x, id, { checked: !b.checked }); if (b.type === "toggle") this.set(x, id, { open: !b.open }); })); this.pick(ids); }
    else blockKeys(this, e, ids);
  }
  // runs put in at the cursor, over what is selected
  put(runs, where = this.where()) {
    if (!where) return;
    const b = this.get(where.id), n = len(runs);
    this.edit((l) => this.set(l, b.id, { text: join(cut(b.text, 0, where.s), runs, cut(b.text, where.e)) }), { focus: { id: b.id, at: where.s + n } });
  }
  mark(key, val = true) {
    const w = this.where() ?? this.kept;
    if (!w) return;
    if (w.s === w.e) return;
    const b = this.get(w.id), off = val === true ? hasMark(b.text, w.s, w.e, key) : false;
    this.edit((l) => this.set(l, w.id, { text: markRange(b.text, w.s, w.e, key, off ? null : val) }), { focus: { id: w.id, at: w.s, to: w.e } });
  }
  copy(e) {
    if (e.target.closest?.(".dbt")) return;
    let list = this.sel.size ? this.whole() : null;
    if (!list) { const w = this.where(); if (!w || w.s === w.e) return; const runs = cut(this.get(w.id).text, w.s, w.e); e.preventDefault(); clip = { text: plain(runs), runs }; e.clipboardData.setData("text/plain", plain(runs)); if (e.type === "cut") this.put([]); return; }
    e.preventDefault();
    const text = toMd(list);
    clip = { text, blocks: list };
    e.clipboardData.setData("text/plain", text);
  }
  paste(e) {
    if (e.target.closest(".dbt, input")) return;
    const d = e.clipboardData, text = d.getData("text/plain"), html = d.getData("text/html");
    const w = this.where(), id = w?.id ?? [...this.sel].at(-1);
    if (!id) return;
    e.preventDefault();
    if (d.files.length && !html) { this.files(id, d.files); return; }
    const b = this.get(id);
    if (b.type === "code" && w) { this.put([{ t: text }]); return; }
    if (clip?.text === text && clip.runs && w) { this.put(clip.runs); return; }
    let list = clip?.text === text && clip.blocks ? cloneBlocks(clip.blocks) : null;
    if (!list && isUrl(text) && w) {
      const u = text.trim();
      if (w.s !== w.e) { this.mark("a", u); return; }
      this.put([{ t: u, a: u }]);
      const box = this.txt(id);
      later(() => menu(() => caretRect(box), [{ label: "Keep as a link", icon: "link", run: () => this.focus(id, "end") }, { label: "Make a bookmark", icon: "bookmark", run: () => this.edit((l) => { const i = l.findIndex((x) => x.id === id), left = join(cut(this.get(id).text, 0, w.s), cut(this.get(id).text, w.s + u.length)), bm = block("bookmark", "", { ...bookmarkOf(u), lv: b.lv, col: b.col }); if (len(left)) { this.set(l, id, { text: left }); l.splice(i + 1, 0, bm); } else l.splice(i, 1, bm, block("text", "", { lv: b.lv, col: b.col })); }) }], { width: 210 }));
      return;
    }
    list ??= html ? htmlBlocks(html) : mdBlocks(text);
    if (!list.length) return;
    if (list.length === 1 && w && list[0].type === "text") { this.put(list[0].text); return; }
    list = list.map((x) => ({ ...x, lv: (x.lv ?? 0) + (b.lv ?? 0), col: x.col ?? b.col }));
    const empty = w && !len(b.text) && b.type === "text", last = list.at(-1);
    this.edit((l) => { const i = l.findIndex((x) => x.id === id); l.splice(empty ? i : this.end(i), empty ? 1 : 0, ...list); }, { focus: TEXTY.has(last.type) ? { id: last.id, at: "end" } : undefined });
  }
}
const later = (f) => requestAnimationFrame(() => requestAnimationFrame(f));
let active = null;
const put = (box, list) => { list.forEach((e, i) => { if (box.children[i] !== e) box.insertBefore(e, box.children[i] ?? null); }); while (box.children.length > list.length) box.lastChild.remove(); };
const numeral = (n, lv) => (lv % 3 === 1 ? String.fromCharCode(96 + ((n - 1) % 26) + 1) : lv % 3 === 2 ? ["i", "ii", "iii", "iv", "v", "vi", "vii", "viii", "ix", "x"][(n - 1) % 10] : String(n));
const statusOptions = () => [{ id: uid(), name: "Not started", color: "grey", group: "To do" }, { id: uid(), name: "In progress", color: "blue", group: "In progress" }, { id: uid(), name: "Done", color: "green", group: "Done" }];

// a row of columns stands together, numbered from 0, and is gone when one is left
function normal(list) {
  const groups = new Map();
  for (const b of list) if (b.col) { const g = groups.get(b.col.g) ?? new Map(); (g.get(b.col.i) ?? g.set(b.col.i, []).get(b.col.i)).push(b); groups.set(b.col.g, g); }
  const out = [], seen = new Set();
  for (const b of list) {
    if (!b.col) { out.push(b); continue; }
    if (seen.has(b.col.g)) continue;
    seen.add(b.col.g);
    const cols = [...groups.get(b.col.g).entries()].sort((x, y) => x[0] - y[0]);
    if (cols.length === 1) { out.push(...cols[0][1].map((x) => ({ ...x, col: undefined }))); continue; }
    cols.forEach(([i, l], n) => out.push(...l.map((x) => (i === n ? x : { ...x, col: { g: x.col.g, i: n } }))));
  }
  // nobody stands further in than one step past the line above
  let p = null;
  return out.map((b) => { const max = p && p.col?.g === b.col?.g && p.col?.i === b.col?.i ? (p.lv ?? 0) + 1 : 0; const r = (b.lv ?? 0) > max ? { ...b, lv: max } : b; p = r; return r; });
}

// keys that work on a line and on chosen blocks alike
function blockKeys(ed, e, ids) {
  const stop = () => { e.preventDefault(); e.stopPropagation(); return true; };
  if (mod(e) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === "d") { stop(); ed.double(ids); return true; }
  if (mod(e) && e.shiftKey && (e.key === "ArrowUp" || e.key === "ArrowDown")) { stop(); ed.nudge(ids, e.key === "ArrowUp" ? -1 : 1); return true; }
  if (mod(e) && (e.shiftKey || e.altKey) && /^Digit\d$/.test(e.code)) { const k = KINDS.find((x) => x.key === e.code.slice(5)); if (k) { stop(); ed.turn(ids, k.type); return true; } if (e.code === "Digit9") { stop(); ed.turn(ids, "page"); return true; } }
  if (mod(e) && e.altKey && e.key.toLowerCase() === "t") { stop(); const any = ed.blocks.some((b) => b.type === "toggle" && !b.open); ed.blocks = ed.blocks.map((b) => (b.type === "toggle" ? { ...b, open: any } : b)); ed.draw(); return true; }
  return false;
}

// ---- "/", "@" and ":" : a menu beside the line while the typing goes on ----
let quick = null;
function openQuick(ed, id, from, items, { width = 300, foot } = {}) {
  quick?.close();
  const box = ed.txt(id);
  let q = "";
  const r = document.createRange(); r.setStart(...spot(box, from)); r.setEnd(...spot(box, from + 1));
  const rect = r.getBoundingClientRect();
  const m = menu(() => { const n = document.createRange(); if (!box.isConnected) return rect; n.setStart(...spot(box, from)); n.collapse(true); const c = n.getClientRects()[0]; return c ?? rect; }, (x) => items(x, () => take()), { passive: true, width, foot, onclose: () => { quick = null; } });
  // what was typed for the menu goes when something is chosen
  const take = () => { const b = ed.get(id), end = from + q.length + skip; ed.edit((l) => ed.set(l, id, { text: join(cut(b.text, 0, from), cut(b.text, end)) }), { focus: { id, at: from } }); };
  let skip = 1;
  quick = { ed, take, close: () => { m.close(); quick = null; }, key: (e) => { if (["ArrowLeft", "ArrowRight", "Home", "End"].includes(e.key)) { m.close(); return false; } return m.key(e); },
    type(before, at) { if (at <= from) { m.close(); return; } q = before.slice(from + skip, at); if (/\n/.test(q) || q.length > 40 || (!m.find(q) && /\s/.test(q)) || (!m.find(q) && q.length > 12)) m.close(); }, skip: (n) => { skip = n; } };
  m.find("");
  return quick;
}
const slashItems = (run) => (q) => {
  const hit = q.trim().toLowerCase();
  const out = KINDS.filter((k) => !hit || (!k.head && `${k.label} ${k.words}`.toLowerCase().split(/\s+/).some((w) => w.startsWith(hit)) || (!k.head && k.label.toLowerCase().includes(hit)))).map((k) => (k.head ? k : { ...k, run: () => run(k.type) }));
  if (hit) out.sort((a, b) => score(b, hit) - score(a, hit));
  if (hit.length > 2) for (const c of COLORS) if (c.startsWith(hit)) out.push({ label: `${cap(c)} text`, swatch: `fg-${c}`, letter: "A", run: () => run(`fg:${c}`) }, { label: `${cap(c)} background`, swatch: `bg-${c}`, run: () => run(`bg:${c}`) });
  return out;
};
const score = (k, q) => (k.label.toLowerCase().startsWith(q) ? 3 : 0) + (k.words?.split(" ")[0].startsWith(q) ? 1 : 0) + (k.words?.split(" ").includes(q) ? 1 : 0);
function openSlash(ed, id, from) {
  const run = (kind) => { const c = /^(fg|bg):(.+)$/.exec(kind); if (c) ed.edit((l) => ed.set(l, id, { fg: undefined, bg: undefined, [c[1]]: c[2] }), { focus: { id, at: from } }); else ed.make2(kind, id); };
  openQuick(ed, id, from, (q, take) => slashItems((k) => { take(); run(k); })(q));
}
const atItems = (ed, take, put) => (q) => {
  const w = q.toLowerCase().trim(), out = [], d = readDay(w);
  const days = w ? (d ? [d] : []) : [TODAY, addDays(TODAY, 1)];
  const people = Object.entries(PEOPLE).filter(([, p]) => p.name.toLowerCase().includes(w));
  const pg = [...pages.values()].filter((n) => !gone(n) && n !== ed.page && n.id !== ed.page.id && (n.title || "").toLowerCase().includes(w)).sort((a, b) => (a.kind === "row") - (b.kind === "row") || a.at - b.at).slice(0, 6);
  if (days.length) out.push({ head: "Date" }, ...days.map((x) => ({ label: sayDay(x), value: sayDay(x, { near: false }), icon: "calendar", run: () => put({ k: "date", d: x }) })));
  if (people.length) out.push({ head: "People" }, ...people.map(([id, p]) => ({ label: p.name, icon: "person", run: () => put({ k: "person", id }) })));
  if (pg.length) out.push({ head: "Pages" }, ...pg.map((n) => ({ label: n.title || "Untitled", glyph: n.icon || undefined, icon: n.icon ? undefined : n.kind === "db" ? "table" : "file", note: pathOf(n).map((x) => x.title || "Untitled").join(" / ") || undefined, run: () => put({ k: "page", id: n.id }) })));
  if (w) out.push({ line: true }, { label: `New page "${q.trim()}" inside this one`, icon: "plus", run: () => { const n = addPage({ title: q.trim(), parent: ed.page.id, section: ed.page.section }); changed("tree"); put({ k: "page", id: n.id }); } });
  return out;
};
function openAt(ed, id, from, skip) {
  const k = openQuick(ed, id, from, (q, take) => atItems(ed, take, (at) => { take(); ed.put([{ t: OBJ, at }, { t: " " }]); })(q));
  k.skip(skip);
}
function openEmoji(ed, id, from) { const k = openQuick(ed, id, from, (q, take) => (q ? EMOJI.filter(([, w]) => w.split(" ").some((x) => x.startsWith(q.toLowerCase()))).slice(0, 8).map(([g, w]) => ({ label: w.split(" ")[0], glyph: g, run: () => { take(); ed.put([{ t: g }]); } })) : []), { width: 200 }); k.type(raw(ed.get(id).text).slice(0, from + 3), from + 3); }
const caretAnchor = (ed, id) => { const e = ed.els.get(id); const r = e?.getBoundingClientRect(); return () => (e?.isConnected ? e.getBoundingClientRect() : r); };
function inlinePick(ed, id, kind) {
  const w = ed.where() ?? { id, s: len(ed.get(id).text), e: len(ed.get(id).text) }, box = ed.txt(id), c = caretRect(box);
  const put = (at) => ed.put([{ t: OBJ, at }, { t: " " }], w);
  if (kind === "@date") { let done = false; dayPicker(c, null, (v) => { if (v && !done) { done = true; closePops(); put({ k: "date", d: v.a, t: v.t }); } }); }
  else if (kind === "@emoji") emojiPicker(c, (g) => ed.put([{ t: g }], w));
  else menu(c, (q) => atItems(ed, () => {}, put)(q).filter((x) => (kind === "@person" ? x.icon === "person" : x.glyph || ["table", "file", "plus"].includes(x.icon))), { find: kind === "@person" ? "Who?" : "Which page?", width: 280 });
}

// ---- the handle and "+" at the left of the block under the mouse ----
let grip = null;
function showGrip(ed, b) {
  if (phone() || ed.page.locked || (grip?.id === b?.id && grip?.ed === ed && grip.el.isConnected)) return;
  if (grip && pops.length && grip.busy) return;
  grip?.el.remove(); grip = null;
  if (!b) return;
  const e = ed.els.get(b.id), t = ed.txt(b.id);
  if (!e) return;
  const ids = () => (ed.sel.has(b.id) ? [...ed.sel] : [b.id]);
  const g = el("div", { className: "grip2", contentEditable: "false" },
    el("button", { type: "button", tabIndex: -1, ariaLabel: "Add below", title: "Click to add below, Alt-click above", onclick: (ev) => { const nb = block("text", "", { lv: b.lv, col: b.col }); if (b.type === "text" && !len(ed.get(b.id).text)) { ed.focus(b.id); addMenu(ed, b.id, ev.currentTarget); } else { ed.insert(b.id, nb, { before: ev.altKey }); addMenu(ed, nb.id); } } }, icon("plus", 16)),
    el("button", { type: "button", tabIndex: -1, className: "hold", ariaLabel: "Move or change", title: "Drag to move, click for the menu", onclick: () => { ed.pick(ids(), b.id); grip.busy = true; blockMenu(ed, ids(), g.lastChild); }, onpointerdown: (ev) => { ev.preventDefault(); dragBlocks(ed, ids(), ev); } }, icon("grip", 16)));
  const line = t ? (parseFloat(getComputedStyle(t).lineHeight) || 24) + 2 * (parseFloat(getComputedStyle(e.firstChild).paddingTop) || 0) : 28;
  g.style.top = `${b.type === "callout" ? 10 : b.type === "code" ? 6 : Math.max(0, (line - 26) / 2)}px`;
  e.append(g);
  grip = { ed, id: b.id, el: g };
}
function addMenu(ed, id, anchor) { later(() => { const x = ed.els.get(id); if (x) menu(anchor ?? x.getBoundingClientRect(), (q) => slashItems((k) => ed.make2(k, id))(q).filter((k) => !k.swatch), { find: "Find a kind of block", width: 300 }); }); }

let line = null;
function dropLine(ed, at) {
  line?.remove(); line = null;
  $$(".into").forEach((x) => x.classList.remove("into"));
  if (!ed || !at) return;
  const e = ed.els.get(at.id);
  if (at.side === "into") { e.classList.add("into"); return; }
  line = el("div", { className: `dropline ${at.side}` });
  if (at.side === "above" || at.side === "below") line.style.left = `${((at.lv ?? 0) - (ed.get(at.id).lv ?? 0)) * 26}px`;
  e.append(line);
}
// where a pointer would put what it carries
function dropAt(ed, m, set) {
  const b = ed.blockAt(m.clientY, m.clientX);
  if (!b || set.has(b.id)) return null;
  const e = ed.els.get(b.id), r = e.getBoundingClientRect(), side = m.clientY < r.top + r.height / 2 ? "above" : "below", lv = b.lv ?? 0;
  if (b.type === "page" && m.clientY > r.top + r.height * .25 && m.clientY < r.bottom - r.height * .25 && m.clientX > r.left && m.clientX < r.right) return { id: b.id, side: "into" };
  if (!phone() && !lv && m.clientY > r.top - 4 && m.clientY < r.bottom + 4) {
    const edge = Math.min(70, r.width * .15), n = b.col ? new Set(ed.blocks.filter((x) => x.col?.g === b.col.g).map((x) => x.col.i)).size : 1;
    if (n < 5) { if (m.clientX > r.right - edge) return { id: b.id, side: "right" }; if (m.clientX < r.left - 14 && (!b.col || b.col.i === 0)) return { id: b.id, side: "left" }; }
  }
  if (side === "below") { const deeper = m.clientX > r.left + lv * 26 + 52; const l = ed.blocks, i = l.indexOf(b), kid = b.type !== "toggle" || b.open ? (l[i + 1]?.lv ?? 0) > lv : false; return { id: b.id, side, lv: (deeper && (LISTY.has(b.type) || b.type === "text")) || kid ? lv + 1 : lv }; }
  return { id: b.id, side, lv };
}
function dragBlocks(ed, ids, ev) {
  let g = null, at = null, side = null;
  const set = new Set(ed.whole(ids).map((b) => b.id));
  drag(ev, { scroller: ed.scroller,
    start: (m) => { const b = ed.get(ids[0]); g = ghost(ids.length > 1 ? `${ids.length} blocks` : plain(b.text) || find(b.page ?? b.db)?.title || kindOf(b.type)?.label || "Block", m); ed.pick(ids, ids[0]); ed.root.classList.add("moving"); },
    move: (m) => {
      g.to(m);
      const pt = document.elementFromPoint(m.clientX, m.clientY)?.closest(".pt");
      $$(".pt.over").forEach((x) => x.classList.remove("over"));
      side = pt && find(pt.dataset.id)?.kind === "page" && pt.dataset.id !== ed.page.id ? pt.dataset.id : null;
      if (side) { pt.classList.add("over"); at = null; dropLine(null); return; }
      at = dropAt(ed, m, set); dropLine(ed, at);
    },
    end: (m) => { g.gone(); ed.root.classList.remove("moving"); dropLine(null); $$(".pt.over").forEach((x) => x.classList.remove("over")); if (side) ed.send(ids, side); else if (at?.side === "into") ed.send(ids, ed.get(at.id).page); else if (at) { if (m.altKey) { ed.double(ids); ids = [...ed.sel].filter((id) => ed.get(id)); } ed.moveTo(ids, at); } },
    cancel: () => { g?.gone(); ed.root.classList.remove("moving"); dropLine(null); } });
}

// what can be done to chosen blocks
const colorItems = (now, run) => [{ head: "Text" }, { label: "Default", swatch: "fg-none", letter: "A", check: !now.fg, run: () => run("fg", null) }, ...COLORS.map((c) => ({ label: cap(c), swatch: `fg-${c}`, letter: "A", check: now.fg === c, run: () => run("fg", c) })), { head: "Background" }, { label: "Default", swatch: "bg-none", check: !now.bg, run: () => run("bg", null) }, ...COLORS.map((c) => ({ label: cap(c), swatch: `bg-${c}`, words: "background", check: now.bg === c, run: () => run("bg", c) }))];
function pageItems(run, not = new Set()) { return [...pages.values()].filter((n) => n.kind === "page" && !gone(n) && !not.has(n.id)).map((n) => ({ label: n.title || "Untitled", glyph: n.icon || undefined, icon: n.icon ? undefined : "file", note: pathOf(n).map((x) => x.title).join(" / ") || undefined, run: () => run(n.id) })); }
function blockMenu(ed, ids, anchor) {
  const b = ed.get(ids[0]), texty = ids.some((id) => TEXTY.has(ed.get(id)?.type));
  menu(anchor, [
    b.type === "page" ? { label: "Open", icon: "open", hint: "Ctrl+Enter", run: () => openPage(b.page) } : null,
    b.type === "callout" ? { label: "Callout colour", icon: "color", sub: ["grey", "blue", "green", "yellow", "red", "purple"].map((c) => ({ label: cap(c), swatch: `bg-${c}`, check: (b.tone ?? "grey") === c, run: () => ed.prop(b.id, { tone: c }) })) } : null,
    texty ? { label: "Turn into", icon: "turn", sub: TURN.map((t) => { const k = kindOf(t); return { label: k.label, icon: k.icon, words: k.words, check: ids.length === 1 && b.type === t, run: () => ed.turn(ids, t) }; }) } : null,
    texty ? { label: "Colour", icon: "color", width: 200, sub: colorItems(b, (k, c) => { lastColor = c ? [k, c] : null; ed.edit((l) => ids.forEach((id) => ed.set(l, id, { [k]: c ?? undefined }))); ed.pick(ids); }) } : null,
    b.type === "db" ? { label: "Open as a page", icon: "expand", run: () => openPage(b.db) } : null,
    { line: true },
    { label: "Duplicate", icon: "copy", hint: "Ctrl+D", run: () => ed.double(ids) },
    { label: "Copy link", icon: "link", run: () => toast("Link copied") },
    { label: "Move to", icon: "move", find: "Which page?", width: 280, sub: pageItems((to) => ed.send(ids, to), new Set([ed.page.id, b.page])) },
    { label: "Comment", icon: "comment", hint: "Ctrl+Shift+M", run: () => newComment(ed, b) },
    { line: true },
    { label: "Delete", icon: "trash", hint: "Del", danger: true, run: () => ed.remove(ids) },
  ], { find: "Find an action", width: 250, onclose: () => { if (grip) grip.busy = false; } });
}

// ---- the bar over selected words ----
let bar = null;
function hideBar() { bar?.el.remove(); bar = null; }
function markButtons(ed, w) {
  const b = ed.get(w.id), on = (k) => hasMark(b.text, w.s, w.e, k);
  const B = (name, label, key, run, text) => el("button", { type: "button", className: `ib${on(key) ? " on" : ""}`, ariaPressed: String(on(key)), ariaLabel: label, title: label, onmousedown: (e) => e.preventDefault(), onclick: run ?? (() => ed.mark(key)) }, text ? el("span", { className: `mk m-${key}`, text }) : icon(name, 16));
  return [B("", keyName("Bold  Ctrl+B"), "b", null, "B"), B("", keyName("Italic  Ctrl+I"), "i", null, "i"), B("", keyName("Underline  Ctrl+U"), "u", null, "U"), B("", keyName("Strike  Ctrl+Shift+S"), "s", null, "S"), B("code", keyName("Code  Ctrl+E"), "c"), B("link", keyName("Link  Ctrl+K"), "a", () => linkBox(ed)),
    el("button", { type: "button", className: "ib", ariaLabel: "Colour", title: "Colour", onmousedown: (e) => e.preventDefault(), onclick: (e) => { ed.kept = w; const c = cut(b.text, w.s, w.e)[0] ?? {}; menu(e.currentTarget, colorItems(c, (k, v) => { lastColor = [k, v]; ed.focus(w.id, w.s, w.e); ed.mark(k, v); }), { width: 200 }); } }, el("span", { className: `mk swA fg-${cut(b.text, w.s, w.e)[0]?.fg ?? "none"}`, text: "A" }))];
}
function drawBar() {
  const s = getSelection(), t = s.rangeCount && !s.isCollapsed ? s.anchorNode?.parentElement?.closest?.(".txt") ?? (s.anchorNode?.closest?.(".txt")) : null;
  const ed = t && [main?.ed, peek?.ed].find((x) => x && !x.readonly && x.root.contains(t));
  const w = ed && ed.where();
  if (!w || w.s === w.e || document.body.classList.contains("dragging") || phone() || ed.get(w.id).type === "code") { if (!pops.length) hideBar(); return; }
  const b = ed.get(w.id), key = `${w.id}|${w.s}|${w.e}|${JSON.stringify(b.text)}|${b.type}`;
  if (bar?.key === key) return;
  hideBar();
  ed.kept = w;
  const e = el("div", { className: "tbar", role: "toolbar", ariaLabel: "Text", onpointerdown: (x) => { if (!x.target.closest("button")) x.preventDefault(); } },
    el("button", { type: "button", className: "tbtn", onmousedown: (x) => x.preventDefault(), onclick: (x) => menu(x.currentTarget, TURN.map((k) => ({ label: kindOf(k).label, icon: kindOf(k).icon, check: b.type === k, run: () => { ed.focus(w.id, w.s, w.e); ed.turn([w.id], k); } })), { width: 200 }) }, kindOf(b.type)?.label ?? "Text", icon("down", 12)),
    el("i", { className: "vr" }), ...markButtons(ed, w), el("i", { className: "vr" }), el("button", { type: "button", className: "tbtn", onmousedown: (x) => x.preventDefault(), onclick: () => newComment(ed) }, icon("comment", 16), "Comment"), btn("more", "More", (x) => blockMenu(ed, [w.id], x.currentTarget), { onmousedown: (x) => x.preventDefault() }));
  document.body.append(e);
  const r = s.getRangeAt(0).getBoundingClientRect();
  e.style.left = `${clamp(r.left, 8, innerWidth - e.offsetWidth - 8)}px`;
  e.style.top = `${r.top - e.offsetHeight - 8 > 60 ? r.top - e.offsetHeight - 8 : r.bottom + 8}px`;
  bar = { el: e, key };
}
let barTimer = 0;
document.addEventListener("selectionchange", () => { clearTimeout(barTimer); barTimer = setTimeout(() => { drawBar(); phoneBar(); }, 60); });
addEventListener("scroll", (e) => { if (bar && !pops.length) { hideBar(); } if (e.target !== document && quick) quick && pops.at(-1)?.place(); }, true);

// a link's address, typed in place; pages are found by name
function linkBox(ed, a) {
  let w = ed.where() ?? ed.kept;
  if (a) { const t = a.closest(".txt"), id = t.closest(".blk").dataset.id, s = offsetIn(t, a, 0); w = { id, s, e: s + a.textContent.length }; }
  if (!w || w.s === w.e) return;
  ed.kept = w;
  const had = cut(ed.get(w.id).text, w.s, w.e)[0]?.a;
  const set = (u) => { const b = ed.get(w.id); ed.edit((l) => ed.set(l, w.id, { text: markRange(b.text, w.s, w.e, "a", u) }), { focus: { id: w.id, at: w.e } }); };
  const r = a ? a.getBoundingClientRect() : getSelection().getRangeAt(0).getBoundingClientRect();
  if (a && !ed.readonly) menu(r, [{ label: had?.replace(/^https?:\/\//, "") ?? "", icon: "globe", note: "Open outside Commonty", run: () => toast(`Would open ${had}`) }, { label: "Copy address", icon: "copy", run: () => { navigator.clipboard?.writeText(had).catch(() => {}); toast("Copied"); } }, { label: "Edit", icon: "link", run: () => { ed.focus(w.id, w.s, w.e); linkBox(ed); } }, { label: "Take the link away", icon: "x", run: () => set(null) }], { width: 260 });
  else menu(r, (q) => { const u = safeUrl(q.trim()); return [u ? { label: `Link to ${q.trim()}`, icon: "globe", run: () => set(u) } : null, had ? { label: "Take the link away", icon: "x", run: () => set(null) } : null, ...pageItems((id) => { ed.kept = w; const b = ed.get(w.id); ed.edit((l) => ed.set(l, w.id, { text: join(cut(b.text, 0, w.s), [{ t: OBJ, at: { k: "page", id } }], cut(b.text, w.e)) }), { focus: { id: w.id, at: w.s + 1 } }); }).filter((n) => n.label.toLowerCase().includes(q.toLowerCase())).slice(0, 6)]; }, { find: "Paste an address or find a page", width: 320, value: had ?? "" });
}

// ---- pictures, files and the rest ----
const picSrc = (b) => b.src ?? PICS[b.pic];
function bookmarkOf(u) { let h = u; try { h = new URL(u).hostname; } catch { /* as typed */ } return { url: u, title: h, site: h, about: "The title, words and picture are fetched once by this device." }; }
function fileBlock(f) {
  const src = URL.createObjectURL(f), size = f.size > 1e6 ? `${(f.size / 1e6).toFixed(1)} MB` : `${Math.max(1, Math.round(f.size / 1e3))} KB`;
  if (f.type.startsWith("image/")) return block("image", "", { src, w: 100, name: f.name });
  if (f.type.startsWith("video/")) return block("video", "", { src, name: f.name });
  if (f.type.startsWith("audio/")) return block("audio", "", { src, name: f.name });
  return block("file", "", { src, name: f.name, size, kind: /pdf$/i.test(f.name) ? "pdf" : "", open: /pdf$/i.test(f.name) });
}
function mediaPicker(anchor, kind, done) {
  if (kind === "bookmark") { menu(anchor, (q) => [safeUrl(q.trim()) ? { label: "Make a bookmark", icon: "bookmark", run: () => done({ type: "bookmark", ...bookmarkOf(safeUrl(q.trim())) }) } : { node: el("div", { className: "mnone", text: "Paste a web address" }) }], { find: "https://", width: 320 }); return; }
  const accept = { image: "image/*", video: "video/*", audio: "audio/*", pdf: "application/pdf" }[kind] ?? "";
  let tab = "device";
  const file = el("input", { type: "file", accept, multiple: true, hidden: true, onchange: () => { closePops(); [...file.files].forEach((f) => done(fileBlock(f))); } });
  const body = el("div", { className: "mpick" });
  const FILES = [["Boiler manual.pdf", "3.4 MB"], ["Insurance 2026.pdf", "410 KB"], ["Paint codes.txt", "2 KB"], ["Quote Van Dalen.pdf", "96 KB"], ["Floor plan.dwg", "5.1 MB"]];
  const draw = () => body.replaceChildren(el("div", { className: "tabs2", role: "tablist" }, ...[["device", "This device"], ["own", ["image", "video"].includes(kind) ? "Photos" : "Files"], ["link", "Address"]].map(([k, l]) => el("button", { type: "button", role: "tab", ariaSelected: String(tab === k), text: l, onclick: () => { tab = k; draw(); } }))), file,
    tab === "device" ? el("button", { type: "button", className: "dropbox", dataset: { first: "1" }, onclick: () => file.click(), ondragover: (e) => e.preventDefault(), ondrop: (e) => { e.preventDefault(); closePops(); [...e.dataTransfer.files].forEach((f) => done(fileBlock(f))); } }, icon("upload", 20), el("b", { text: "Choose or drop here" }), el("span", { text: "Kept with this page, sealed like it" }))
      : tab === "link" ? el("input", { type: "text", className: "mfind", placeholder: "https://", ariaLabel: "Address", onkeydown: (e) => { if (e.key === "Enter" && safeUrl(e.target.value)) { closePops(); done({ type: "bookmark", ...bookmarkOf(safeUrl(e.target.value)) }); } } })
        : ["image", "video"].includes(kind) ? el("div", { className: "pgrid" }, ...PHOTOS.map((p) => el("button", { type: "button", ariaLabel: p, onclick: () => { closePops(); done(kind === "video" ? { type: "video", pic: p, len: "0:20" } : { type: "image", pic: p, w: 100 }); } }, el("img", { src: PICS[p], alt: "" }))))
          : el("div", { className: "mlist" }, ...FILES.filter(([n]) => kind !== "pdf" || /pdf$/.test(n)).map(([n, s]) => el("button", { type: "button", className: "mi", onclick: () => { closePops(); done({ type: kind === "audio" ? "audio" : "file", name: n, size: s, kind: /pdf$/.test(n) ? "pdf" : "", open: kind === "pdf" }); } }, icon("file", 16), el("span", { className: "ml", text: n }), el("span", { className: "mval", text: s })))));
  draw();
  pop(anchor, body, { width: 360, label: "Choose a file" });
}
function caption(ed, b, ro) {
  if (ro && !len(b.text)) return null;
  const t = el("div", { className: "txt capt", contentEditable: ro ? "false" : "true", role: "textbox", ariaLabel: "Caption", dataset: { hint: "Caption" } });
  paint(t, b.text);
  return b.cap || len(b.text) ? t : null;
}
function mediaBar(ed, b, more = []) {
  return el("div", { className: "mbar" }, ...more, btn("comment", "Comment", () => newComment(ed, b)), btn("more", "More", (e) => menu(e.currentTarget, [
    ["image", "video"].includes(b.type) ? { label: "Align", icon: "al", sub: [["l", "Left", "al"], ["c", "Centre", "ac"], ["r", "Right", "ar"]].map(([k, l, i]) => ({ label: l, icon: i, check: (b.al ?? "l") === k, run: () => ed.prop(b.id, { al: k }) })) } : null,
    { label: "Caption", icon: "text", run: () => { ed.prop(b.id, { cap: true }); later(() => ed.els.get(b.id)?.querySelector(".capt")?.focus()); } },
    { label: "Replace", icon: "turn", run: () => mediaPicker(ed.els.get(b.id), b.type, (m) => ed.prop(b.id, { src: undefined, pic: undefined, ...m, id: b.id })) },
    b.type === "image" ? { label: "Use as the cover", icon: "image", run: () => setPage(ed.page, { cover: b.pic ?? b.src }) } : null,
    { label: "Save to this device", icon: "down", run: () => toast("Saved") },
    { line: true }, { label: "Duplicate", icon: "copy", hint: "Ctrl+D", run: () => ed.double([b.id]) }, { label: "Delete", icon: "trash", danger: true, run: () => ed.remove([b.id]) }], { width: 220 })));
}
function sized(ed, b, ro, inner) {
  const box = el("div", { className: "media", style: { width: `${b.w ?? 100}%` } }, inner);
  if (!ro) for (const s of ["l", "r"]) box.append(el("div", { className: `sizer ${s}`, role: "slider", ariaLabel: "Width", ariaValueNow: String(b.w ?? 100), tabIndex: 0,
    onkeydown: (e) => { const d = { ArrowLeft: -5, ArrowRight: 5 }[e.key]; if (d) { e.preventDefault(); e.stopPropagation(); ed.prop(b.id, { w: clamp((ed.get(b.id).w ?? 100) + d, 15, 100) }, `w-${b.id}`); later(() => ed.els.get(b.id)?.querySelector(`.sizer.${s}`)?.focus()); } },
    onpointerdown: (e) => { e.preventDefault(); e.stopPropagation(); const full = box.parentNode.clientWidth, w0 = box.offsetWidth; let w = b.w ?? 100; drag(e, { hold: 0, move: (m, f) => { const d = (m.clientX - f.x) * (s === "l" ? -1 : 1) * (b.al === "c" ? 2 : 1); w = clamp(Math.round(((w0 + d) / full) * 100), 15, 100); if (Math.abs(w - 50) < 2) w = 50; box.style.width = `${w}%`; }, end: () => ed.prop(b.id, { w }) }); } }));
  return box;
}
function fullScreen(src) { const v = el("div", { className: "bigpic", tabIndex: 0, onclick: () => v.remove(), onkeydown: (e) => { if (["Escape", " "].includes(e.key)) { e.preventDefault(); v.remove(); } } }, el("img", { src, alt: "" })); document.body.append(v); v.focus(); }

const OTHER = {
  divider: () => el("hr"),
  image: (ed, b, ro) => { const src = picSrc(b), box = sized(ed, b, ro, [el("img", { src, alt: plain(b.text) || "Picture", draggable: false, onclick: () => (ro ? 0 : ed.pick([b.id], b.id)), ondblclick: () => fullScreen(src) }), ro ? null : mediaBar(ed, b, [btn("full", "Full screen", () => fullScreen(src))])]); return [el("figure", { className: `fig al-${b.al ?? "l"}` }, box, caption(ed, b, ro))]; },
  video: (ed, b, ro) => {
    const v = b.src ? el("video", { src: b.src, controls: true }) : el("div", { className: "vid", style: { backgroundImage: `url("${PICS[b.pic]}")` } }, el("button", { type: "button", className: "playb", ariaLabel: "Play", onclick: (e) => { e.currentTarget.parentNode.classList.toggle("on"); } }, icon("play", 22)), el("div", { className: "vidbar" }, el("span", { text: `0:00 / ${b.len}` }), el("i", {}, el("b")), icon("sound", 16), icon("full", 16)));
    return [el("figure", { className: `fig al-${b.al ?? "l"}` }, sized(ed, b, ro, [v, ro ? null : mediaBar(ed, b)]), caption(ed, b, ro))];
  },
  audio: (ed, b, ro) => [el("div", { className: "card snd" }, b.src ? el("audio", { src: b.src, controls: true }) : [el("button", { type: "button", className: "playb small", ariaLabel: "Play", onclick: (e) => e.currentTarget.parentNode.classList.toggle("on") }, icon("play", 16)), el("div", { className: "sndt" }, el("b", { text: b.name }), el("i", { className: "track" }, el("b"))), el("span", { className: "quiet", text: b.len ?? "" })], ro ? null : mediaBar(ed, b))],
  file: (ed, b, ro) => {
    const card = el("div", { className: "card filec" }, el("button", { type: "button", className: "fopen", onclick: () => (b.kind === "pdf" ? ed.prop(b.id, { open: !ed.get(b.id).open }) : toast(`Would open ${b.name}`)) }, icon("file", 18), el("b", { text: b.name }), el("span", { className: "quiet", text: b.size ?? "" })), ro ? null : mediaBar(ed, b));
    // stands in for the viewer another agent is writing
    const pdf = b.kind === "pdf" && b.open ? el("div", { className: "pdf" }, el("div", { className: "pdfbar" }, btn("back", "Page before", () => {}), el("span", { text: "1 of 3" }), btn("back", "Next page", () => {}, { className: "ib flip" }), el("i", { className: "sp" }), btn("full", "Full screen", () => fullScreen(PICS.plan))), el("div", { className: "pdfpage" }, el("h4", { text: b.name.replace(/\.pdf$/, "") }), el("img", { src: PICS.plan, alt: "" }), ...[92, 97, 88, 60].map((w) => el("i", { style: { width: `${w}%` } })))) : null;
    return [card, pdf, caption(ed, b, ro)];
  },
  bookmark: (ed, b, ro) => [el("div", { className: "card bm" }, el("button", { type: "button", className: "bmt", onclick: () => toast(`Would open ${b.url}`) }, el("b", { text: b.title }), el("span", { text: b.about }), el("small", {}, icon("globe", 12), b.url)), b.pic ? el("img", { src: PICS[b.pic], alt: "" }) : null, ro ? null : mediaBar(ed, b))],
  toc: (ed) => { const box = el("nav", { className: "toc", ariaLabel: "Contents" }); const draw = () => { const hs = ed.blocks.filter((x) => /^h[123]$/.test(x.type) && len(x.text)); box.replaceChildren(...(hs.length ? hs.map((h) => el("button", { type: "button", className: `t${h.type}`, text: plain(h.text), onclick: () => ed.goto(h.id) })) : [el("span", { className: "quiet", text: "Headings show here" })])); }; draw(); ed.tocs = [...(ed.tocs ?? []).filter((t) => t.box.isConnected), { box, draw }]; return box; },
  crumb: (ed) => el("div", { className: "crumbb" }, ...pathOf(ed.page).flatMap((n) => [el("button", { type: "button", className: "tbtn", text: `${n.icon ?? ""} ${n.title || "Untitled"}`, onclick: () => openPage(n.id) }), "/"]), el("span", { text: ed.page.title || "Untitled" })),
  page: (ed, b) => { const n = find(b.page); return el("button", { type: "button", className: `pline${!n || n.trash ? " off" : ""}`, onclick: (e) => { if (n) openPage(n.id, { side: e.altKey }); } }, el("span", { className: "pico" }, n?.icon ? n.icon : icon(n?.kind === "db" ? "table" : "file", 18)), el("span", { className: "pname", text: n?.title || "Untitled" }), n?.trash ? el("small", { text: "In the trash" }) : null); },
  table: (ed, b, ro) => simpleTable(ed, b, ro),
  db: (ed, b) => { const d = dbs.get(b.db); if (!d) return el("div", { className: "quiet", text: "This database is gone" }); const v = new DbView(d, { inline: b, page: ed.page, scroller: ed.scroller, readonly: ed.readonly }); (ed.views ??= new Map()).get(b.id)?.leave(); ed.views.set(b.id, v); return v.root; },
  unknown: (ed, b) => el("div", { className: "quiet", text: b.type }),
};
Editor.prototype.goto = function (id) { const b = this.get(id), c = this.chunks.find((x) => x.list.includes(b)); if (!c) return; this.fill(c); const go = () => { const e = this.els.get(id); if (!e) return; const s = this.scroller, y = e.getBoundingClientRect().top - s.getBoundingClientRect().top + s.scrollTop - 70; s.scrollTop = y; return e; }; go(); later(() => { const e = go(); e?.classList.add("flash"); setTimeout(() => e?.classList.remove("flash"), 1200); }); };
Editor.prototype.leave = function () { this.io.disconnect(); this.views?.forEach((v) => v.leave()); if (grip?.ed === this) { grip.el.remove(); grip = null; } if (active === this) active = null; };

// a plain table: cells of text, Tab and arrows between them
function simpleTable(ed, b, ro) {
  const change = (f) => ed.edit((l) => { const n = ed.get(b.id); ed.set(l, b.id, f(n)); });
  const go = (r, c, end) => later(() => { const t = ed.els.get(b.id)?.querySelector(`[data-rc="${r}.${c}"]`); if (t) selectIn(t, end ? len(readRuns(t)) : 0); });
  const cell = (runs, r, c) => {
    const t = el("div", { className: "stc", contentEditable: ro ? "false" : "true", dataset: { rc: `${r}.${c}` }, role: "textbox", ariaLabel: `Row ${r + 1}, column ${c + 1}`,
      oninput: (e) => { e.stopPropagation(); const n = ed.get(b.id), rows = n.rows.map((x, i) => (i === r ? x.map((y, k) => (k === c ? readRuns(t) : y)) : x)), i = ed.at(b.id), old = n.rows, page = ed.page; const nb = { ...n, rows }; ed.blocks[i] = nb; ed.els.get(b.id).rows = rows; const ch = ed.chunks.find((x) => x.list.includes(n)); if (ch) ch.list[ch.list.indexOf(n)] = nb; const to = (v) => () => { page.blocks = page.blocks.map((x) => (x.id === b.id ? { ...x, rows: v } : x)); changed(page.id); }; did(to(old), to(rows), `cell-${b.id}-${r}-${c}`); },
      onkeydown: (e) => {
        e.stopPropagation();
        const n = ed.get(b.id), R = n.rows.length, C = n.rows[0].length;
        const k = !e.shiftKey && mod(e) ? { b: "b", i: "i", u: "u", e: "c" }[e.key.toLowerCase()] : null;
        if (k) { e.preventDefault(); const s = selIn(t); if (s && s.s < s.e) { const runs = readRuns(t); paint(t, markRange(runs, s.s, s.e, k, !hasMark(runs, s.s, s.e, k))); selectIn(t, s.s, s.e); t.dispatchEvent(new Event("input", { bubbles: true })); } }
        else if (e.key === "Tab") { e.preventDefault(); const i = r * C + c + (e.shiftKey ? -1 : 1); if (i >= R * C) { change((x) => ({ rows: [...x.rows, x.rows[0].map(() => [])] })); go(R, 0); } else if (i >= 0) go(Math.floor(i / C), i % C, true); }
        else if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); if (r + 1 < R) go(r + 1, c, true); else ed.step(b.id, false, 0); }
        else if (e.key === "ArrowDown" && onLastLine(t)) { e.preventDefault(); if (r + 1 < R) go(r + 1, c); else ed.step(b.id, false, 0); }
        else if (e.key === "ArrowUp" && onFirstLine(t)) { e.preventDefault(); if (r) go(r - 1, c, true); else ed.step(b.id, true, 0); }
        else if (e.key === "Escape") { e.preventDefault(); ed.pick([b.id], b.id); }
        else if (mod(e) && ["z", "y"].includes(e.key.toLowerCase())) { e.preventDefault(); (e.key.toLowerCase() === "y" || e.shiftKey ? redoLast : undoLast)(); }
      }, onpaste: (e) => {
        e.stopPropagation(); e.preventDefault(); const text = e.clipboardData.getData("text/plain");
        if (/\t|\n/.test(text.trim())) { const g = text.trim().split("\n").map((x) => x.split("\t")); change((n) => { const w = Math.max(n.rows[0].length, c + Math.max(...g.map((x) => x.length))), h = Math.max(n.rows.length, r + g.length); return { rows: Array.from({ length: h }, (_, y) => Array.from({ length: w }, (_, x) => (g[y - r]?.[x - c] !== undefined ? T(g[y - r][x - c]) : n.rows[y]?.[x] ?? []))) }; }); } else document.execCommand("insertText", false, text);
      } });
    paint(t, runs);
    return t;
  };
  const lineMenu = (kind, i) => (e) => {
    const row = kind === "row", n = ed.get(b.id), N = row ? n.rows.length : n.rows[0].length;
    const ins = (k) => change((x) => (row ? { rows: x.rows.toSpliced(k, 0, x.rows[0].map(() => [])) } : { rows: x.rows.map((y) => y.toSpliced(k, 0, [])) }));
    const mv = (d) => change((x) => { const sw = (l) => { const y = [...l]; [y[i], y[i + d]] = [y[i + d], y[i]]; return y; }; return { rows: row ? sw(x.rows) : x.rows.map(sw) }; });
    menu(e.currentTarget, [i === 0 ? { label: row ? "Heading row" : "Heading column", icon: "h1", on: row ? b.head : b.side, run: () => { ed.prop(b.id, row ? { head: !n.head } : { side: !n.side }); closePops(); } } : null,
      { label: row ? "Insert above" : "Insert left", icon: "plus", run: () => ins(i) }, { label: row ? "Insert below" : "Insert right", icon: "plus", run: () => ins(i + 1) },
      i > 0 ? { label: row ? "Move up" : "Move left", icon: "move", run: () => mv(-1) } : null, i < N - 1 ? { label: row ? "Move down" : "Move right", icon: "move", run: () => mv(1) } : null,
      { label: "Duplicate", icon: "copy", run: () => change((x) => ({ rows: row ? x.rows.toSpliced(i + 1, 0, x.rows[i]) : x.rows.map((y) => y.toSpliced(i + 1, 0, y[i])) })) },
      { label: "Turn into a database", icon: "sliders", run: () => tableToDb(ed, b.id) },
      N > 1 ? { line: true } : null, N > 1 ? { label: "Delete", icon: "trash", danger: true, run: () => change((x) => ({ rows: row ? x.rows.toSpliced(i, 1) : x.rows.map((y) => y.toSpliced(i, 1)) })) } : null], { width: 210 });
  };
  const t = el("table", {}, el("tbody", {}, ...b.rows.map((r, i) => el("tr", { className: b.head && i === 0 ? "head" : "" }, ...r.map((c, k) => el(b.head && i === 0 ? "th" : "td", { className: b.side && k === 0 ? "sidec" : "" }, cell(c, i, k),
    !ro && i === 0 ? el("button", { type: "button", className: "stg col", tabIndex: -1, ariaLabel: `Column ${k + 1}`, onclick: lineMenu("col", k) }, icon("more", 12)) : null,
    !ro && k === 0 ? el("button", { type: "button", className: "stg row", tabIndex: -1, ariaLabel: `Row ${i + 1}`, onclick: lineMenu("row", i) }, icon("grip", 12)) : null))))));
  return el("div", { className: "stbl" }, el("div", { className: "stscroll" }, t), ro ? null : el("button", { type: "button", className: "stadd r", ariaLabel: "Add a column", title: "Add a column", onclick: () => change((x) => ({ rows: x.rows.map((y) => [...y, []]) })) }, icon("plus", 12)), ro ? null : el("button", { type: "button", className: "stadd b", ariaLabel: "Add a row", title: "Add a row", onclick: () => change((x) => ({ rows: [...x.rows, x.rows[0].map(() => [])] })) }, icon("plus", 12)));
}
function tableToDb(ed, id) {
  const b = ed.get(id), [h, ...rest] = b.head ? b.rows : [b.rows[0].map((_, i) => T(`Column ${i + 1}`)), ...b.rows];
  const cols = h.map((x, i) => ({ id: i ? uid() : "name", name: plain(x) || `Column ${i + 1}`, type: i ? "text" : "title" }));
  const d = makeDb({ parent: ed.page.id, section: ed.page.section, title: "Table" }, cols, [newView("table")]);
  rest.forEach((r, i) => d.rows.push(addPage({ kind: "row", db: d.id, title: plain(r[0]), no: i + 1, made: TODAY, section: ed.page.section, cells: Object.fromEntries(cols.slice(1).map((c, k) => [c.id, plain(r[k + 1])])) }).id));
  ed.edit((l) => ed.set(l, id, { type: "db", db: d.id, view: d.views[0].id, views: [d.views[0].id], rows: undefined }));
  changed("tree");
}

// code coloured by its words, as the kit's file view does it by line
const WORDS = /^(use|fn|let|pub|impl|struct|enum|trait|type|match|if|else|elif|for|while|loop|return|mod|const|static|import|export|from|function|class|def|async|await|func|var|in|and|or|not|with|as|true|false|True|False|None|null|new|try|except|catch|select|where|SELECT|FROM|WHERE|print|echo)$/;
function tokens(src, lang) {
  if (!lang || lang === "Plain" || lang === "Markdown") return [`${src}\n`];
  const c = ["Python", "Bash", "YAML", "Nix"].includes(lang) ? "#[^\\n]*" : ["SQL", "Lean"].includes(lang) ? "--[^\\n]*" : "\\/\\/[^\\n]*|\\/\\*[\\s\\S]*?\\*\\/";
  const re = new RegExp(`(${c})|("(?:[^"\\\\\\n]|\\\\.)*"|'(?:[^'\\\\\\n]|\\\\.)*')|(\\b\\d[\\d._]*\\b)|([A-Za-z_]\\w*)`, "g"), out = [];
  let at = 0, m;
  while ((m = re.exec(src))) { const k = m[1] ? "c" : m[2] ? "s" : m[3] ? "n" : WORDS.test(m[4]) ? "k" : null; if (!k) continue; if (m.index > at) out.push(src.slice(at, m.index)); out.push(el("span", { className: `x${k}`, text: m[0] })); at = m.index + m[0].length; }
  out.push(`${src.slice(at)}\n`);
  return out;
}
