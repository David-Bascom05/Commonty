// What the mock holds: pages, blocks, databases. A page is a flat list of blocks;
// `lv` is how far in one stands, `col` which column of which row of columns
"use strict";

const PEOPLE = { d: { name: "David", c: "green" }, m: { name: "Mara", c: "purple" }, j: { name: "Jonas", c: "orange" }, l: { name: "Lena", c: "blue" } };
const ME = "d";
const face = (id, size = 20) => el("span", { className: `face f-${PEOPLE[id]?.c ?? "grey"}`, text: PEOPLE[id]?.name[0] ?? "?", title: PEOPLE[id]?.name ?? "", style: { "--s": `${size}px` } });

const pages = new Map();   // id → { id, title, icon, cover, kind: "page"|"db"|"row", parent, section, blocks, at, fav, trash, ... }
const dbs = new Map();     // id → { id, cols, rows, views, templates }
let recent = [];
const find = (id) => pages.get(id);
const block = (type, text = "", more = {}) => ({ id: uid(), type, text: T(text), ...more });

const watchers = new Set();
let dirty = new Set(), queued = false;
// `what`: "tree", a page's id, or "db:<id>"; drawn once per frame, however much changed
function changed(...what) {
  what.forEach((w) => dirty.add(w));
  if (queued) return;
  queued = true;
  requestAnimationFrame(drawChanged);
}
function drawChanged() { if (!queued) return; queued = false; const d = dirty; dirty = new Set(); for (const w of [...watchers]) w(d); }

function addPage(p) {
  const n = { id: uid(), title: "", icon: "", kind: "page", section: "private", parent: null, blocks: [], at: 0, order: pages.size, comments: [], ...p };
  if (!n.blocks.length && n.kind !== "db") n.blocks = [block("text")];
  pages.set(n.id, n);
  return n;
}
const kids = (id, section) => [...pages.values()].filter((n) => !n.trash && n.kind !== "row" && (n.parent ?? null) === id && (id || n.section === section)).sort((a, b) => a.order - b.order);
const pathOf = (n) => { const out = []; for (let p = n && find(n.kind === "row" ? n.db : n.parent), i = 0; p && i < 50; p = find(p.parent), i++) out.unshift(p); return out; };
const isUnder = (id, top) => { for (let n = find(id), i = 0; n && i < 50; n = find(n.parent ?? n.db), i++) if (n.id === top) return true; return false; };
const gone = (n) => { for (let p = n, i = 0; p && i < 50; p = find(p.parent ?? p.db), i++) if (p.trash) return true; return false; };

function trashPage(id, quiet) {
  const n = find(id);
  if (!n) return;
  const was = n.trash;
  const go = () => { n.trash = TODAY; changed("tree", id, ...(n.db ? [`db:${n.db}`] : [])); };
  const back = () => { n.trash = was; changed("tree", id, ...(n.db ? [`db:${n.db}`] : [])); };
  go(); did(back, go);
  if (!quiet) toast(`"${n.title || "Untitled"}" is in the trash`, "Undo", undoLast);
}
function movePage(id, parent, before) {
  const n = find(id);
  if (parent && isUnder(parent, id)) return false;
  const was = { parent: n.parent, order: n.order, section: n.section };
  const sec = parent ? find(parent).section : n.section;
  const to = () => {
    Object.assign(n, { parent, section: sec });
    const list = kids(parent, sec).filter((x) => x !== n);
    const i = before ? list.findIndex((x) => x.id === before) : list.length;
    list.splice(i < 0 ? list.length : i, 0, n);
    list.forEach((x, k) => { x.order = k; });
    changed("tree", id);
  };
  // the line in the parent goes with it
  const old = was.parent && was.parent !== parent && find(was.parent), nw = parent && was.parent !== parent && find(parent);
  const oldB = old && old.blocks, nwB = nw && nw.blocks;
  const both = () => { to(); if (oldB) old.blocks = oldB.filter((b) => !(b.type === "page" && b.page === id)); if (nwB && !nwB.some((b) => b.type === "page" && b.page === id)) nw.blocks = [...nwB, block("page", "", { page: id })]; changed(old?.id, nw?.id); };
  both();
  did(() => { Object.assign(n, was); if (oldB) old.blocks = oldB; if (nwB) nw.blocks = nwB; changed("tree", id, old?.id, nw?.id); }, both);
  return true;
}
const cloneBlocks = (list) => { const g = new Map(); return list.map((b) => ({ ...structuredClone(b), id: uid(), ...(b.col ? { col: { ...b.col, g: g.get(b.col.g) ?? g.set(b.col.g, uid()).get(b.col.g) } } : {}) })); };
function copyPage(id) {
  const n = find(id);
  const c = addPage({ ...n, id: uid(), title: `${n.title} (copy)`, blocks: cloneBlocks(n.blocks), order: n.order + .5, fav: false, comments: [] });
  if (n.kind === "db") dbs.set(c.id, { ...structuredClone(dbs.get(id)), id: c.id });
  did(() => { c.trash = TODAY; changed("tree"); }, () => { c.trash = null; changed("tree"); });
  changed("tree");
  return c;
}

