// Around the page: the header with its search, the sidebar, the page's own top,
// comments, history over the page, the side panel, and the bar above a phone's keyboard
"use strict";

let main = null, peek = null, side = null;   // `side`: "comments", "history" or nothing
const name = (n) => n?.title || "Untitled";
const icoOf = (n, size = 16) => (n?.icon ? el("span", { className: "gl", text: n.icon }) : icon(n?.kind === "db" ? "table" : "file", size));
const editorOf = (p) => [peek, main].find((x) => x?.page === p)?.ed;
const titleFocus = (ed) => { const v = [main, peek].find((x) => x?.ed === ed); const t = v?.titleEl; if (t) { t.focus(); const r = document.createRange(); r.selectNodeContents(t); r.collapse(false); getSelection().removeAllRanges(); getSelection().addRange(r); } };
function setPage(n, more) {
  const was = Object.fromEntries(Object.keys(more).map((k) => [k, n[k]]));
  const put = (m) => () => { Object.assign(n, m); changed(n.id, "tree", ...(n.db ? [`db:${n.db}`] : [])); };
  put(more)(); did(put(was), put(more), Object.keys(more)[0] === "title" ? `title-${n.id}` : undefined);
}

function openPage(id, { side: at, title, keep, back } = {}) {
  const n = find(id);
  if (!n) return;
  const t0 = performance.now(), had = document.activeElement;
  if (at && !phone() && main?.page !== n) {
    if (peek?.page !== n) { peek?.leave(); peek = new PageView(n, { peek: true }); $(".panes").append(peek.root); peek.ready(); }
  } else {
    peek?.leave(); peek = null; closeSide(true); main?.leave();
    main = new PageView(n); $(".panes").prepend(main.root); main.ready();
    recent = [id, ...recent.filter((x) => x !== id)].slice(0, 30);
    for (let p = n.parent; p; p = find(p)?.parent) open.add(p);
    if (!back) history.pushState({ id }, "", `#${id}`);
    drawSide(); document.body.classList.remove("drawer");
  }
  const v = at && peek ? peek : main;
  if (title && !n.title) titleFocus(v.ed); else if (keep) had?.focus?.({ preventScroll: true }); else if (at && peek) peek.root.focus({ preventScroll: true });
  openPage.last = performance.now() - t0;
}
addEventListener("popstate", (e) => openPage(e.state?.id ?? location.hash.slice(1), { back: true }));

