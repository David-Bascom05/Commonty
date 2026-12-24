// One value of a row: how it looks, and how it is changed where it stands. Cells,
// cards and a row's own page all use these
"use strict";

const chip = (label, color, cls = "") => el("span", { className: `chip c-${color ?? "grey"} ${cls}`, text: label });
function showCell(db, c, v, { row } = {}) {
  if (c.type === "check") return [el("span", { className: `tickv${v ? " on" : ""}`, role: "img", ariaLabel: v ? "Checked" : "Not checked" }, v ? icon("check", 12) : null)];
  if (emptyF(v)) return [];
  switch (c.type) {
    case "select": { const o = optOf(c, v); return o ? [chip(o.name, o.color)] : []; }
    case "status": { const o = optOf(c, v); return o ? [chip(o.name, o.color, "st")] : []; }
    case "multi": return v.map((x) => optOf(c, x)).filter(Boolean).map((o) => chip(o.name, o.color));
    case "person": case "by": return v.map((p) => el("span", { className: "who" }, face(p, 20), PEOPLE[p]?.name));
    case "relation": return v.map(find).filter((r) => r && !r.trash).map((r) => el("span", { className: "rel" }, r.icon ? el("span", { text: r.icon }) : icon("file", 14), el("u", { text: r.title || "Untitled" })));
    case "url": return [el("u", { className: "lnk", text: String(v).replace(/^https?:\/\//, "") })];
    case "email": case "phone": return [el("u", { className: "lnk", text: v })];
    case "files": return v.map((f) => (f.pic ? el("img", { className: "thumb", src: PICS[f.pic], alt: f.name }) : el("span", { className: "rel" }, icon("clip", 14), f.name)));
    default: {
      if ((c.type === "rollup" && c.format === "bar") || (c.type === "number" && c.format === "bar")) return [el("span", { className: "barv" }, el("i", {}, el("b", { style: { width: `${clamp(v, 0, 100)}%` } })), `${v}%`)];
      return [el("span", { className: "tv", text: sayCell(db, c, v) })];
    }
  }
}

// ---- changing a value where it stands ----
// `done(dir)`: "down", "right", "left" or nothing, once the person moves on
function editValue(anchor, db, c, rowId, { text, done, onclose } = {}) {
  const now = () => cellOf(db, rowId, c), put = (v) => setCells(db, [{ row: rowId, col: c.id, v }]);
  if (c.type === "formula") { formulaBox(anchor, db, c, rowId); return; }
  if (c.type === "rollup") { rollupMenu(anchor, db, c); return; }
  if (isMade(c)) return;
  if (c.type === "check") { put(!now()); return; }
  if (c.type === "date") { dayPicker(anchor, now(), put, { onclose, done }); return; }
  if (c.type === "files") {
    if (!now()?.length) { mediaPicker(anchor, "file", (m) => put([...(now() ?? []), { name: m.name ?? "File", pic: m.pic }])); return; }
    menu(anchor, () => [...(now() ?? []).map((f, i) => ({ label: f.name, icon: "clip", stay: true, more: () => put(now().filter((_, k) => k !== i)) })), { line: true }, { label: "Add a file", icon: "plus", run: () => mediaPicker(anchor, "file", (m) => put([...(now() ?? []), { name: m.name ?? "File", pic: m.pic }])) }], { width: 260, onclose });
    return;
  }
  if (["select", "multi", "status"].includes(c.type)) { optionMenu(anchor, db, c, now, put, { done, onclose, text }); return; }
  if (c.type === "person") { menu(anchor, (q) => Object.entries(PEOPLE).filter(([, p]) => p.name.toLowerCase().includes(q.toLowerCase())).map(([id, p]) => ({ label: p.name, node: undefined, icon: "person", check: (now() ?? []).includes(id), stay: true, run: () => { const v = now() ?? []; put(v.includes(id) ? v.filter((x) => x !== id) : [...v, id]); } })), { find: "Who?", width: 220, onclose, value: text ?? "" }); return; }
  if (c.type === "relation") {
    const there = dbs.get(c.target);
    if (!there) { menu(anchor, targetItems(db, c), { find: "Which database?" }); return; }
    menu(anchor, (q) => {
      const v = now() ?? [], w = q.trim().toLowerCase(), l = rowsOf(there).filter((r) => find(r).title.toLowerCase().includes(w));
      const it = (r) => ({ label: find(r).title || "Untitled", glyph: find(r).icon || undefined, icon: find(r).icon ? undefined : "file", check: v.includes(r), stay: true, run: () => put(v.includes(r) ? v.filter((x) => x !== r) : [...v, r]) });
      const on = l.filter((r) => v.includes(r)), off = l.filter((r) => !v.includes(r)).slice(0, 50);
      return [...(on.length ? [{ head: `${on.length} linked` }, ...on.map(it)] : []), ...(off.length ? [{ head: find(there.id).title || "Untitled" }, ...off.map(it)] : []), w ? { label: `New "${q.trim()}"`, icon: "plus", stay: true, run: () => { const r = addRow(there, { title: q.trim() }); put([...v, r.id]); } } : null];
    }, { find: `Find in ${find(there.id).title || "Untitled"}`, width: 280, onclose, value: text ?? "" });
    return;
  }
  // words and numbers: written in the cell itself
  const old = now(), start = text ?? (old === null || old === undefined ? "" : String(old));
  let off = false, dir = null;
  const t = el("textarea", { value: start, rows: 1, ariaLabel: c.name, inputMode: c.type === "number" ? "decimal" : c.type === "email" ? "email" : c.type === "phone" ? "tel" : c.type === "url" ? "url" : "text", dataset: { first: "1" },
    oninput: () => { t.style.height = "0"; t.style.height = `${t.scrollHeight}px`; },
    onkeydown: (e) => {
      e.stopPropagation();
      if (e.key === "Escape") { off = true; e.preventDefault(); p.close(); } else if (e.key === "Enter" && !e.shiftKey) { e.preventDefault(); dir = "down"; p.close(); } else if (e.key === "Tab") { e.preventDefault(); dir = e.shiftKey ? "left" : "right"; p.close(); }
    } });
  const box = () => { const r = (typeof anchor === "function" ? anchor() : anchor.getBoundingClientRect()); return { left: r.left, right: r.right, top: r.top, bottom: r.top - 4 }; };
  const w = (typeof anchor === "function" ? anchor() : anchor.getBoundingClientRect()).width;
  const p = pop(box, el("div", { className: "cellbox" }, t), { className: "incell", width: Math.max(w, 160), sheet: false, label: c.name, onclose: () => {
    if (!off && t.value !== start || (text !== undefined && !off)) {
      let v = t.value.trim();
      if (c.type === "number") { const n = Number(v.replace(/[€%\s]/g, "").replace(/,(?=\d{3}\b)/g, "").replace(",", ".")); v = v === "" ? null : Number.isFinite(n) ? n : old; if (v === old && t.value.trim() !== "" && !Number.isFinite(n)) toast("Only a number fits here"); }
      if (v !== old) put(v === "" ? (c.type === "title" ? "" : null) : v);
    }
    onclose?.(); if (dir) done?.(dir);
  } });
  t.dispatchEvent(new Event("input"));
  p.place(); t.focus(); t.setSelectionRange(text === undefined ? 0 : t.value.length, t.value.length);
}

// options: chosen, or made by typing a new word
const nextColor = (c) => COLORS.slice(1).concat("grey").find((x) => !(c.options ?? []).some((o) => o.color === x)) ?? COLORS[(c.options?.length ?? 0) % 9];
function addOption(db, c, name) { const o = { id: uid(), name, color: nextColor(c), ...(c.type === "status" ? { group: "To do" } : {}) }; editDb(db, () => { const k = colOf(db, c.id); (k.options ??= []).push(o); }); return o; }
function optionMenu(anchor, db, c0, now, put, { done, onclose, text } = {}) {
  const c = () => colOf(db, c0.id), many = c0.type === "multi";
  let m = null;
  const items = (q) => {
    const w = q.trim().toLowerCase(), v = now(), has = (id) => (many ? (v ?? []).includes(id) : v === id);
    const it = (o) => ({ label: o.name, chip: o.color, check: has(o.id), stay: many, more: (a) => optionEdit(a, db, c0.id, o.id, () => m?.draw()), run: () => { if (many) put(has(o.id) ? v.filter((x) => x !== o.id) : [...(v ?? []), o.id]); else { put(o.id); done?.(); } } });
    const l = (c().options ?? []).filter((o) => o.name.toLowerCase().includes(w));
    const same = l.some((o) => o.name.toLowerCase() === w);
    const make = w && !same ? { label: q.trim(), chip: nextColor(c()), hint: "New", stay: many, run: () => { const o = addOption(db, c(), q.trim()); if (many) { put([...(now() ?? []), o.id]); m.p.box.querySelector("input").value = ""; m.find(""); } else { put(o.id); done?.(); } } } : null;
    const list = c0.type === "status" && !w ? STATUS_GROUPS.flatMap((g) => { const k = l.filter((o) => o.group === g); return k.length ? [{ head: g }, ...k.map(it)] : []; }) : l.map(it);
    return [...list, make, !many && !emptyF(v) && !w ? { line: true } : null, !many && !emptyF(v) && !w ? { label: "Clear", icon: "x", run: () => put(null) } : null, !list.length && !make ? { node: el("div", { className: "mnone", text: "Type to make the first" }) } : null];
  };
  m = menu(anchor, items, { find: "Find or make one", width: 260, onclose, value: text ?? "" });
  return m;
}
function optionEdit(a, db, colId, id, after) {
  const col = () => colOf(db, colId), o = () => optOf(col(), id);
  const set = (more) => { editDb(db, () => Object.assign(o(), more)); after?.(); };
  const name = nameField(o().name, (t) => t && set({ name: t }));
  menu(a, [{ node: name }, { label: "Delete", icon: "trash", danger: true, run: () => { editDb(db, () => { col().options = col().options.filter((x) => x.id !== id); }); after?.(); } },
    ...(col().type === "status" ? [{ head: "Counts as" }, ...STATUS_GROUPS.map((g) => ({ label: g, check: o().group === g, run: () => set({ group: g }) }))] : []),
    { head: "Colour" }, ...COLORS.map((c) => ({ label: cap(c), swatch: `bg-${c}`, check: o().color === c, run: () => set({ color: c }) }))], { over: pops.length, width: 200, side: "right" });
}
// a name at the top of a menu, kept as it is typed
function nameField(value, put, { hint = "Name", ic } = {}) {
  let was = value;
  const save = () => { const t = f.value.trim(); if (t !== was) { was = t; put(t); } };
  const f = el("input", { type: "text", className: "mfind", value, placeholder: hint, ariaLabel: hint, dataset: { first: "1" }, onblur: save, onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); e.stopPropagation(); save(); closePops(Math.max(0, pops.findIndex((p) => p.box.contains(f)))); } else if (e.key === "Escape") save(); else if (!["ArrowDown", "ArrowUp"].includes(e.key)) e.stopPropagation(); } });
  later(() => { if (document.activeElement === f) f.select(); });
  return ic ? el("div", { className: "mname" }, icon(ic, 16), f) : f;
}

// ---- columns ----
const typeItems = (pick, now) => Object.entries(TYPES).filter(([k]) => k !== "title").map(([k, [l, i]]) => ({ label: l, icon: i, check: now === k, words: { multi: "tags labels", check: "yes no tick", files: "photos pdf media", relation: "link database", rollup: "sum total lookup", formula: "calculate", select: "option choice", url: "web address" }[k], run: () => pick(k) }));
function turnCol(db, id, type) {
  const c = colOf(db, id), was = c.type;
  if (was === type) return;
  const vals = new Map(rowsOf(db).map((r) => [r, cellOf(db, r, c)])), words = new Map([...vals].map(([r, v]) => [r, sayCell(db, c, v)]));
  const cells = new Map();
  let options = c.options && ["select", "multi", "status"].includes(type) ? c.options.map((o) => ({ ...o, ...(type === "status" && !o.group ? { group: "To do" } : {}) })) : undefined;
  if (["select", "multi", "status"].includes(type)) {
    if (!options) { options = type === "status" ? statusOptions() : []; for (const w of words.values()) for (const n of (type === "multi" ? w.split(/,\s*/) : [w])) if (n && options.length < 100 && !options.some((o) => o.name === n)) options.push({ id: uid(), name: n.slice(0, 80), color: COLORS[(options.length + 1) % 9], ...(type === "status" ? { group: "To do" } : {}) }); }
    for (const [r, w] of words) { const ids = w.split(/,\s*/).map((n) => options.find((o) => o.name === n)?.id).filter(Boolean); cells.set(r, type === "multi" ? ids : options.find((o) => o.name === w)?.id ?? ids[0] ?? null); }
  } else for (const [r, w] of words) {
    const v = vals.get(r);
    cells.set(r, type === "number" ? (typeof v === "number" ? v : typeof v === "boolean" ? Number(v) : w && Number.isFinite(parseFloat(w.replace(/[€,]/g, ""))) ? parseFloat(w.replace(/[€,]/g, "")) : null) : type === "date" ? (v?.a ? v : readDay(w) ? { a: readDay(w) } : null) : type === "check" ? Boolean(v) && w !== "0" : type === "person" ? Object.entries(PEOPLE).filter(([, p]) => w.includes(p.name)).map(([k]) => k) : ["relation", "files"].includes(type) ? [] : w || null);
  }
  editDb(db, () => { const k = colOf(db, id); k.type = type; k.options = options; delete k.format; if (type === "formula") k.formula ??= ""; if (type === "rollup") { const rel = db.cols.find((x) => x.type === "relation"); Object.assign(k, { relation: rel?.id, prop: "name", fn: "count" }); } });
  if (!isMade({ type })) { const u = undoStack.pop(); const before = [...cells.keys()].map((r) => [r, find(r).cells?.[id]]); const go = () => cells.forEach((v, r) => { find(r).cells = { ...find(r).cells, [id]: v }; }); go(); did(() => { before.forEach(([r, v]) => { find(r).cells = { ...find(r).cells, [id]: v }; }); u.undo(); }, () => { go(); u.redo(); }); }
}
function addCol(db, v, { at, type = "text", name } = {}) {
  const c = { id: uid(), name: name ?? "", type };
  editDb(db, () => { db.cols.push(c); const w = db.views.find((x) => x.id === v.id); const ids = viewCols(db, w).map((x) => x.id).filter((x) => x !== c.id); ids.splice(at === undefined ? ids.length : ids.indexOf(at.id) + (at.after ? 1 : 0), 0, c.id); w.order = ids; });
  return c;
}
const numberFormats = [[undefined, "Plain"], ["euro", "Euro"], ["percent", "Percent"], ["bar", "Bar"]];
function targetItems(db, c) { return [...dbs.values()].filter((d) => !gone(find(d.id))).map((d) => ({ label: find(d.id).title || "Untitled", glyph: find(d.id).icon || undefined, icon: find(d.id).icon ? undefined : "table", note: d.id === db.id ? "This one" : undefined, run: () => { const back = uid(); editDb(db, () => { Object.assign(colOf(db, c.id), { type: "relation", target: d.id, back: d.id === db.id ? undefined : back }); }); if (d.id !== db.id) editDb(d, () => d.cols.push({ id: back, name: find(db.id).title || "Linked", type: "relation", target: db.id, back: c.id })); } })); }
function rollupItems(db, c) {
  const rels = db.cols.filter((x) => x.type === "relation" && dbs.get(x.target)), k = () => colOf(db, c.id), rel = colOf(db, k().relation), there = rel && dbs.get(rel.target), set = (m) => editDb(db, () => Object.assign(k(), m));
  if (!rels.length) return [{ node: el("div", { className: "mnone", text: "Add a relation first; then this looks through it" }) }];
  return [{ label: "Through", icon: "relation", value: rel?.name ?? "Choose", sub: rels.map((r) => ({ label: r.name, check: r.id === k().relation, run: () => set({ relation: r.id, prop: "name" }) })) },
    there ? { label: "Column", icon: "columns", value: colOf(there, k().prop)?.name ?? "Choose", sub: there.cols.map((x) => ({ label: x.name, icon: TYPES[x.type][1], check: x.id === k().prop, run: () => set({ prop: x.id, format: x.format }) })) } : null,
    { label: "Work out", icon: "sum", value: ROLLS[k().fn], sub: Object.entries(ROLLS).map(([f, l]) => ({ label: l, check: f === k().fn, run: () => set({ fn: f, format: f === "percent" ? "bar" : k().format === "bar" ? undefined : k().format }) })) }];
}
function rollupMenu(anchor, db, c) { menu(anchor, rollupItems(db, c), { width: 260 }); }
// what a kind of column has to say about itself
function colSettings(db, c, anchor) {
  if (c.type === "number" || c.type === "formula") return [...(c.type === "formula" ? [{ label: "Edit the formula", icon: "formula", run: () => formulaBox(anchor, db, c, rowsOf(db)[0]) }] : []), { label: "Shown as", icon: "number", value: numberFormats.find(([f]) => f === c.format)?.[1] ?? "Plain", sub: numberFormats.map(([f, l]) => ({ label: l, check: c.format === f, run: () => editDb(db, () => { colOf(db, c.id).format = f; }) })) }];
  if (["select", "multi", "status"].includes(c.type)) return [{ label: "Options", icon: "select", sub: () => [...(colOf(db, c.id).options ?? []).map((o) => ({ label: o.name, chip: o.color, stay: true, run: (row) => optionEdit(row, db, c.id, o.id), more: (a) => optionEdit(a, db, c.id, o.id) })), { label: "Add an option", icon: "plus", stay: true, run: (row) => { const o = addOption(db, colOf(db, c.id), "New"); optionEdit(row, db, c.id, o.id); } }] }];
  if (c.type === "relation") return [{ label: "Linked to", icon: "relation", value: find(c.target)?.title ?? "Choose", sub: targetItems(db, c) }];
  if (c.type === "rollup") return rollupItems(db, c);
  return [];
}
function dropCol(db, c) { editDb(db, () => { db.cols = db.cols.filter((x) => x.id !== c.id); db.views.forEach((v) => { v.sorts = v.sorts.filter((s) => s.col !== c.id); if (v.group === c.id) v.group = v.type === "board" ? db.cols.find((x) => x.options)?.id ?? null : null; if (v.date === c.id) v.date = db.cols.find((x) => x.type === "date")?.id; }); }); toast(`"${c.name || "Column"}" is gone`, "Undo", undoLast); }
const CALCS = { count: "Count all", filled: "Count filled", empty: "Count empty", unique: "Count different" }, CALCN = { sum: "Sum", avg: "Average", median: "Median", min: "Least", max: "Most" }, CALCD = { first: "Earliest", last: "Latest" };
const isNum = (c) => c.type === "number" || (c.type === "rollup" && !["show", "first", "last"].includes(c.fn)) || (c.type === "formula");
const calcItems = (vw, c) => [{ label: "Nothing", check: !vw.v.calc[c.id], run: () => vw.setView((v) => { delete v.calc[c.id]; }) }, ...Object.entries({ ...CALCS, ...(["status", "check"].includes(c.type) ? { percent: "Percent done" } : {}), ...(isNum(c) ? CALCN : {}), ...(c.type === "date" ? CALCD : {}) }).map(([k, l]) => ({ label: l, check: vw.v.calc[c.id] === k, run: () => vw.setView((v) => { v.calc[c.id] = k; }) }))];

// the menu under a column's name; for one just made, its kinds stand open
function colMenu(vw, c, anchor, { fresh } = {}) {
  const db = vw.db, v = vw.v, setName = (t) => editDb(db, () => { const k = colOf(db, c.id); if (k) k.name = t || TYPES[k.type][0]; });
  const pickType = (k) => { turnCol(db, c.id, k); later(() => { const a = vw.headAt(c.id), now = colOf(db, c.id); if (now && !now.name) editDb(db, () => { colOf(db, c.id).name = TYPES[k][0]; }); if (k === "relation") menu(a, targetItems(db, now), { find: "Which database?", width: 260 }); else if (k === "rollup") rollupMenu(a, db, now); else if (k === "formula") formulaBox(a, db, now, rowsOf(db)[0]); }); };
  if (fresh) { menu(anchor, [{ node: nameField(c.name, setName, { hint: "Name of the column", ic: TYPES[c.type][1] }) }, { head: "Kind" }, ...typeItems(pickType, c.type)], { width: 240, onclose: () => { const k = colOf(db, c.id); if (k && !k.name) { k.name = "Text"; changed(`db:${db.id}`); } } }); return; }
  const title = c.type === "title", i = vw.cols.indexOf(c);
  const sort = (desc) => () => vw.setView((x) => { x.sorts = [{ col: c.id, desc }, ...x.sorts.filter((s) => s.col !== c.id)]; });
  menu(anchor, [{ node: nameField(c.name, setName, { ic: TYPES[c.type][1] }) },
    title ? null : { label: "Kind", icon: TYPES[c.type][1], value: TYPES[c.type][0], sub: typeItems(pickType, c.type), find: "Find a kind" }, ...colSettings(db, c, anchor), { line: true },
    { label: "Filter", icon: "filter", run: () => vw.addRule(c.id) },
    { label: ["number", "rollup"].includes(c.type) ? "Low to high" : c.type === "date" ? "Early to late" : "Sort A to Z", icon: "sort", run: sort(false) }, { label: ["number", "rollup"].includes(c.type) ? "High to low" : c.type === "date" ? "Late to early" : "Sort Z to A", icon: "sort", run: sort(true) },
    ["formula", "rollup", "title", "text", "files"].includes(c.type) ? null : { label: v.group === c.id ? "Stop grouping" : "Group by this", icon: "group", run: () => vw.setView((x) => { x.group = v.group === c.id ? null : c.id; }) },
    { label: "Total", icon: "sum", value: { ...CALCS, ...CALCN, ...CALCD, percent: "Percent done" }[v.calc[c.id]] ?? "", sub: calcItems(vw, c) }, { line: true },
    title ? null : { label: "Hide", icon: "hide", run: () => vw.setView((x) => { x.hidden.push(c.id); }) }, { label: "Wrap words", icon: "wrap", on: v.wrap?.includes(c.id), run: () => { vw.setView((x) => { x.wrap = x.wrap?.includes(c.id) ? x.wrap.filter((k) => k !== c.id) : [...(x.wrap ?? []), c.id]; }); closePops(); } },
    title ? null : { label: "Insert left", icon: "plus", run: () => vw.newCol({ id: c.id }) }, { label: "Insert right", icon: "plus", run: () => vw.newCol({ id: c.id, after: true }) },
    i > 1 ? { label: "Move left", icon: "move", run: () => vw.shiftCol(c.id, -1) } : null, i > 0 && i < vw.cols.length - 1 ? { label: "Move right", icon: "move", run: () => vw.shiftCol(c.id, 1) } : null,
    title ? null : { label: "Duplicate", icon: "copy", run: () => { const n = { ...structuredClone(c), id: uid(), name: `${c.name} (copy)`, back: undefined }; const vals = rowsOf(db).map((r) => [r, find(r).cells?.[c.id]]); editDb(db, () => { db.cols.splice(db.cols.indexOf(colOf(db, c.id)) + 1, 0, n); }); vals.forEach(([r, x]) => { find(r).cells = { ...find(r).cells, [n.id]: x }; }); } },
    title ? null : { label: "Delete", icon: "trash", danger: true, run: () => dropCol(db, c) }], { width: 240 });
}

// ---- a formula, with help while it is written ----
function formulaBox(anchor, db, c, rowId) {
  let at = 0, shown = [];
  const t = el("textarea", { className: "fsrc", value: colOf(db, c.id).formula ?? "", rows: 2, spellcheck: false, ariaLabel: "Formula", placeholder: "Pick a column or type", dataset: { first: "1" } });
  const res = el("div", { className: "fres" }), list = el("div", { className: "mlist fhelp" }), about = el("div", { className: "fabout" });
  const word = () => { const left = t.value.slice(0, t.selectionStart), p = /prop\("([^"]*)$/.exec(left), w = /([A-Za-z_]\w*)$/.exec(left); return p ? { q: p[1], from: t.selectionStart - p[0].length, prop: true } : w ? { q: w[1], from: t.selectionStart - w[1].length } : { q: "", from: t.selectionStart }; };
  const insert = (it) => { const w = word(), end = t.value.slice(t.selectionStart), tail = w.prop ? end.replace(/^"?\)?/, "") : end; const put = it.col ? `prop("${it.col}")` : `${it.fn}(`; t.value = t.value.slice(0, w.from) + put + (it.fn && !/^\s*\(/.test(tail) ? `)${tail}` : tail); const p = w.from + put.length + (it.fn === "now" ? 1 : 0); t.focus(); t.setSelectionRange(p, p); at = 0; draw(); };
  function draw() {
    const w = word(), q = w.q.toLowerCase();
    const cols = db.cols.filter((x) => x.id !== c.id && x.name.toLowerCase().includes(q)).map((x) => ({ col: x.name, icon: TYPES[x.type][1], label: x.name, val: rowId ? sayCell(db, x, cellOf(db, rowId, x)) : "" }));
    const fns = w.prop ? [] : Object.entries(FN).filter(([k]) => k !== "prop" && !["and", "or", "not"].includes(k) && k.toLowerCase().startsWith(q)).map(([k, [s, d]]) => ({ fn: k, icon: "formula", label: s, val: d }));
    shown = [...cols, ...fns]; at = clamp(at, 0, Math.max(0, shown.length - 1));
    list.replaceChildren(...(cols.length ? [el("div", { className: "mhead", text: "Columns" })] : []), ...shown.flatMap((it, i) => [i === cols.length ? el("div", { className: "mhead", text: "Functions" }) : null, el("button", { type: "button", tabIndex: -1, className: `mi${i === at ? " at" : ""}`, onmousedown: (e) => e.preventDefault(), onclick: () => insert(it) }, icon(it.icon, 16), el("span", { className: `ml${it.fn ? " mono" : ""}`, text: it.label }), el("span", { className: "mval", text: it.val }))]).filter(Boolean));
    list.querySelector(".at")?.scrollIntoView({ block: "nearest" });
    res.className = "fres";
    if (!t.value.trim()) { res.textContent = "The answer shows here"; } else try { const v = formulaValue(db, rowId, t.value, 0, c.id); res.replaceChildren(icon("check", 14), el("b", { text: sayCell(db, { ...colOf(db, c.id), type: "formula" }, v) || "Empty" }), el("span", { text: rowId ? `for ${find(rowId).title || "Untitled"}` : "" })); } catch (e) { res.className = "fres bad"; res.replaceChildren(el("b", { text: e.message }), el("span", { text: `at ${(e.at ?? 0) + 1}` })); }
  }
  const save = () => { if (t.value !== (colOf(db, c.id)?.formula ?? "")) editDb(db, () => { colOf(db, c.id).formula = t.value; }); };
  t.addEventListener("input", () => { at = 0; draw(); }); t.addEventListener("click", draw);
  t.addEventListener("keydown", (e) => {
    e.stopPropagation();
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { e.preventDefault(); at = (at + (e.key === "ArrowDown" ? 1 : -1) + shown.length) % Math.max(1, shown.length); draw(); }
    else if ((e.key === "Enter" && !mod(e) || e.key === "Tab") && word().q && shown[at]) { e.preventDefault(); insert(shown[at]); }
    else if (e.key === "Enter") { e.preventDefault(); p.close(); } else if (e.key === "Escape") { e.preventDefault(); p.close(); }
  });
  const p = pop(anchor, el("div", { className: "fbox" }, t, res, list, about, el("div", { className: "ffoot" }, el("button", { type: "button", className: "c-btn primary", text: "Done", onclick: () => p.close() }))), { width: 420, label: "Formula", onclose: save });
  draw(); p.place(); t.focus();
}

// ---- a row's values at the top of its page ----
function propList(row, ro) {
  const db = dbs.get(row.db), box = el("div", { className: "props" });
  let all = false;
  const draw = () => {
    const cols = db.cols.filter((c) => c.type !== "title"), short = cols.length > 8 && !all ? cols.slice(0, 7) : cols;
    box.replaceChildren(...short.map((c) => {
      const val = el("button", { type: "button", className: "pval", disabled: ro, dataset: { col: c.id }, ariaLabel: `${c.name}: ${sayCell(db, c, cellOf(db, row.id, c)) || "empty"}`, onclick: () => editValue(() => (box.querySelector(`[data-col="${c.id}"]`) ?? box).getBoundingClientRect(), db, c, row.id, {}) }, ...showCell(db, c, cellOf(db, row.id, c)));
      if (!val.childNodes.length) val.append(el("span", { className: "none", text: "Empty" }));
      return el("div", { className: "prow" }, el("button", { type: "button", className: "pkey", disabled: ro, onclick: (e) => propMenu(db, c, e.currentTarget) }, icon(TYPES[c.type][1], 16), el("span", { text: c.name })), val);
    }), el("div", { className: "prow" }, ro ? null : el("button", { type: "button", className: "pkey add", onclick: (e) => { const a = e.currentTarget; menu(a, typeItems((k) => { const c = { id: uid(), name: TYPES[k][0], type: k }; editDb(db, () => db.cols.push({ ...c, type: "text" })); if (k !== "text") turnCol(db, c.id, k); later(() => { const e2 = box.querySelector(`[data-col="${c.id}"]`)?.previousSibling; if (e2) propMenu(db, colOf(db, c.id), e2); }); }), { find: "Which kind?" }); } }, icon("plus", 16), el("span", { text: "Add a column" })),
      cols.length > 8 ? el("button", { type: "button", className: "pkey", text: all ? "Show fewer" : `${cols.length - 7} more`, onclick: () => { all = !all; draw(); } }) : null));
  };
  draw();
  return { box, draw };
}
function propMenu(db, c, a) { menu(a, [{ node: nameField(c.name, (t) => t && editDb(db, () => { colOf(db, c.id).name = t; }), { ic: TYPES[c.type][1] }) }, { label: "Kind", icon: TYPES[c.type][1], value: TYPES[c.type][0], find: "Find a kind", sub: typeItems((k) => turnCol(db, c.id, k), c.type) }, ...colSettings(db, c, a), { line: true }, { label: "Delete", icon: "trash", danger: true, run: () => dropCol(db, c) }], { width: 240 }); }