// ---- links: who points here ----
function linksTo(id) {
  const out = [];
  for (const n of pages.values()) {
    if (n.id === id || gone(n)) continue;
    const b = n.blocks?.find((x) => x.text?.some((r) => r.at?.k === "page" && r.at.id === id));
    if (b) out.push({ page: n, text: plain(b.text) });
  }
  return out;
}

// ---- databases ----
const TYPES = {
  title: ["Name", "text"], text: ["Text", "text"], number: ["Number", "number"], select: ["Select", "select"], multi: ["Multi-select", "bullets"], status: ["Status", "status"], date: ["Date", "calendar"], person: ["Person", "person"], files: ["Files", "clip"], check: ["Checkbox", "todo"], url: ["Link", "link"], email: ["Email", "at"], phone: ["Phone", "phone"], formula: ["Formula", "formula"], relation: ["Relation", "relation"], rollup: ["Roll up", "rollup"], created: ["Created", "clock"], edited: ["Last edited", "clock"], by: ["Created by", "person"], id: ["ID", "number"],
};
const VIEWS = { table: ["Table", "table"], board: ["Board", "board"], list: ["List", "list"], gallery: ["Gallery", "gallery"], calendar: ["Calendar", "calendar"], timeline: ["Timeline", "timeline"] };
const STATUS_GROUPS = ["To do", "In progress", "Done"];
const colOf = (db, id) => db.cols.find((c) => c.id === id);
const optOf = (col, id) => col?.options?.find((o) => o.id === id);
const isMade = (c) => ["formula", "rollup", "created", "edited", "by", "id"].includes(c.type);
const newView = (type, more = {}) => ({ id: uid(), type, name: VIEWS[type][0], filter: { op: "and", of: [] }, sorts: [], hidden: [], order: [], widths: {}, calc: {}, group: null, ...more });
function viewCols(db, v) {
  const rank = (c) => { const i = v.order.indexOf(c.id); return c.type === "title" ? -1 : i < 0 ? 1000 + db.cols.indexOf(c) : i; };
  return [...db.cols].sort((a, b) => rank(a) - rank(b)).filter((c) => c.type === "title" || !v.hidden.includes(c.id));
}
const rowsOf = (db) => db.rows.filter((r) => !find(r)?.trash);
function cellOf(db, rowId, c, deep = 0) {
  const r = find(rowId);
  if (!r || !c) return null;
  if (c.type === "title") return r.title;
  if (c.type === "created") return { a: r.made ?? TODAY };
  if (c.type === "edited") return { a: r.edited ?? r.made ?? TODAY };
  if (c.type === "by") return [r.by ?? ME];
  if (c.type === "id") return `${c.prefix ?? "ID"}-${r.no ?? 0}`;
  if (c.type === "rollup") return deep > 5 ? null : rollup(db, rowId, c, deep);
  if (c.type === "formula") { try { return formulaValue(db, rowId, c.formula, deep, c.id); } catch { return null; } }
  return r.cells?.[c.id] ?? null;
}
function formulaValue(db, rowId, src, deep = 0, own) {
  if (!src?.trim()) return null;
  return evalF(parseF(src), (name, at) => {
    const c = db.cols.find((x) => x.name === name) ?? db.cols.find((x) => x.name.toLowerCase() === String(name).toLowerCase());
    if (!c) throw new FErr(`There is no column "${name}"`, at);
    if (c.id === own || deep > 5) throw new FErr("This formula asks for itself", at);
    return forFormula(db, c, cellOf(db, rowId, c, deep + 1));
  });
}
function forFormula(db, c, v) {
  if (c.type === "select" || c.type === "status") return optOf(c, v)?.name ?? null;
  if (c.type === "multi") return (v ?? []).map((x) => optOf(c, x)?.name).filter(Boolean);
  if (c.type === "relation") return (v ?? []).map((x) => find(x)?.title ?? "").filter(Boolean);
  if (c.type === "person" || c.type === "by") return (v ?? []).map((x) => PEOPLE[x]?.name);
  if (c.type === "files") return (v ?? []).map((f) => f.name);
  return v;
}
const ROLLS = { show: "Show them", count: "Count", unique: "Count different", filled: "Count filled", percent: "Percent done", sum: "Sum", avg: "Average", median: "Median", min: "Least", max: "Most", first: "Earliest", last: "Latest" };
function reduceVals(fn, vals, c) {
  const full = vals.filter((v) => !emptyF(v) && v !== false), nums = full.filter((v) => typeof v === "number"), days = full.filter((v) => v?.a).map((v) => v.b ?? v.a).sort();
  switch (fn) {
    case "count": return vals.length;
    case "filled": return full.length;
    case "empty": return vals.length - full.length;
    case "unique": return new Set(full.map((v) => JSON.stringify(v))).size;
    case "percent": { if (!vals.length) return null; const done = c?.type === "status" ? vals.filter((v) => optOf(c, v)?.group === "Done").length : full.length; return Math.round((done / vals.length) * 100); }
    case "sum": return nums.reduce((a, b) => a + b, 0);
    case "avg": return nums.length ? nums.reduce((a, b) => a + b, 0) / nums.length : null;
    case "median": { const s = [...nums].sort((a, b) => a - b), m = s.length >> 1; return s.length ? (s.length % 2 ? s[m] : (s[m - 1] + s[m]) / 2) : null; }
    case "min": return nums.length ? Math.min(...nums) : null;
    case "max": return nums.length ? Math.max(...nums) : null;
    case "first": return days.length ? { a: days[0] } : null;
    case "last": return days.length ? { a: days.at(-1) } : null;
    default: return full;
  }
}
function rollup(db, rowId, c, deep) {
  const rel = colOf(db, c.relation), there = rel && dbs.get(rel.target);
  if (!there) return null;
  const tc = colOf(there, c.prop) ?? there.cols[0];
  const vals = (find(rowId)?.cells?.[rel.id] ?? []).filter((r) => find(r) && !find(r).trash).map((r) => cellOf(there, r, tc, deep + 1));
  const out = reduceVals(c.fn, vals, tc);
  return c.fn === "show" ? out.map((v) => sayCell(there, tc, v)) : out;
}
function sayNumber(c, n) {
  if (n === null || n === undefined || n === "") return "";
  const f = c?.format, x = (d) => n.toLocaleString("en-GB", { maximumFractionDigits: d });
  return f === "euro" ? `€${n.toLocaleString("en-GB", { minimumFractionDigits: n % 1 ? 2 : 0, maximumFractionDigits: 2 })}` : f === "percent" || f === "bar" ? `${x(1)}%` : x(4);
}
function sayCell(db, c, v) {
  if (emptyF(v)) return "";
  if (c.type === "number") return sayNumber(c, v);
  if (c.type === "rollup" && c.fn === "percent") return `${v}%`;
  if (typeof v === "number") return sayNumber(c, v);
  if (c.type === "check") return v ? "Yes" : "";
  const f = forFormula(db, c, v);
  return f?.a ? sayDate(f) : textF(f);
}
const sortKey = (db, c, v) => {
  if (emptyF(v)) return null;
  if (c.type === "select" || c.type === "status") return c.options.findIndex((o) => o.id === v);
  if (v?.a) return v.a + (v.t ?? "");
  if (typeof v === "number") return v;
  if (typeof v === "boolean") return Number(v);
  return sayCell(db, c, v).toLowerCase();
};
// what can be asked of each kind of column
const opsFor = (c) => (["number"].includes(c.type) || (c.type === "rollup" && c.fn !== "show") ? ["=", "≠", ">", "<", "is empty", "is not empty"] : ["date", "created", "edited"].includes(c.type) ? ["is", "is before", "is after", "is within", "is empty", "is not empty"] : ["select", "status"].includes(c.type) ? ["is", "is not", "is empty", "is not empty"] : ["multi", "relation", "person", "by"].includes(c.type) ? ["contains", "does not contain", "is empty", "is not empty"] : c.type === "check" ? ["is"] : ["contains", "does not contain", "is", "starts with", "is empty", "is not empty"]);
const WITHIN = { "the past week": [-7, 0], "the next week": [0, 7], "the past month": [-30, 0], "the next month": [0, 30] };
const ruleReady = (f) => f.op.includes("empty") || !emptyF(f.val);
function passes(db, row, f) {
  if (f.of) { const of = f.of.filter((x) => x.of ? x.of.length : ruleReady(x) && colOf(db, x.col)); return !of.length || (f.op === "or" ? of.some((x) => passes(db, row, x)) : of.every((x) => passes(db, row, x))); }
  const c = colOf(db, f.col), v = cellOf(db, row, c);
  if (f.op === "is empty") return emptyF(v);
  if (f.op === "is not empty") return !emptyF(v);
  if (c.type === "check") return Boolean(v) === (f.val === "yes");
  if (["multi", "relation", "person", "by"].includes(c.type)) { const has = [f.val].flat().some((x) => (v ?? []).includes(x)); return f.op === "contains" ? has : !has; }
  if (["select", "status"].includes(c.type)) { const has = [f.val].flat().includes(v); return f.op === "is" ? has : !has; }
  if (["date", "created", "edited"].includes(c.type)) { if (!v?.a) return false; if (f.op === "is within") { const [a, b] = WITHIN[f.val] ?? [0, 0]; return (v.b ?? v.a) >= addDays(TODAY, a) && v.a <= addDays(TODAY, b); } const d = f.val === "today" ? TODAY : f.val; return f.op === "is" ? v.a <= d && (v.b ?? v.a) >= d : f.op === "is before" ? v.a < d : v.a > d; }
  if (typeof v === "number" || c.type === "number") { const n = Number(f.val); return v === null ? f.op === "≠" : { "=": v === n, "≠": v !== n, ">": v > n, "<": v < n }[f.op] ?? false; }
  const s = sayCell(db, c, v).toLowerCase(), w = String(f.val).toLowerCase();
  return f.op === "contains" ? s.includes(w) : f.op === "does not contain" ? !s.includes(w) : f.op === "is" ? s === w : s.startsWith(w);
}
function computeRows(db, v, q = "") {
  let rows = rowsOf(db);
  if (v.filter.of.length) rows = rows.filter((r) => passes(db, r, v.filter));
  if (q.trim()) { const w = q.toLowerCase().trim(); rows = rows.filter((r) => db.cols.some((c) => sayCell(db, c, cellOf(db, r, c)).toLowerCase().includes(w))); }
  const sorts = v.sorts.map((s) => ({ c: colOf(db, s.col), d: s.desc ? -1 : 1 })).filter((s) => s.c);
  if (sorts.length) {
    const keyed = rows.map((r) => ({ r, k: sorts.map((s) => sortKey(db, s.c, cellOf(db, r, s.c))) }));
    keyed.sort((a, b) => { for (let i = 0; i < sorts.length; i++) { const x = a.k[i], y = b.k[i]; if (x === y) continue; if (x === null) return 1; if (y === null) return -1; return (x < y ? -1 : 1) * sorts[i].d; } return 0; });
    rows = keyed.map((k) => k.r);
  }
  return rows;
}
// [{ key, label, color, rows }], in the options' own order, the empty one last
function groupRows(db, v, rows) {
  const c = colOf(db, v.group);
  if (!c) return [{ key: null, label: "", rows }];
  const by = new Map();
  const put = (k, r) => { if (!by.has(k)) by.set(k, []); by.get(k).push(r); };
  for (const r of rows) { const x = cellOf(db, r, c); const l = c.type === "check" ? [x ? "yes" : "no"] : Array.isArray(x) ? (x.length ? x : [null]) : [emptyF(x) ? null : c.type === "date" || x.a ? x.a.slice(0, 7) : x]; l.forEach((k) => put(k, r)); }
  let keys;
  if (c.options) keys = [...c.options.map((o) => o.id), null];
  else if (c.type === "check") keys = ["no", "yes"];
  else if (c.type === "person" || c.type === "by") keys = [...Object.keys(PEOPLE), null];
  else keys = [...[...by.keys()].filter((k) => k !== null).sort(), null];
  const say = (k) => (k === null ? `No ${c.name}` : c.options ? optOf(c, k).name : c.type === "check" ? (k === "yes" ? "Checked" : "Not checked") : c.type === "person" || c.type === "by" ? PEOPLE[k].name : c.type === "relation" ? find(k)?.title ?? "" : /^\d{4}-\d\d$/.test(k) ? new Date(toMs(`${k}-01`)).toLocaleDateString("en-GB", { month: "long", year: "numeric", timeZone: "UTC" }) : sayCell(db, c, k));
  return keys.filter((k) => by.has(k) || (k !== null && c.options) || (k === null && c.options && v.type === "board")).map((k) => ({ key: k, label: say(k), color: c.options ? optOf(c, k)?.color ?? "grey" : "grey", rows: by.get(k) ?? [], hidden: (v.hiddenGroups ?? []).includes(String(k)) }));
}
// the value a row gets when it is put into a group
const groupValue = (c, k, had) => (c.type === "check" ? k === "yes" : ["multi", "person", "relation"].includes(c.type) ? (k === null ? [] : [...new Set([...(had ?? []), k])]) : k);