class PageView {
  constructor(n, { peek: pk = false } = {}) {
    this.page = n; this.isPeek = pk;
    this.root = el("section", { className: `pane${pk ? " peek" : ""}`, tabIndex: -1, ariaLabel: name(n) });
    this.bar = el("header", { className: "topbar" });
    this.scroller = el("div", { className: "scroll" });
    this.head = el("div", { className: "phead" });
    this.sheet = el("div", { className: "sheetp" }, this.head);
    this.scroller.append(this.sheet);
    this.root.append(this.bar, this.scroller);
    if (pk) this.root.append(el("div", { className: "psize", onpointerdown: (e) => { e.preventDefault(); const w0 = this.root.offsetWidth; drag(e, { move: (m, f) => { document.documentElement.style.setProperty("--peek", `${clamp(w0 - m.clientX + f.x, 380, innerWidth - 420)}px`); } }); } }));
    this.watch = (d) => { if (d.has(n.id) || d.has("tree")) { if (this.hist) return; if (d.has("tree")) this.ed?.stale(); this.ed?.draw(); this.drawHead(); this.drawBar(); this.keepTemplate(); } else if (n.db && d.has(`db:${n.db}`)) this.props?.draw(); this.tail(); };
    watchers.add(this.watch);
    this.fill();
  }
  fill() {
    const n = this.page;
    this.ed?.leave(); this.view?.leave(); this.ed = this.view = this.props = null;
    this.drawBar(); this.drawHead();
    this.sheet.className = `sheetp${n.wide || n.kind === "db" ? " wide" : ""}${n.small ? " small" : ""}${n.font ? ` font-${n.font}` : ""}${n.kind === "db" ? " isdb" : ""}`;
    while (this.sheet.children.length > 1) this.sheet.lastChild.remove();
    if (n.kind === "row") { this.props = propList(n, Boolean(n.locked)); this.sheet.append(this.props.box); }
    if (n.kind === "db") { this.view = new DbView(dbs.get(n.id), { page: n, scroller: this.scroller }); this.sheet.append(this.view.root); }
    else {
      this.ed = new Editor(n, { scroller: this.scroller });
      this.foot = el("div", { className: "below", onclick: () => { const l = this.ed.blocks.at(-1); if (n.locked) return; if (l?.type === "text" && !len(l.text) && !l.lv) this.ed.focus(l.id); else this.ed.insert(l?.id, block("text", "", { col: undefined })); } });
      this.start = el("div", { className: "starts" });
      this.sheet.append(this.ed.root, this.start, this.foot);
    }
    this.tail();
  }
  ready() { this.view?.win?.draw(); this.view?.draw(); this.drawOutline(); }
  leave() { this.ed?.leave(); this.view?.leave(); watchers.delete(this.watch); this.root.remove(); hideBar(); }
  keepTemplate() { const n = this.page; if (!n.template) return; const t = dbs.get(n.db).templates.find((x) => x.id === n.template); if (t) Object.assign(t, { name: n.title || t.name, icon: n.icon, blocks: n.blocks, cells: n.cells }); }
  tail() {
    const n = this.page;
    this.ed?.tocs?.forEach((t) => t.draw());
    clearTimeout(this.ot); this.ot = setTimeout(() => this.drawOutline(), 200);
    if (!this.start) return;
    const bare = n.kind === "page" && !n.locked && n.blocks.length === 1 && n.blocks[0].type === "text" && !len(n.blocks[0].text);
    this.start.hidden = !bare;
    if (bare && !this.start.firstChild) { const mk = (l, i, run) => el("button", { type: "button", className: "fch", onclick: run }, icon(i, 14), l); this.start.append(...[["table", "Table"], ["board", "Board"], ["calendar", "Calendar"], ["list", "List"]].map(([t, l]) => mk(l, VIEWS[t][1], () => this.ed.make2(`db-${t}`, n.blocks[0].id))), mk("Import", "upload", (e) => importMenu(e.currentTarget, n))); }
  }
  drawOutline() {
    this.outline?.remove(); this.outline = null;
    if (!this.ed || this.isPeek || phone() || this.hist) return;
    const hs = this.ed.blocks.filter((b) => /^h[123]$/.test(b.type) && len(b.text));
    if (hs.length < 3) return;
    const some = hs.length > 30 ? hs.filter((h) => h.type !== "h3") : hs;
    this.outline = el("nav", { className: "outline", ariaLabel: "Contents" }, el("div", { className: "dash" }, ...some.slice(0, 40).map((h) => el("i", { className: h.type }))), el("div", { className: "olist" }, ...some.map((h) => el("button", { type: "button", className: `t${h.type}`, text: plain(h.text), onclick: () => this.ed.goto(h.id) }))));
    this.root.append(this.outline);
  }
  // ---- the bar over the page ----
  drawBar() {
    const n = this.page, path = pathOf(n);
    const crumb = (p) => el("button", { type: "button", className: "crumb", onclick: () => openPage(p.id) }, icoOf(p, 14), el("span", { text: name(p) }));
    const mid = path.length > 2 ? [crumb(path[0]), el("i", { text: "/" }), el("button", { type: "button", className: "crumb", text: "…", ariaLabel: "Pages between", onclick: (e) => menu(e.currentTarget, path.slice(1, -1).map((p) => ({ label: name(p), glyph: p.icon || undefined, icon: p.icon ? undefined : "file", run: () => openPage(p.id) }))) }), el("i", { text: "/" }), crumb(path.at(-1)), el("i", { text: "/" })] : path.flatMap((p) => [crumb(p), el("i", { text: "/" })]);
    const open_ = (n.comments ?? []).filter((c) => !c.done).length;
    if (this.isPeek) {
      const rows = [main?.view, ...(main?.ed?.views?.values() ?? [])].find((v) => v?.root.isConnected && v.rows.includes(n.id))?.rows ?? [], i = rows.indexOf(n.id);
      this.bar.replaceChildren(btn("x", "Close", () => closePeek()), btn("expand", "Open as a page", () => openPage(n.id)), ...(i >= 0 ? [btn("up", "The one before", () => openPage(rows[i - 1], { side: true }), { disabled: i < 1 }), btn("down", "The next", () => openPage(rows[i + 1], { side: true }), { disabled: i > rows.length - 2 })] : []), el("i", { className: "sp" }), ...(n.template ? [el("span", { className: "quiet", text: "Template" })] : []), btn("more", "More", (e) => pageMenu(this, e.currentTarget)));
      return;
    }
    this.bar.replaceChildren(btn("menu", "Pages", () => { if (phone()) document.body.classList.add("drawer"); else document.body.classList.toggle("noside"); }, { className: "ib tomenu" }), el("nav", { className: "crumbs", ariaLabel: "Where this is" }, ...mid, el("button", { type: "button", className: "crumb here", onclick: () => this.scroller.scrollTo({ top: 0, behavior: "smooth" }) }, icoOf(n, 14), el("span", { text: name(n) }))),
      n.locked ? el("button", { type: "button", className: "fch on", onclick: () => { setPage(n, { locked: false }); this.fill(); } }, icon("lock", 14), "Locked") : "", el("i", { className: "sp" }),
      el("span", { className: "quiet edited", text: n.at ? `Edited ${ago(n.at)}` : "Edited just now" }),
      el("button", { type: "button", className: "tbtn share", onclick: (e) => sharePop(n, e.currentTarget) }, n.section === "shared" ? faces() : null, "Share"),
      btn("comment", "Comments", () => (side === "comments" ? closeSide() : showComments(n)), { className: `ib cmt${side === "comments" ? " on" : ""}`, dataset: { n: open_ || "" } }), btn("clock", "History", () => showHistory(), { className: "ib hist" }), btn(n.fav ? "starred" : "star", n.fav ? "Not a favourite" : "Favourite", () => setPage(n, { fav: !n.fav }), { className: `ib fav${n.fav ? " on" : ""}` }), btn("more", "More", (e) => pageMenu(this, e.currentTarget)));
  }
  // ---- cover, icon, title ----
  drawHead() {
    const n = this.page, ro = Boolean(n.locked || this.hist);
    if (this.titleEl && document.activeElement === this.titleEl && this.titleEl.textContent === n.title && this.look === `${n.cover}|${n.icon}|${n.pos}`) return;
    this.look = `${n.cover}|${n.icon}|${n.pos}`;
    const hadFocus = this.titleEl && document.activeElement === this.titleEl;
    const src = n.cover && (PICS[n.cover] ?? n.cover), links = this.hist ? [] : linksTo(n.id);
    const cov = src ? el("div", { className: "cover", style: { backgroundImage: `url("${src}")`, backgroundPosition: `center ${n.pos ?? 50}%` } }, ro ? null : el("div", { className: "covb" }, el("button", { type: "button", text: "Change", onclick: (e) => coverPick(n, e.currentTarget) }), el("button", { type: "button", text: "Move", onclick: () => this.moveCover(cov) }))) : null;
    const t = el("div", { className: "title", contentEditable: ro ? "false" : "plaintext-only", role: "textbox", ariaLabel: "Title", spellcheck: false, dataset: { hint: "Untitled" }, text: n.title,
      oninput: () => { const v = t.textContent.replace(/\n/g, " "); if (!v) t.replaceChildren(); setPage(n, { title: v }); },
      onkeydown: (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); if (!this.ed) { this.view?.parts?.tb.focus(); return; } const at = getSelection().focusOffset, v = t.textContent, tail = v.slice(at); if (tail) { t.textContent = v.slice(0, at); setPage(n, { title: v.slice(0, at) }); } const b = block("text", tail), f = this.ed.blocks[0]; if (!tail && f?.type === "text" && !len(f.text)) this.ed.focus(f.id); else { this.ed.edit((l) => l.unshift(b), { focus: { id: b.id } }); } } else if ((e.key === "ArrowDown" || (e.key === "ArrowRight" && getSelection().focusOffset >= t.textContent.length)) && this.ed && onLastLine(t)) { e.preventDefault(); this.ed.focus(this.ed.blocks[0].id, 0); } else if (e.key === "Escape") t.blur(); },
      onpaste: (e) => { e.preventDefault(); document.execCommand("insertText", false, e.clipboardData.getData("text/plain").replace(/\s*\n\s*/g, " ")); } });
    this.head.replaceChildren(...[cov, el("div", { className: `ptop${src ? " oncover" : ""}` }, n.icon ? el("button", { type: "button", className: "pic", text: n.icon, ariaLabel: "Icon", disabled: ro, onclick: (e) => emojiPicker(e.currentTarget, (g) => setPage(n, { icon: g }), { remove: () => setPage(n, { icon: "" }) }) }) : null,
      ro ? null : el("div", { className: "adds" }, n.icon ? null : el("button", { type: "button", className: "tbtn", onclick: () => setPage(n, { icon: EMOJI[Math.floor(Math.random() * 60) + 26][0] }) }, icon("smile", 16), "Icon"), n.cover ? null : el("button", { type: "button", className: "tbtn", onclick: () => setPage(n, { cover: ["hills", "dusk", "wood", "sea"][Math.floor(Math.random() * 4)] }) }, icon("image", 16), "Cover"), el("button", { type: "button", className: "tbtn", onclick: () => pageComment(n) }, icon("comment", 16), "Comment")),
      t, links.length ? el("button", { type: "button", className: "tbtn links", onclick: (e) => menu(e.currentTarget, links.map((l) => ({ label: name(l.page), glyph: l.page.icon || undefined, icon: l.page.icon ? undefined : "file", note: l.text.slice(0, 70), run: () => openPage(l.page.id) })), { width: 320 }) }, icon("reply", 14), links.length === 1 ? "1 page links here" : `${links.length} pages link here`) : null)].filter(Boolean));
    this.titleEl = t;
    if (hadFocus) titleFocus(this.ed);
  }
  moveCover(c) {
    const n = this.page; let p = n.pos ?? 50; const was = p;
    c.classList.add("moving"); c.append(el("span", { className: "covt", text: "Drag the picture" }));
    const h = (e) => { e.preventDefault(); const p0 = p; drag(e, { hold: 0, move: (m, f) => { p = clamp(p0 - (m.clientY - f.y) / 2.4, 0, 100); c.style.backgroundPosition = `center ${p}%`; } }); };
    c.addEventListener("pointerdown", h);
    c.querySelector(".covb").replaceChildren(el("button", { type: "button", text: "Keep", onclick: () => { c.removeEventListener("pointerdown", h); this.look = ""; if (p !== was) setPage(n, { pos: p }); else this.drawHead(); } }), el("button", { type: "button", text: "Cancel", onclick: () => { this.look = ""; this.drawHead(); } }));
    c.querySelector(".covb").addEventListener("pointerdown", (e) => e.stopPropagation());
  }
}
// lines that name another page are drawn again when names change
Editor.prototype.stale = function () { for (const [id, e] of this.els) { const b = this.get(id); if (b && !e.contains(document.activeElement) && (b.type === "page" || b.type === "crumb" || b.text?.some((r) => r.at?.k === "page"))) e.look = ""; } };
function closePeek() { if (!peek) return; const id = peek.page.id; peek.leave(); peek = null; const v = [main?.view, ...(main?.ed?.views?.values() ?? [])].find((x) => x?.root.isConnected && x.rows?.includes(id)); if (v?.parts) { v.act = { r: id, c: "name" }; v.mark(); v.parts.tb.focus({ preventScroll: true }); } else v?.body.querySelector(`.vcard[data-r="${id}"]`)?.focus({ preventScroll: true }); }
function coverPick(n, a) {
  let tab = "own"; const body = el("div", { className: "mpick" }), file = el("input", { type: "file", accept: "image/*", hidden: true, onchange: () => { closePops(); setPage(n, { cover: URL.createObjectURL(file.files[0]) }); } });
  body.append(el("div", { className: "tabs2" }, el("button", { type: "button", ariaSelected: "true", text: "Photos", onclick: () => tab }), el("button", { type: "button", text: "This device", onclick: () => file.click() }), el("button", { type: "button", text: "Remove", onclick: () => { closePops(); setPage(n, { cover: null }); } })), file, el("div", { className: "pgrid" }, ...PHOTOS.map((p) => el("button", { type: "button", ariaLabel: p, onclick: () => { closePops(); setPage(n, { cover: p, pos: 50 }); } }, el("img", { src: PICS[p], alt: "" })))));
  pop(a, body, { width: 360, side: "end", label: "Cover" });
}
const faces = () => el("span", { className: "faces" }, face("d", 20), face("m", 20), face("l", 20));