function setCells(db, list, tag) {
  const was = list.map(({ row, col }) => { const r = find(row), c = colOf(db, col); return { row, col, v: c.type === "title" ? r.title : r.cells?.[col] ?? null }; });
  const put = (l) => { for (const { row, col, v } of l) { const r = find(row), c = colOf(db, col); if (!r || !c || isMade(c)) continue; const old = r.cells?.[col] ?? []; if (c.type === "title") r.title = v ?? ""; else r.cells = { ...r.cells, [col]: v }; r.edited = TODAY; if (c.type === "relation" && c.back) mirror(c, row, old, v ?? []); changed(row, `db:${db.id}`); if (c.type === "relation") changed(`db:${c.target}`); } relatedTo(db).forEach((d) => changed(`db:${d}`)); };
  put(list); did(() => put(was), () => put(list), tag);
}
function mirror(c, row, old, now) { for (const [ids, add] of [[old.filter((x) => !now.includes(x)), false], [now.filter((x) => !old.includes(x)), true]]) for (const id of ids) { const t = find(id); if (!t) continue; const l = (t.cells?.[c.back] ?? []).filter((x) => x !== row); t.cells = { ...t.cells, [c.back]: add ? [...l, row] : l }; } }
const relatedTo = (db) => [...dbs.values()].filter((d) => d.id !== db.id && d.cols.some((c) => c.type === "relation" && c.target === db.id)).map((d) => d.id);
// the columns and views changed as one step
function editDb(db, f) {
  const shot = () => ({ cols: structuredClone(db.cols), views: structuredClone(db.views), templates: structuredClone(db.templates ?? []), rows: [...db.rows] });
  const a = shot(); f(db); const b = shot();
  const put = (s) => { const c = structuredClone({ ...s }); db.cols.splice(0, Infinity, ...c.cols); db.views = c.views; db.templates = c.templates; db.rows = [...s.rows]; changed(`db:${db.id}`); };
  did(() => put(a), () => put(b));
  changed(`db:${db.id}`, ...relatedTo(db).map((d) => `db:${d}`));
}
function addRow(db, { cells = {}, title = "", after, before, blocks, icon: ic } = {}) {
  const r = addPage({ kind: "row", db: db.id, title, icon: ic ?? "", cells: { ...cells }, made: TODAY, by: ME, no: db.next = (db.next ?? db.rows.length) + 1, blocks: blocks ? cloneBlocks(blocks) : [], section: find(db.id)?.section });
  const i = after ? db.rows.indexOf(after) + 1 : before ? db.rows.indexOf(before) : db.rows.length;
  const put = () => { db.rows.splice(i < 0 ? db.rows.length : i, 0, r.id); for (const c of db.cols) if (c.type === "relation" && c.back) mirror(c, r.id, [], cells[c.id] ?? []); changed(`db:${db.id}`); };
  put(); did(() => { db.rows.splice(db.rows.indexOf(r.id), 1); changed(`db:${db.id}`); }, put);
  return r;
}
function trashRows(db, ids) {
  const set = (t) => () => { ids.forEach((r) => { find(r).trash = t; }); changed("tree", `db:${db.id}`, ...ids); };
  set(TODAY)(); did(set(null), set(TODAY));
  toast(ids.length === 1 ? `"${find(ids[0]).title || "Untitled"}" is in the trash` : `${ids.length} rows are in the trash`, "Undo", undoLast);
}
function moveRow(db, id, before) {
  const a = [...db.rows], b = db.rows.filter((r) => r !== id);
  b.splice(before ? b.indexOf(before) : b.length, 0, id);
  const put = (l) => () => { db.rows = [...l]; changed(`db:${db.id}`); };
  put(b)(); did(put(a), put(b));
}
function makeDb(p, cols, views) {
  const n = addPage({ kind: "db", ...p, blocks: [] });
  const db = { id: n.id, cols: cols ?? [{ id: "name", name: "Name", type: "title" }, { id: uid(), name: "Tags", type: "multi", options: [] }], rows: [], views: views ?? [newView("table")], templates: [] };
  dbs.set(n.id, db);
  return db;
}