// ---- the "…" in the corner ----
function pageMenu(v, a) {
  const n = v.page, set = (m) => () => { setPage(n, m); v.fill(); }, words = n.blocks?.reduce((c, b) => c + (plain(b.text).match(/\S+/g)?.length ?? 0), 0) ?? 0;
  const looks = n.kind === "db" ? null : { node: el("div", { className: "looks", role: "radiogroup", ariaLabel: "Letters" }, ...[["", "Plain"], ["serif", "Serif"], ["mono", "Mono"]].map(([f, l]) => el("button", { type: "button", role: "radio", ariaChecked: String((n.font ?? "") === f), className: f ? `font-${f}` : "", onclick: () => { closePops(); set({ font: f })(); } }, el("b", { text: "Ag" }), l))) };
  const close = (f) => () => { closePops(); f(); };
  menu(a, [looks, n.kind === "db" ? null : { label: "Small text", icon: "text", on: n.small, run: close(set({ small: !n.small })) }, n.kind === "db" ? null : { label: "Full width", icon: "wide", on: n.wide, run: close(set({ wide: !n.wide })) }, { label: "Lock", icon: "lock", on: n.locked, words: "read only protect", run: close(set({ locked: !n.locked })) }, { line: true },
    v.ed ? { label: "Find in page", icon: "search", hint: "Ctrl+F", run: () => findIn(v) } : null, v.ed && !v.isPeek ? { label: "History", icon: "clock", words: "versions restore", run: showHistory } : null, !v.isPeek ? { label: "Comments", icon: "comment", run: () => showComments(n) } : null, { label: n.fav ? "Not a favourite" : "Favourite", icon: "star", run: () => setPage(n, { fav: !n.fav }) }, { line: true },
    { label: "Copy link", icon: "link", hint: "Ctrl+L", run: () => toast("Link copied") }, n.template ? null : { label: "Duplicate", icon: "copy", run: () => { if (n.kind === "row") v.isPeek ? addRow(dbs.get(n.db), { after: n.id, title: n.title, cells: structuredClone(n.cells), blocks: n.blocks, icon: n.icon }) : openPage(addRow(dbs.get(n.db), { after: n.id, title: n.title, cells: structuredClone(n.cells), blocks: n.blocks, icon: n.icon }).id); else openPage(copyPage(n.id).id); } },
    n.kind === "row" ? null : { label: "Move to", icon: "move", find: "Which page?", width: 280, sub: moveItems(n) },
    { label: "Import", icon: "upload", sub: importItems(n) }, { label: "Export", icon: "down", sub: exportItems(n) }, { line: true },
    n.template ? null : { label: "Move to trash", icon: "trash", danger: true, run: () => bin(n) }], { find: "Find an action", width: 260, side: "end", foot: el("div", { className: "mfoot" }, n.kind === "page" || n.kind === "row" ? el("span", { text: `${words.toLocaleString("en-GB")} words` }) : null, el("span", { text: `Edited by ${PEOPLE[n.by ?? ME].name}, ${n.at ? ago(n.at) : "just now"}` })) });
}
const moveItems = (n) => [{ label: "Private pages", icon: "lock", run: () => movePage(n.id, null) }, ...[...pages.values()].filter((p) => p.kind === "page" && !gone(p) && p.id !== n.parent && !isUnder(p.id, n.id)).map((p) => ({ label: name(p), glyph: p.icon || undefined, icon: p.icon ? undefined : "file", note: pathOf(p).map(name).join(" / ") || undefined, run: () => { movePage(n.id, p.id); toast(`Moved to "${name(p)}"`, "Undo", undoLast); } }))];
function bin(n) { if (n.kind === "row") trashRows(dbs.get(n.db), [n.id]); else trashPage(n.id); if (peek && gone(peek.page)) closePeek(); if (gone(main.page)) { const up = pathOf(main.page).reverse().find((p) => !gone(p)) ?? kids(null, "private")[0]; if (up) openPage(up.id); } }
function importItems(n) { return [["Markdown", ".md,.markdown", "md"], ["Web page", ".html,.htm", "html"], ["Plain text", ".txt", "txt"], ["Table (CSV)", ".csv,.tsv", "csv"], ["A Notion export", ".zip,.md,.csv", "md"]].map(([l, acc, k]) => ({ label: l, icon: k === "csv" ? "table" : "file", run: () => { const f = el("input", { type: "file", accept: acc, multiple: true, onchange: async () => { for (const x of f.files) await bringIn(n, x, k); } }); f.click(); } })); }
const importMenu = (a, n) => menu(a, importItems(n), { width: 200 });
async function bringIn(n, f, k) {
  const text = await f.text(), title = f.name.replace(/\.\w+$/, "");
  if (k === "csv" || /\.csv$/i.test(f.name)) { const rows = readCsv(text); const cols = (rows[0] ?? ["Name"]).map((h, i) => ({ id: i ? uid() : "name", name: h || `Column ${i + 1}`, type: i ? "text" : "title" })); const d = makeDb({ title, parent: n.kind === "page" ? n.id : null, section: n.section }, cols); rows.slice(1).forEach((r, i) => d.rows.push(addPage({ kind: "row", db: d.id, title: r[0] ?? "", no: i + 1, made: TODAY, section: n.section, cells: Object.fromEntries(cols.slice(1).map((c, j) => [c.id, r[j + 1] ?? null])) }).id)); changed("tree"); openPage(d.id); return; }
  const l = k === "html" ? htmlBlocks(text) : k === "txt" ? text.split(/\n/).map((x) => block("text", x)) : mdBlocks(text);
  const p = addPage({ title, parent: n.kind === "page" ? n.id : null, section: n.section, blocks: l }); changed("tree"); openPage(p.id);
}
function readCsv(t) { const out = [[""]]; let q = false; const s = /\t/.test(t.split("\n")[0]) ? "\t" : ","; for (let i = 0; i < t.length; i++) { const c = t[i], r = out.at(-1); if (q) { if (c === '"' && t[i + 1] === '"') { r[r.length - 1] += '"'; i++; } else if (c === '"') q = false; else r[r.length - 1] += c; } else if (c === '"') q = true; else if (c === s) r.push(""); else if (c === "\n") out.push([""]); else if (c !== "\r") r[r.length - 1] += c; } return out.filter((r) => r.some(Boolean)); }
function save(text, file) { const a = el("a", { href: URL.createObjectURL(new Blob([text])), download: file }); a.click(); toast(`${file} is saved`); }
function exportItems(n) {
  if (n.kind === "db") { const d = dbs.get(n.id); return [{ label: "Table (CSV)", icon: "table", run: () => { const q = (s) => (/[",\n]/.test(s) ? `"${s.replace(/"/g, '""')}"` : s); save([d.cols.map((c) => q(c.name)), ...rowsOf(d).map((r) => d.cols.map((c) => q(sayCell(d, c, cellOf(d, r, c)))))].map((r) => r.join(",")).join("\n"), `${name(n)}.csv`); } }]; }
  return [{ label: "Markdown", icon: "file", run: () => save(`# ${name(n)}\n\n${toMd(n.blocks)}`, `${name(n)}.md`) }, { label: "Web page", icon: "globe", run: () => toast("The app writes one file with its pictures inside") }, { label: "Print or PDF", icon: "file", run: () => print() }];
}
function findIn(v) {
  $(".findbar")?.remove();
  let hits = [], at = 0;
  const say = el("span", { className: "quiet" }), show = () => { say.textContent = f.value ? (hits.length ? `${at + 1} of ${hits.length}` : "None") : ""; if (hits.length) v.ed.goto(hits[at]); later(paintHits); setTimeout(paintHits, 80); };
  const paintHits = () => { if (!window.Highlight) return; CSS.highlights.delete("find"); const w = f.value.toLowerCase(); if (!w || !bar_.isConnected) return; const hl = new Highlight(); for (const t of $$(".txt", v.ed.root)) { const tw = document.createTreeWalker(t, 4); for (let k; (k = tw.nextNode());) { let i = -1; const s = k.data.toLowerCase(); while ((i = s.indexOf(w, i + 1)) >= 0) { const r = document.createRange(); r.setStart(k, i); r.setEnd(k, i + w.length); hl.add(r); } } } CSS.highlights.set("find", hl); };
  const go = (d) => { if (hits.length) { at = (at + d + hits.length) % hits.length; show(); } };
  const f = el("input", { type: "text", placeholder: "Find in page", ariaLabel: "Find in page", oninput: () => { const w = f.value.toLowerCase(); hits = w ? v.page.blocks.filter((b) => plain(b.text).toLowerCase().includes(w)).map((b) => b.id) : []; at = 0; show(); }, onkeydown: (e) => { e.stopPropagation(); if (e.key === "Enter") go(e.shiftKey ? -1 : 1); if (e.key === "Escape") end(); } });
  const end = () => { bar_.remove(); CSS.highlights?.delete("find"); };
  const bar_ = el("div", { className: "findbar", role: "search" }, icon("search", 16), f, say, btn("up", "Before", () => go(-1)), btn("down", "Next", () => go(1)), btn("x", "Close", end));
  v.root.append(bar_); f.focus();
}

function sharePop(n, a) {
  const acc = (n.access ??= n.section === "shared" ? { d: "Owner", m: "Can edit", l: "Can edit", j: "Can comment" } : { d: "Owner" });
  const box = el("div", { className: "sharep" });
  const draw = () => box.replaceChildren(el("input", { type: "text", className: "mfind", placeholder: "Name or address", ariaLabel: "Name or address", dataset: { first: "1" }, onkeydown: (e) => { if (e.key !== "Enter") return; const hit = Object.entries(PEOPLE).find(([id, p]) => !acc[id] && p.name.toLowerCase().startsWith(e.target.value.toLowerCase()) && e.target.value); if (hit) { acc[hit[0]] = "Can edit"; n.section = "shared"; changed("tree", n.id); draw(); } } }),
    ...Object.entries(acc).map(([id, l]) => el("div", { className: "sperson" }, face(id, 28), el("span", {}, PEOPLE[id].name, id === ME ? el("small", { text: "You" }) : null), el("button", { type: "button", className: "tbtn", disabled: l === "Owner", onclick: (e) => menu(e.currentTarget, [...["Can edit", "Can comment", "Can read"].map((x) => ({ label: x, check: x === l, run: () => { acc[id] = x; } })), { line: true }, { label: "Remove", icon: "x", danger: true, run: () => { delete acc[id]; if (Object.keys(acc).length === 1) { n.section = "private"; changed("tree", n.id); } } }].map((i) => (i.run ? { ...i, run: () => { i.run(); draw(); } } : i)), { over: pops.length, width: 170 }) }, l, l === "Owner" ? null : icon("down", 12)))),
    ...Object.entries(PEOPLE).filter(([id]) => !acc[id]).slice(0, 3).map(([id, p]) => el("button", { type: "button", className: "mi", onclick: () => { acc[id] = "Can edit"; n.section = "shared"; changed("tree", n.id); draw(); } }, face(id, 20), el("span", { className: "ml", text: p.name }), el("span", { className: "mval", text: "Add" }))),
    el("div", { className: "mline" }), el("button", { type: "button", className: "mi", onclick: () => toast("Link copied") }, icon("link", 16), el("span", { className: "ml" }, "Copy link", el("small", { text: "Opens for the people above" }))));
  draw();
  pop(a, box, { width: 340, side: "end", label: "Share" });
}

// ---- at the right: comments, or the versions ----
function closeSide(quiet) { if (side === "history" && main?.hist) { main.hist = null; if (!quiet) { main.root.classList.remove("past"); main.look = ""; main.fill(); main.scroller.scrollTop = main.keepTop ?? 0; } } $(".sidep")?.remove(); side = null; if (!quiet) main?.drawBar(); }
function sidePanel(title, body, extra) { $(".sidep")?.remove(); const p = el("aside", { className: "sidep", ariaLabel: title }, el("header", {}, el("b", { text: title }), el("i", { className: "sp" }), extra ?? null, btn("x", "Close", () => closeSide())), body); $(".panes").append(p); return p; }
let doneToo = false;
function showComments(n, at) {
  if (peek) { peek.leave(); peek = null; }
  if (side === "history") closeSide();
  if (main.page !== n) openPage(n.id);
  side = "comments";
  const list = el("div", { className: "cmlist" });
  const draw = () => {
    const l = (n.comments ?? []).filter((c) => doneToo || !c.done);
    list.replaceChildren(...(l.length ? l.map((c) => el("article", { className: `cm${c.id === at ? " at" : ""}${c.done ? " done" : ""}`, dataset: { cm: c.id }, onclick: (e) => { if (!e.target.closest("button, textarea")) { const b = n.blocks.find((x) => x.text?.some((r) => r.cm === c.id)); if (b) main.ed?.goto(b.id); } } }, el("div", { className: "cmh" }, c.quote ? el("q", { text: c.quote }) : el("span", { className: "quiet", text: "On the page" }), btn("check", c.done ? "Open again" : "Settle", () => { const to = (v) => () => { c.done = v; changed(n.id); draw(); }; const v = !c.done; to(v)(); did(to(!v), to(v)); main.drawBar(); }, { className: `ib${c.done ? " on" : ""}` })), ...c.list.map((m, i) => el("div", { className: "cmm" }, face(m.by, 24), el("div", {}, el("div", {}, el("b", { text: PEOPLE[m.by].name }), el("small", { text: m.at }), m.by === ME ? btn("more", "Change", (e) => menu(e.currentTarget, [{ label: "Delete", icon: "trash", danger: true, run: () => { c.list.splice(i, 1); if (!c.list.length) dropThread(n, c); draw(); main.drawBar(); } }], { side: "end", width: 160 })) : null), el("p", { text: m.t })))), field(c)))
      : [el("div", { className: "vnone small", text: "No open comments" })]), el("div", { className: "cm newc" }, field(null)));
  };
  const field = (c) => { const t = el("textarea", { rows: 1, placeholder: c ? (c.list.length ? "Reply" : "Comment") : "Comment on the page", ariaLabel: c ? "Reply" : "Comment on the page", oninput: () => { t.style.height = "0"; t.style.height = `${t.scrollHeight}px`; }, onkeydown: (e) => { e.stopPropagation(); if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); const v = t.value.trim(); if (!v) return; const m = { by: ME, t: v, at: "just now" }; if (c) c.list.push(m); else (n.comments ??= []).push({ id: uid(), list: [m] }); draw(); main.drawBar(); } if (e.key === "Escape") { if (c && !c.list.length) { dropThread(n, c); draw(); } else t.blur(); } } }); return el("div", { className: "cmf" }, face(ME, 24), t); };
  draw();
  sidePanel("Comments", list, el("button", { type: "button", className: "tbtn", text: doneToo ? "Hide settled" : "Settled too", onclick: () => { doneToo = !doneToo; showComments(n, at); } }));
  main.drawBar();
  if (at) { const e = list.querySelector(`[data-cm="${at}"]`); e?.scrollIntoView({ block: "nearest" }); if (e && !n.comments.find((c) => c.id === at)?.list.length) e.querySelector("textarea").focus(); }
}
function dropThread(n, c) { n.comments = n.comments.filter((x) => x !== c); n.blocks = n.blocks.map((b) => (b.text?.some((r) => r.cm === c.id) ? { ...b, text: b.text.map((r) => { const { cm, ...k } = r; return cm === c.id ? k : r; }) } : b)); changed(n.id); }
function newComment(ed, b) {
  const w = !b && (ed.where() ?? ed.kept), bl = b ?? (w && ed.get(w.id)); if (!bl) return;
  const s = w && w.s !== w.e ? w.s : 0, e = w && w.s !== w.e ? w.e : len(bl.text), c = { id: uid(), quote: plain(cut(bl.text, s, e)) || kindOf(bl.type)?.label || "Block", list: [] };
  (ed.page.comments ??= []).push(c);
  if (e > s) ed.edit((l) => ed.set(l, bl.id, { text: markRange(bl.text, s, e, "cm", c.id) }));
  hideBar(); showComments(ed.page, c.id);
}
function pageComment(n) { showComments(n); later(() => $(".newc textarea")?.focus()); }

function versionsOf(n) { const v = n.versions ?? [], now = { blocks: n.blocks, by: ME, day: TODAY, time: "Now", title: n.title, now: true }; return v.length && !n.touched ? [{ ...v[0], blocks: n.blocks, now: true }, ...v.slice(1)] : [now, ...v]; }
function showHistory() {
  if (!main.ed && !main.hist) return;
  peek?.leave(); peek = null; $(".sidep")?.remove(); side = "history";
  const n = main.page, vs = versionsOf(n);
  main.keepTop = main.hist ? main.keepTop : main.scroller.scrollTop;
  let at = 0, marks = true;
  const days = [...new Set(vs.map((v) => v.day))];
  const list = el("div", { className: "vlist", role: "listbox", ariaLabel: "Versions", tabIndex: 0, onkeydown: (e) => { const d = { ArrowDown: 1, ArrowUp: -1 }[e.key]; if (d) { e.preventDefault(); at = clamp(at + d, 0, vs.length - 1); show(); } if (e.key === "Escape") { e.stopPropagation(); closeSide(); } } });
  const go = el("button", { type: "button", className: "c-btn primary", text: "Restore this version", onclick: () => { const v = vs[at], a = n.blocks, t = n.title, b = v.blocks.map((x) => ({ ...x })), old = n.versions ?? []; const to = (bl, ti, ve) => () => { n.blocks = bl; n.title = ti; n.versions = ve; changed(n.id, "tree"); }; const nv = [{ blocks: b, by: ME, day: TODAY, time: "Now", title: v.title }, ...(n.touched || !old.length ? [{ blocks: a, by: ME, day: TODAY, time: "Before", title: t }] : []), ...old]; n.touched = false; to(b, v.title, nv)(); did(to(a, t, old), to(b, v.title, nv)); closeSide(); toast(`Back to ${sayDay(v.day)}, ${v.time}`, "Undo", undoLast); } });
  function show() {
    const v = vs[at], before = vs[at + 1];
    list.replaceChildren(...days.flatMap((d) => [el("h4", { text: sayDay(d) }), ...vs.map((x, i) => (x.day !== d ? null : el("button", { type: "button", tabIndex: -1, role: "option", ariaSelected: String(i === at), onclick: () => { at = i; show(); list.focus({ preventScroll: true }); } }, face(x.by, 24), el("span", {}, el("b", { text: x.now ? "This page now" : x.time }), el("small", { text: PEOPLE[x.by].name })), el("small", { className: "delta", text: vs[i + 1] ? delta(vs[i + 1].blocks, x.blocks) : "Made" })))).filter(Boolean)]));
    list.querySelector('[aria-selected="true"]')?.scrollIntoView({ block: "nearest" });
    go.disabled = Boolean(v.now);
    main.ed?.leave(); main.hist = true; main.root.classList.add("past");
    const p = { ...n, title: v.title, blocks: marks && before ? marked(before.blocks, v.blocks) : v.blocks.length ? v.blocks : [block("text")] };
    main.ed = new Editor(p, { readonly: true, scroller: main.scroller });
    while (main.sheet.children.length > 1) main.sheet.lastChild.remove();
    main.sheet.append(main.ed.root);
    main.look = ""; main.drawHead(); main.titleEl.textContent = v.title; main.outline?.remove();
    main.bar.replaceChildren(btn("back", "Back to the page", () => closeSide()), el("span", { className: "past-t" }, el("b", { text: v.now ? "This page now" : `${sayDay(v.day)}, ${v.time}` }), el("span", { className: "quiet", text: `by ${PEOPLE[v.by].name}` })), el("i", { className: "sp" }), phone() ? "" : el("button", { type: "button", className: "tbtn", onclick: () => { marks = !marks; show(); } }, el("span", { className: `sw${marks ? " on" : ""}` }), "Show changes"));
    const f = main.ed.root.querySelector(".bg-add, .bg-del, [data-bg=add], [data-bg=del]"); if (f && marks) f.scrollIntoView({ block: "center" }); else main.scroller.scrollTop = 0;
  }
  sidePanel("History", el("div", { className: "histp" }, list, el("footer", {}, go)));
  $(".sidep").classList.add("hp");
  show(); if (!phone()) list.focus({ preventScroll: true });
}
const sameB = (a, b) => a.type === b.type && a.checked === b.checked && JSON.stringify(a.text) === JSON.stringify(b.text) && a.pic === b.pic;
function delta(a, b) { const m = new Map(a.map((x) => [x.id, x])); let p = 0, r = 0, c = 0; for (const x of b) { const o = m.get(x.id); if (!o) p++; else { if (!sameB(o, x)) c++; m.delete(x.id); } } r = m.size; return [p ? `+${p}` : "", r ? `−${r}` : "", c ? `${c} changed` : ""].filter(Boolean).join(", ") || "No change"; }
// the newer page with what went still in it, crossed out
function marked(a, b) {
  const was = new Map(a.map((x) => [x.id, x])), now = new Set(b.map((x) => x.id)), out = [];
  let i = 0;
  const lost = (to) => { while (i < a.length && a[i].id !== to) { if (!now.has(a[i].id)) out.push({ ...a[i], col: undefined, id: `x${a[i].id}`, bg: "del", text: a[i].text.map((r) => ({ ...r, s: true })) }); i++; } i++; };
  for (const x of b) { const o = was.get(x.id); if (!o) { out.push({ ...x, bg: "add" }); continue; } lost(x.id); out.push(sameB(o, x) ? x : raw(o.text) === raw(x.text) && plain(o.text) === plain(x.text) ? { ...x, bg: "add" } : { ...x, text: wordDiff(o.text, x.text) }); }
  lost(null);
  return normal(out);
}
function wordDiff(a, b) {
  const split = (l) => l.flatMap((r) => (r.at ? [r] : r.t.match(/\S+\s*|\s+/g)?.map((t) => ({ ...r, t })) ?? [])), x = split(a), y = split(b), k = (r) => (r.at ? JSON.stringify(r.at) : r.t.trim() || " ");
  const L = Array.from({ length: x.length + 1 }, () => new Uint16Array(y.length + 1));
  for (let i = x.length - 1; i >= 0; i--) for (let j = y.length - 1; j >= 0; j--) L[i][j] = k(x[i]) === k(y[j]) ? L[i + 1][j + 1] + 1 : Math.max(L[i + 1][j], L[i][j + 1]);
  const out = []; let i = 0, j = 0;
  while (i < x.length || j < y.length) { if (i < x.length && j < y.length && k(x[i]) === k(y[j])) { out.push(y[j++]); i++; } else if (i < x.length && (j === y.length || L[i + 1][j] >= L[i][j + 1])) out.push({ ...x[i++], bg: "del", s: true }); else out.push({ ...y[j++], bg: "add" }); }
  return tidy(out);
}

// ---- search over everything: the field in the header ----
const sf = { titles: false, kind: "all", sort: "best" };
function searchAll(q) {
  const w = q.trim().toLowerCase(), out = [];
  if (!w) return recent.map(find).filter((n) => n && !gone(n)).slice(0, 8).map((n) => ({ n }));
  for (const n of pages.values()) {
    if (gone(n) || n.template || (sf.kind !== "all" && n.kind !== sf.kind)) continue;
    const t = (n.title || "").toLowerCase(), i = t.indexOf(w);
    let s = i === 0 ? 100 : i > 0 ? (t[i - 1] === " " ? 80 : 50) : 0, text = "", at = null;
    if (!s && !sf.titles) { const b = n.blocks?.find((x) => plain(x.text).toLowerCase().includes(w)); if (b) { s = 20; const p = plain(b.text), k = p.toLowerCase().indexOf(w); text = `${k > 30 ? "…" : ""}${p.slice(Math.max(0, k - 30), k + 60)}`; at = b.id; } }
    if (s) out.push({ n, s: s + (n.kind === "row" ? 0 : 5) + (n.fav ? 3 : 0), text, at });
  }
  out.sort((a, b) => (sf.sort === "new" ? a.n.at - b.n.at : b.s - a.s));
  return out.slice(0, 40);
}
let smenu = null;
function openSearch() {
  const f = $("c-header .search input");
  document.querySelector("c-header").classList.add("searching");
  if (document.activeElement !== f) f.focus();
  if (smenu) return;
  const tog = (l, on, run) => el("button", { type: "button", className: `fch${on ? " on" : ""}`, onmousedown: (e) => e.preventDefault(), onclick: () => { run(); foot(); smenu.find(f.value); } , text: l });
  const bar_ = el("div", { className: "sfoot" }), foot = () => bar_.replaceChildren(tog("Titles only", sf.titles, () => { sf.titles = !sf.titles; }), ...[["page", "Pages"], ["db", "Databases"], ["row", "Rows"]].map(([k, l]) => tog(l, sf.kind === k, () => { sf.kind = sf.kind === k ? "all" : k; })), el("i", { className: "sp" }), tog("Newest first", sf.sort === "new", () => { sf.sort = sf.sort === "new" ? "best" : "new"; }));
  foot();
  smenu = menu(() => { const r = $("c-header .search").getBoundingClientRect(), x = Math.max(8, (r.left + r.right) / 2 - 280); return { left: x, right: x + 560, top: r.top, bottom: r.bottom }; }, (q) => { const l = searchAll(q); return [...(q.trim() ? [] : [{ head: "Recent" }]), ...l.map(({ n, text, at }) => ({ label: name(n), glyph: n.icon || undefined, icon: n.icon ? undefined : n.kind === "db" ? "table" : "file", note: text || pathOf(n).map(name).join(" / ") || undefined, run: () => { endSearch(); openPage(n.id); if (at) main.ed?.goto(at); } })), q.trim() ? { line: true } : null, q.trim() ? { label: `New page "${q.trim()}"`, icon: "plus", run: () => { endSearch(); const n = addPage({ title: q.trim() }); changed("tree"); openPage(n.id); } } : null]; }, { passive: true, className: "psearch", width: 560, foot: bar_, onclose: () => { smenu = null; } });
  smenu.find(f.value);
}
function endSearch() { const f = $("c-header .search input"); f.value = ""; f.blur(); smenu?.close(); $("c-header").classList.remove("searching"); }

// ---- the sidebar ----
const open = new Set(["house"]), shutSec = new Set();
function drawSide() {
  const s = $(".pside"); if (!s) return;
  const top = s.querySelector(".tree")?.scrollTop ?? 0;
  const row = (n, lv, sec) => {
    const k = sec === "tree" ? kids(n.id) : [], on = open.has(n.id);
    return [el("div", { className: `pt${main?.page.id === n.id && sec === "tree" ? " on" : ""}`, role: "treeitem", tabIndex: main?.page.id === n.id ? 0 : -1, ariaExpanded: k.length ? String(on) : undefined, ariaLevel: String(lv + 1), dataset: { id: n.id, sec }, style: { "--lv": lv }, onclick: () => openPage(n.id), onkeydown: (e) => treeKey(e, n), oncontextmenu: (e) => { e.preventDefault(); sideMenu(n, { left: e.clientX, right: e.clientX, top: e.clientY, bottom: e.clientY }); }, onpointerdown: (e) => { if (!e.target.closest("button")) dragPage(e, n); } },
      sec === "tree" ? el("button", { type: "button", tabIndex: -1, className: `twist${on ? " open" : ""}${k.length ? "" : " none"}`, ariaLabel: on ? "Fold" : "Unfold", onclick: (e) => { e.stopPropagation(); if (on) open.delete(n.id); else open.add(n.id); drawSide(); } }, icon("tri", 12)) : null, el("span", { className: "pti" }, icoOf(n)), el("span", { className: "ptn", text: name(n) }), el("span", { className: "ptb" }, btn("more", "More", (e) => { e.stopPropagation(); sideMenu(n, e.currentTarget); }, { tabIndex: -1 }), n.kind === "page" && sec === "tree" ? btn("plus", "New page inside", (e) => { e.stopPropagation(); newPage(n.id); }, { tabIndex: -1 }) : null)), ...(on && sec === "tree" ? k.flatMap((c) => row(c, lv + 1, sec)) : [])];
  };
  const sect = (id, label, list, add) => (list.length || add ? [el("div", { className: "psec", dataset: { s: id } }, el("button", { type: "button", ariaExpanded: String(!shutSec.has(id)), text: label, onclick: () => { if (shutSec.has(id)) shutSec.delete(id); else shutSec.add(id); drawSide(); } }), add ? btn("plus", `New in ${label}`, () => newPage(null, id)) : null), ...(shutSec.has(id) ? [] : list)] : []);
  const all = [...pages.values()].filter((n) => !gone(n)), fav = all.filter((n) => n.fav), rec = recent.map(find).filter((n) => n && !gone(n)).slice(0, 4), bin_ = [...pages.values()].filter((n) => n.trash).length;
  s.replaceChildren(el("div", { className: "psize2", onpointerdown: (e) => { e.preventDefault(); const w0 = s.offsetWidth; drag(e, { move: (m, f) => document.documentElement.style.setProperty("--pside", `${clamp(w0 + m.clientX - f.x, 200, 420)}px`) }); } }), el("div", { className: "ptools" }, el("button", { type: "button", className: "c-btn primary newp", onclick: () => newPage() }, icon("plus", 16), "New page")),
    el("div", { className: "tree", role: "tree", ariaLabel: "Pages" }, ...sect("fav", "Favourites", fav.flatMap((n) => row(n, 0, "fav"))), ...sect("rec", "Recent", rec.flatMap((n) => row(n, 0, "rec"))), ...sect("private", "Private", kids(null, "private").flatMap((n) => row(n, 0, "tree")), true), ...sect("shared", "Shared", kids(null, "shared").flatMap((n) => row(n, 0, "tree")), true)),
    el("div", { className: "pfoot" }, el("button", { type: "button", className: "pt trashb", onclick: (e) => trashPop(e.currentTarget) }, el("span", { className: "pti" }, icon("trash", 16)), el("span", { className: "ptn", text: "Trash" }), bin_ ? el("span", { className: "count", text: String(bin_) }) : null)));
  s.querySelector(".tree").scrollTop = top;
}
function newPage(parent = null, section = "private") { const p = parent && find(parent), n = addPage({ parent, section: p?.section ?? section, order: -1 }); if (p) { open.add(parent); p.blocks = [...p.blocks, block("page", "", { page: n.id })]; changed(parent); } did(() => { n.trash = TODAY; changed("tree", n.id); }, () => { n.trash = null; changed("tree", n.id); }); changed("tree"); openPage(n.id, { title: true }); }
function sideMenu(n, a) { menu(a, [{ label: n.fav ? "Not a favourite" : "Favourite", icon: "star", run: () => setPage(n, { fav: !n.fav }) }, { line: true }, { label: "Rename", icon: "text", run: () => { const e = $(`.pt[data-id="${n.id}"]`) ?? $(".pside"); menu(e, [{ node: nameField(n.title, (t) => setPage(n, { title: t })) }], { width: 260 }); } }, { label: "Copy link", icon: "link", run: () => toast("Link copied") }, { label: "Duplicate", icon: "copy", hint: "Ctrl+D", run: () => copyPage(n.id) }, { label: "Move to", icon: "move", find: "Which page?", width: 280, sub: moveItems(n) }, phone() ? null : { label: "Open at the side", icon: "side", run: () => openPage(n.id, { side: true }) }, { line: true }, { label: "Move to trash", icon: "trash", danger: true, run: () => bin(n) }], { width: 220 }); }
function treeKey(e, n) {
  if (e.target !== e.currentTarget) return;
  const l = $$(".pside .tree .pt"), i = l.indexOf(e.currentTarget), k = e.key, stop = () => { e.preventDefault(); e.stopPropagation(); }, again = () => later(() => $(`.pt[data-id="${n.id}"][data-sec="${e.target.dataset.sec}"]`)?.focus());
  if (k === "ArrowDown" || k === "ArrowUp") { stop(); if (e.altKey) { const s = kids(n.parent, n.section), j = s.indexOf(n), to = k === "ArrowUp" ? s[j - 1] : s[j + 2]; if (k === "ArrowUp" ? j > 0 : j < s.length - 1) movePage(n.id, n.parent, to?.id); again(); } else l[i + (k === "ArrowDown" ? 1 : -1)]?.focus(); }
  else if (k === "ArrowRight") { stop(); open.add(n.id); drawSide(); again(); } else if (k === "ArrowLeft") { stop(); if (open.has(n.id)) { open.delete(n.id); drawSide(); again(); } else if (n.parent) $(`.pt[data-id="${n.parent}"][data-sec="tree"]`)?.focus(); }
  else if (k === "Enter" || k === " ") { stop(); openPage(n.id); } else if (k === "Delete" || k === "Backspace") { stop(); bin(n); } else if (k === "F2" || (mod(e) && k === "/")) { stop(); sideMenu(n, e.currentTarget); }
}
function dragPage(e, n) {
  if (n.kind === "row") return;
  let g = null, at = null;
  const clear = () => $$(".pt.over, .pt.up, .pt.dn").forEach((x) => x.classList.remove("over", "up", "dn"));
  drag(e, { scroller: () => $(".pside .tree"), start: (m) => { g = ghost(name(n), m); }, move: (m) => { g.to(m); clear(); at = null; dropLine(null); const t = document.elementFromPoint(m.clientX, m.clientY), p = t?.closest(".pt[data-id]"), sec = t?.closest(".psec");
    if (p && p.dataset.sec === "tree" && p.dataset.id !== n.id) { const o = find(p.dataset.id); if (isUnder(o.id, n.id)) return; const r = p.getBoundingClientRect(), y = (m.clientY - r.top) / r.height; if (y > .28 && y < .72 && o.kind === "page") { p.classList.add("over"); at = { into: o.id }; } else { p.classList.add(y < .5 ? "up" : "dn"); const s = kids(o.parent, o.section).filter((x) => x !== n), j = s.indexOf(o); at = { parent: o.parent, section: o.section, before: y < .5 ? o.id : s[j + 1]?.id }; } } else if (p && p.dataset.sec === "fav") { at = { fav: true }; p.classList.add("dn"); } else if (sec) at = sec.dataset.s === "fav" ? { fav: true } : { parent: null, section: sec.dataset.s };
    else { const ed = [peek?.ed, main?.ed].find((x) => x?.root.contains(t)); if (ed && !isUnder(ed.page.id, n.id)) { const d = dropAt(ed, m, new Set()); if (d && d.side !== "into") { dropLine(ed, d); at = { ed, d }; } } } },
    end: () => { g.gone(); clear(); dropLine(null); if (!at) return; if (at.fav) setPage(n, { fav: true }); else if (at.ed) { const b = block("text", [{ t: OBJ, at: { k: "page", id: n.id } }]); at.ed.edit((l) => l.push(b)); at.ed.moveTo([b.id], at.d); } else if (at.into) { open.add(at.into); movePage(n.id, at.into); toast(`Now inside "${name(find(at.into))}"`, "Undo", undoLast); } else { if (["private", "shared"].includes(at.section) && !at.parent) n.section = at.section; movePage(n.id, at.parent, at.before); } }, cancel: () => { g?.gone(); clear(); dropLine(null); } });
}
function trashPop(a) {
  const box = el("div", { className: "trashp" }), list = el("div", { className: "mlist" });
  const f = el("input", { type: "text", className: "mfind", placeholder: "Find in the trash", ariaLabel: "Find in the trash", dataset: { first: "1" }, oninput: () => draw() });
  const draw = () => { const l = [...pages.values()].filter((n) => n.trash && name(n).toLowerCase().includes(f.value.toLowerCase())).sort((x, y) => y.trash.localeCompare(x.trash)); list.replaceChildren(...(l.length ? l.map((n) => el("div", { className: "tri" }, icoOf(n), el("button", { type: "button", className: "ml", onclick: () => { closePops(); back(n); openPage(n.id); } }, name(n), el("small", { text: `${n.db ? `${name(find(n.db))}, ` : n.parent ? `${name(find(n.parent))}, ` : ""}${daysTo(n.trash, TODAY) ? `${sayDay(n.trash)}` : "today"}` })), el("button", { type: "button", className: "tbtn", text: "Put back", onclick: () => { back(n); draw(); toast(`"${name(n)}" is back`); } }), btn("x", "Delete for good", () => sure(n, draw)))) : [el("div", { className: "mnone", text: "Nothing here" })])); };
  const back = (n) => { const w = n.trash; const to = (t) => () => { n.trash = t; changed("tree", n.id, ...(n.db ? [`db:${n.db}`] : [])); }; if (n.parent && gone(find(n.parent))) n.parent = null; to(null)(); did(to(w), to(null)); };
  box.append(f, list, el("div", { className: "mfoot" }, el("span", { text: "Kept for 30 days" })));
  draw(); pop(a, box, { width: 360, label: "Trash" });
}
// the one question asked in a window of its own: what cannot be undone
function sure(n, after) {
  const d = el("dialog", { className: "sure" }, el("h3", { text: `Delete "${name(n)}" for good?` }), el("p", { text: "It is removed from all your devices and cannot come back." }), el("div", {}, el("button", { type: "button", className: "c-btn", text: "Keep", onclick: () => d.close() }), el("button", { type: "button", className: "c-btn danger", text: "Delete for good", onclick: () => { pages.delete(n.id); const db = dbs.get(n.db); if (db) db.rows = db.rows.filter((r) => r !== n.id); undoStack.length = redoStack.length = 0; changed("tree"); d.close(); after(); } })));
  d.addEventListener("close", () => d.remove()); d.addEventListener("pointerdown", (e) => e.stopPropagation()); document.body.append(d); d.showModal();
}

// ---- the bar above a phone's keyboard ----
let pbar = null;
function phoneBar() {
  const ed = active, w = ed?.where(), picked = ed?.sel.size ? [...ed.sel] : null;
  if (!phone() || !ed || ed.readonly || ed.page.locked || (!w && !picked)) { if (!pops.length) { pbar?.remove(); pbar = null; document.body.classList.remove("typing"); } return; }
  const key = `${w?.id}|${w?.s !== w?.e}|${picked?.join()}|${ed.get(w?.id)?.type}|${w && w.s !== w.e ? JSON.stringify(w) : ""}`;
  if (pbar?.key === key) return;
  pbar?.remove(); ed.kept = w;
  const ids = picked ?? [w.id], hold = { onpointerdown: (e) => e.preventDefault() }, B = (i, l, run) => btn(i, l, run, hold);
  const inner = picked ? [el("b", { text: `${ids.length} chosen` }), B("turn", "Change", (e) => blockMenu(ed, ids, e.currentTarget)), B("outdent", "Out", () => ed.shift(ids, -1)), B("indent", "In", () => ed.shift(ids, 1)), B("up", "Up", () => ed.nudge(ids, -1)), B("down", "Down", () => ed.nudge(ids, 1)), B("copy", "Duplicate", () => ed.double(ids)), B("trash", "Delete", () => ed.remove(ids))]
    : w.s !== w.e ? [...markButtons(ed, w), B("comment", "Comment", () => newComment(ed))]
      : [B("plus", "Add", (e) => menu(e.currentTarget, (q) => slashItems((k) => ed.make2(k, w.id))(q).filter((k) => !k.swatch), { find: "Find a kind of block" })), B("turn", "Turn into", (e) => menu(e.currentTarget, TURN.map((t) => ({ label: kindOf(t).label, icon: kindOf(t).icon, check: ed.get(w.id).type === t, run: () => { ed.focus(w.id, w.s); ed.turn([w.id], t); } })))), B("todo", "To-do", () => ed.turn([w.id], ed.get(w.id).type === "todo" ? "text" : "todo")), B("image", "Picture", (e) => mediaPicker(e.currentTarget, "image", (m) => { ed.edit((l) => l.splice(ed.end(ed.at(w.id)), 0, block(m.type, "", m))); })), B("at", "Mention", () => { ed.focus(w.id, w.s); inlinePick(ed, w.id, "@page"); }), B("outdent", "Out", () => ed.shift([w.id], -1)), B("indent", "In", () => ed.shift([w.id], 1)), B("undo", "Undo", undoLast), B("redo", "Redo", redoLast), B("up", "Move up", () => ed.nudge([w.id], -1)), B("down", "Move down", () => ed.nudge([w.id], 1)), B("more", "More", (e) => blockMenu(ed, [w.id], e.currentTarget))];
  pbar = el("div", { className: "pbar", role: "toolbar", ariaLabel: "Writing" }, el("div", { className: "pbs" }, ...inner), B("x", "Done", () => { document.activeElement.blur(); ed.pick([]); pbar?.remove(); pbar = null; }));
  pbar.key = key; document.body.append(pbar); document.body.classList.add("typing"); liftBar();
}
function liftBar() { const v = visualViewport; if (pbar && v) pbar.style.bottom = `${Math.max(0, innerHeight - v.height - v.offsetTop)}px`; }
visualViewport?.addEventListener("resize", liftBar); visualViewport?.addEventListener("scroll", liftBar);

// ---- light and dark, keys, and the start ----
const dark = (on) => { document.documentElement.classList.toggle("dark", on); try { localStorage.setItem("pm-dark", on ? "1" : "0"); } catch { /* from the disk */ } };
addEventListener("keydown", (e) => {
  const k = e.key.toLowerCase(), free = !e.target.closest?.("input, textarea");
  const hit = (f) => { e.preventDefault(); e.stopPropagation(); f(); };
  if (mod(e) && !e.shiftKey && !e.altKey && k === "k" && !(getSelection().toString() && e.target.closest(".txt"))) hit(openSearch);
  else if (mod(e) && k === "p" && !e.shiftKey) hit(openSearch);
  else if (mod(e) && k === "f" && main?.ed && !e.shiftKey) hit(() => findIn(peek ?? main));
  else if (mod(e) && e.shiftKey && k === "l") hit(() => dark(!document.documentElement.classList.contains("dark")));
  else if (mod(e) && k === "\\") hit(() => document.body.classList.toggle("noside"));
  else if (mod(e) && e.altKey && k === "n") hit(() => newPage());
  else if (mod(e) && k === "l" && !e.shiftKey) hit(() => toast("Link copied"));
  else if (mod(e) && k === "z" && free) hit(e.shiftKey ? redoLast : undoLast);
  else if (mod(e) && k === "y" && free) hit(redoLast);
}, true);
addEventListener("keydown", (e) => { if (e.key !== "Escape" || e.defaultPrevented) return; if (pops.length) closePops(pops.length - 1); else if (peek) closePeek(); else if (side) closeSide(); else document.body.classList.remove("drawer"); });
document.addEventListener("click", (e) => { const l = e.target.closest?.("[data-cm]"); $$(".cm.at").forEach((x) => x.classList.toggle("at", l && x.dataset.cm === l.dataset.cm)); });

function start() {
  madeUp();
  let d = null; try { d = localStorage.getItem("pm-dark"); } catch { /* from the disk */ }
  const q = new URLSearchParams(location.search);
  document.documentElement.classList.toggle("dark", q.has("dark") || (!q.has("light") && (d ? d === "1" : matchMedia("(prefers-color-scheme: dark)").matches)));
  const f = el("input", { type: "text", placeholder: "Search pages", ariaLabel: "Search pages", autocomplete: "off", spellcheck: false, onfocus: openSearch, onpointerdown: () => { if (document.activeElement === f) openSearch(); }, oninput: () => { if (!smenu) openSearch(); smenu.find(f.value); }, onkeydown: (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); endSearch(); } else smenu?.key(e); }, onblur: () => setTimeout(() => { if (document.activeElement !== f) { smenu?.close(); $("c-header").classList.remove("searching"); } }, 120) });
  document.body.append(el("c-header", {}, el("button", { type: "button", className: "home", onclick: () => openPage(kids(null, "private")[0].id) }, el("span", { className: "mark" }), el("span", { className: "name", text: "Pages" })), el("div", { className: "mid" }, el("label", { className: "search" }, icon("search", 16), f, el("kbd", { text: keyName("Ctrl+K") }))), el("div", { className: "end" }, el("button", { type: "button", className: "search-open", ariaLabel: "Search", onclick: openSearch }, icon("search")), el("button", { type: "button", className: "me", text: "D", ariaLabel: "You", onclick: (e) => menu(e.currentTarget, [{ label: "Dark", icon: "moon", hint: "Ctrl+Shift+L", on: document.documentElement.classList.contains("dark"), run: () => { closePops(); dark(!document.documentElement.classList.contains("dark")); } }, { label: "Undo", icon: "undo", hint: "Ctrl+Z", run: undoLast }, { label: "Redo", icon: "redo", hint: "Ctrl+Shift+Z", run: redoLast }], { side: "end", width: 240 }) }))),
    el("div", { className: "papp" }, el("aside", { className: "pside", ariaLabel: "Pages" }), el("div", { className: "dveil", onclick: () => document.body.classList.remove("drawer") }), el("main", { className: "panes" })));
  watchers.add((d2) => { if (d2.has("tree") || (main && d2.has(main.page.id))) drawSide(); });
  const first = find(location.hash.slice(1)) ? location.hash.slice(1) : "house";
  history.replaceState({ id: first }, "", `#${first}`);
  openPage(first, { back: true });
  document.fonts?.ready.then(() => main.view?.draw());
}
start();
