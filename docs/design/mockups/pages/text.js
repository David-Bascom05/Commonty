// Text as runs: [{ t, b, i, u, s, c, a, fg, bg, cm, at }]. An "@" thing is one
// letter long (OBJ). What is pasted or typed becomes runs, never markup
"use strict";

const OBJ = "\uFFFC";
const MARKS = ["b", "i", "u", "s", "c", "a", "fg", "bg", "cm"];
const TAG = { b: "b", i: "i", u: "u", s: "s", c: "code" };
const plain = (runs) => (runs ?? []).map((r) => (r.at ? atText(r.at) : r.t)).join("");
const raw = (runs) => (runs ?? []).map((r) => r.t).join("");
const len = (runs) => (runs ?? []).reduce((n, r) => n + r.t.length, 0);
const T = (s) => (Array.isArray(s) ? s : s ? [{ t: s }] : []);
const sameMarks = (a, b) => MARKS.every((k) => (a[k] ?? null) === (b[k] ?? null)) && !a.at && !b.at;

function tidy(runs) {
  const out = [];
  for (const r of runs) { if (!r.t) continue; const l = out.at(-1); if (l && sameMarks(l, r)) l.t += r.t; else out.push({ ...r }); }
  return out;
}
function cut(runs, s, e = Infinity) {
  const out = []; let at = 0;
  for (const r of runs ?? []) { const a = Math.max(s, at), z = Math.min(e, at + r.t.length); if (z > a) out.push({ ...r, t: r.t.slice(a - at, z - at) }); at += r.t.length; }
  return tidy(out);
}
const join = (...lists) => tidy(lists.flat());
const markRange = (runs, s, e, key, val) => join(cut(runs, 0, s), cut(runs, s, e).map((r) => { const n = { ...r }; if (val === undefined || val === null || val === false) delete n[key]; else n[key] = val; return n; }), cut(runs, e));
const hasMark = (runs, s, e, key) => { const c = cut(runs, s, e); return c.length > 0 && c.every((r) => r[key] || r.at); };

function atText(at) {
  if (at.k === "date") return `@${sayDay(at.d)}${at.t ? ` ${at.t}` : ""}`;
  if (at.k === "person") return `@${PEOPLE[at.id]?.name ?? "Someone"}`;
  return find(at.id)?.title || "Untitled";
}
function atEl(at) {
  const e = el("span", { className: `at at-${at.k}`, contentEditable: "false", dataset: { at: JSON.stringify(at) } });
  if (at.k === "page") { const n = find(at.id); e.append(n ? el("span", { className: "atico", text: n.icon || "" }, n.icon ? null : icon(n.kind === "db" ? "table" : "file", 14)) : icon("file", 14), el("u", { text: n ? n.title || "Untitled" : "No page" })); }
  else if (at.k === "date" && at.t) e.append(atText(at), icon("clock", 12));
  else e.append(atText(at));
  return e;
}

// runs drawn into an element
function paint(box, runs) {
  box.replaceChildren(...(runs ?? []).map((r) => {
    if (r.at) return atEl(r.at);
    let n = document.createTextNode(r.t);
    const wrap = (tag, f) => { const w = document.createElement(tag); f?.(w); w.append(n); n = w; };
    for (const k in TAG) if (r[k]) wrap(TAG[k]);
    if (r.fg) wrap("span", (w) => { w.dataset.fg = r.fg; });
    if (r.bg) wrap("span", (w) => { w.dataset.bg = r.bg; });
    if (r.a) wrap("a", (w) => { w.href = r.a; w.rel = "noreferrer"; w.title = r.a; });
    if (r.cm) wrap("span", (w) => { w.dataset.cm = r.cm; });
    return n;
  }));
  if (raw(runs).endsWith("\n")) box.append(document.createElement("br"));
}
// and read back from it
function readRuns(box) {
  const out = [];
  const walk = (n, m) => {
    if (n.nodeType === 3) { if (n.data) out.push({ ...m, t: n.data.replace(/\u00a0/g, " ").replace(/\u200b/g, "") }); return; }
    if (n.nodeType !== 1) return;
    if (n.dataset.at) { out.push({ t: OBJ, at: JSON.parse(n.dataset.at) }); return; }
    if (n.tagName === "BR") { if (n.nextSibling) out.push({ ...m, t: "\n" }); return; }
    const x = { ...m };
    const tag = { B: "b", STRONG: "b", I: "i", EM: "i", U: "u", S: "s", STRIKE: "s", DEL: "s", CODE: "c" }[n.tagName];
    if (tag) x[tag] = true;
    if (n.dataset.fg) x.fg = n.dataset.fg;
    if (n.dataset.bg) x.bg = n.dataset.bg;
    if (n.dataset.cm) x.cm = n.dataset.cm;
    if (n.tagName === "A") { const h = safeUrl(n.getAttribute("href")); if (h) x.a = h; }
    for (const c of n.childNodes) walk(c, x);
  };
  for (const c of box.childNodes) walk(c, {});
  return tidy(out);
}
function safeUrl(h) {
  if (!h) return null;
  if (/^(https?:|mailto:|tel:)/i.test(h)) return h;
  return /^[a-z0-9-]+(\.[a-z0-9-]+)+([/?#].*)?$/i.test(h) ? `https://${h}` : null;
}
const isUrl = (t) => /^https?:\/\/\S+$/i.test(t.trim());

// ---- where the cursor is, counted in letters ----
function offsetIn(box, node, off) {
  let n = 0, done = false;
  const walk = (x) => {
    if (done) return;
    if (x === node && x.nodeType === 3) { n += off; done = true; return; }
    if (x.nodeType === 3) { n += x.length; return; }
    if (x.dataset?.at) { if (x === node || x.contains(node)) { done = true; n += off ? 1 : 0; return; } n += 1; return; }
    if (x.tagName === "BR") { if (x.nextSibling) n += 1; return; }
    const kids = [...x.childNodes];
    for (let i = 0; i < kids.length; i++) { if (x === node && i === off) { done = true; return; } walk(kids[i]); if (done) return; }
    if (x === node) done = true;
  };
  walk(box);
  return n;
}
function selIn(box) {
  const s = getSelection();
  if (!s.rangeCount || !box?.contains(s.anchorNode) || !box.contains(s.focusNode)) return null;
  const r = s.getRangeAt(0);
  return { s: offsetIn(box, r.startContainer, r.startOffset), e: offsetIn(box, r.endContainer, r.endOffset) };
}
function spot(box, at) {
  let left = at, res = null;
  const walk = (x) => {
    if (res) return;
    if (x.nodeType === 3) { if (left <= x.length) res = [x, left]; else left -= x.length; return; }
    if (x.dataset?.at) { const i = [...x.parentNode.childNodes].indexOf(x); if (left === 0) res = [x.parentNode, i]; else { left -= 1; if (left === 0 && (!x.nextSibling || x.nextSibling.nodeType !== 3)) res = [x.parentNode, i + 1]; } return; }
    if (x.tagName === "BR") return;
    for (const c of x.childNodes) { walk(c); if (res) return; }
  };
  for (const c of box.childNodes) { walk(c); if (res) break; }
  return res ?? [box, box.childNodes.length];
}
function selectIn(box, s, e = s) {
  if (!box) return;
  if (document.activeElement !== box) box.focus({ preventScroll: true });
  const r = document.createRange();
  r.setStart(...spot(box, s));
  r.setEnd(...spot(box, e));
  const sel = getSelection();
  sel.removeAllRanges(); sel.addRange(r);
}
function caretRect(box) {
  const s = getSelection();
  if (s.rangeCount && box.contains(s.focusNode)) {
    const r = s.getRangeAt(0).cloneRange();
    r.collapse(false);
    const q = r.getClientRects();
    if (q.length) return q[q.length - 1];
  }
  const b = box.getBoundingClientRect(), lh = parseFloat(getComputedStyle(box).lineHeight) || 24, pt = parseFloat(getComputedStyle(box).paddingTop) || 0;
  return new DOMRect(b.left, b.top + pt, 0, lh);
}
const onFirstLine = (box) => { const c = caretRect(box), b = box.getBoundingClientRect(); return c.top - b.top < c.height * .9 + (parseFloat(getComputedStyle(box).paddingTop) || 0); };
const onLastLine = (box) => { const c = caretRect(box), b = box.getBoundingClientRect(); return b.bottom - c.bottom < c.height * .9 + (parseFloat(getComputedStyle(box).paddingBottom) || 0); };

// `**bold**` just finished typing: what it becomes, or null
const INLINE = [[/\*\*([^*\s](?:[^*]*[^*\s])?)\*\*$/, "b", 2], [/(?<![*\w])\*([^*\s](?:[^*]*[^*\s])?)\*$/, "i", 1], [/(?<![_\w])_([^_\s](?:[^_]*[^_\s])?)_$/, "i", 1], [/`([^`]+)`$/, "c", 1], [/~~?([^~\s](?:[^~]*[^~\s])?)~~?$/, "s", 0]];
function inlineMd(runs, at) {
  const before = raw(cut(runs, 0, at));
  for (const [re, key, n] of INLINE) {
    const m = re.exec(before);
    if (!m) continue;
    const start = at - m[0].length, w = n || (m[0].startsWith("~~") ? 2 : 1);
    if (key === "s" && w === 2 && !m[0].endsWith("~~")) continue;
    const inner = cut(runs, start + w, at - w);
    return { runs: join(cut(runs, 0, start), inner.map((r) => ({ ...r, [key]: true })), cut(runs, at)), at: start + len(inner) };
  }
  return null;
}
// a line's start that makes a kind
const LINE = [[/^#\s/, "h1"], [/^##\s/, "h2"], [/^###\s/, "h3"], [/^[-*+]\s/, "bullet"], [/^(\d+|[ai])[.)]\s/, "number"], [/^\[\s?\]\s/, "todo"], [/^\[x\]\s/i, "todo", { checked: true }], [/^>\s/, "toggle", { open: true }], [/^["|]\s/, "quote"], [/^```/, "code"], [/^---$/, "divider"]];
function lineMd(text) { for (const [re, type, more] of LINE) { const m = re.exec(text); if (m) return { type, n: m[0].length, more }; } return null; }

// Markdown as pasted, into blocks
function mdInline(s) {
  const out = []; let rest = s;
  const re = /(\*\*(.+?)\*\*)|(`(.+?)`)|(~~(.+?)~~)|((?<!\w)[*_](.+?)[*_](?!\w))|(\[([^\]]+)\]\(([^)\s]+)\))|(https?:\/\/[^\s)]+)/;
  while (rest) {
    const m = re.exec(rest);
    if (!m) { out.push({ t: rest }); break; }
    if (m.index) out.push({ t: rest.slice(0, m.index) });
    if (m[1]) out.push({ t: m[2], b: true }); else if (m[3]) out.push({ t: m[4], c: true }); else if (m[5]) out.push({ t: m[6], s: true }); else if (m[7]) out.push({ t: m[8], i: true });
    else if (m[9]) out.push({ t: m[10], a: safeUrl(m[11]) ?? undefined }); else out.push({ t: m[12], a: m[12] });
    rest = rest.slice(m.index + m[0].length);
  }
  return tidy(out);
}
function mdBlocks(text) {
  const out = [], lines = text.replace(/\r/g, "").split("\n");
  for (let i = 0; i < lines.length; i++) {
    const l = lines[i];
    const f = /^```(\w*)/.exec(l.trim());
    if (f) { const code = []; while (++i < lines.length && !lines[i].trim().startsWith("```")) code.push(lines[i]); out.push(block("code", code.join("\n"), { lang: f[1] ? cap(f[1]) : "Plain" })); continue; }
    if (/^\s*\|.*\|\s*$/.test(l)) { const rows = []; while (i < lines.length && /^\s*\|.*\|\s*$/.test(lines[i])) { if (!/^[\s|:-]+$/.test(lines[i])) rows.push(lines[i].trim().slice(1, -1).split("|").map((c) => mdInline(c.trim()))); i++; } i--; out.push(block("table", "", { rows, head: true })); continue; }
    if (!l.trim()) continue;
    const pad = Math.floor(/^\s*/.exec(l.replace(/\t/g, "  "))[0].length / 2), s = l.trim();
    const k = lineMd(/^[-*+] \[( |x)\] /i.test(s) ? s.slice(2) : s === "---" ? s : s);
    const body = k ? (/^[-*+] \[( |x)\] /i.test(s) ? s.slice(2) : s).slice(k.n) : s;
    const type = k?.type === "toggle" ? "quote" : k?.type ?? "text";
    out.push(block(type, type === "divider" ? "" : mdInline(body), { ...(type === "todo" ? k.more : {}), lv: Math.min(pad, (out.at(-1)?.lv ?? -1) + 1) }));
  }
  return out;
}
// a web page's piece, read in a document that runs nothing
function htmlBlocks(html) {
  const doc = new DOMParser().parseFromString(html, "text/html");
  const out = [];
  let line = [];
  const flush = (type = "text", more = {}) => { const r = tidy(line); line = []; while (r.length && !r[0].at && !r[0].t.trim()) r.shift(); if (r.length) { r[0].t = r[0].at ? r[0].t : r[0].t.trimStart(); r.at(-1).t = r.at(-1).at ? r.at(-1).t : r.at(-1).t.trimEnd(); if (plain(r).trim()) out.push(block(type, r, more)); } };
  const inline = (n, m = {}) => {
    if (n.nodeType === 3) { line.push({ ...m, t: n.data.replace(/\s+/g, " ") }); return; }
    if (n.nodeType !== 1 || /^(SCRIPT|STYLE|META|LINK|HEAD|TITLE)$/.test(n.tagName)) return;
    if (n.tagName === "BR") { line.push({ t: "\n" }); return; }
    const x = { ...m }, w = n.style?.fontWeight, tag = { B: "b", STRONG: "b", I: "i", EM: "i", U: "u", S: "s", DEL: "s", CODE: "c" }[n.tagName];
    if (tag && !(tag === "b" && w === "normal")) x[tag] = true;
    if (Number(w) >= 600 || w === "bold") x.b = true;
    if (n.tagName === "A") x.a = safeUrl(n.getAttribute("href")) ?? undefined;
    n.childNodes.forEach((c) => inline(c, x));
  };
  const BLOCK = /^(P|DIV|H[1-6]|UL|OL|LI|PRE|BLOCKQUOTE|HR|TABLE|SECTION|ARTICLE|MAIN|HEADER|FOOTER|FIGURE|DL|DT|DD|TBODY)$/;
  const walk = (n, lv, list) => {
    for (const c of n.childNodes) {
      if (c.nodeType !== 1 || !(BLOCK.test(c.tagName) || c.querySelector?.("p,div,ul,ol,table,pre,h1,h2,h3"))) { inline(c); continue; }
      const t = c.tagName;
      if (t === "LI") {
        flush(); const box = c.querySelector(":scope > input[type=checkbox], :scope > p > input[type=checkbox], :scope > label > input[type=checkbox]");
        for (const k of c.childNodes) if (!(k.nodeType === 1 && /^(UL|OL)$/.test(k.tagName))) inline(k);
        flush(box ? "todo" : list, { lv, ...(box ? { checked: box.checked } : {}) });
        for (const k of c.children) if (/^(UL|OL)$/.test(k.tagName)) walk(k, lv + 1, k.tagName === "OL" ? "number" : "bullet");
      } else if (t === "UL" || t === "OL") { flush(); walk(c, lv, t === "OL" ? "number" : "bullet"); flush(); }
      else if (/^H[1-6]$/.test(t)) { flush(); inline(c); flush(`h${Math.min(3, Number(t[1]))}`); }
      else if (t === "PRE") { flush(); out.push(block("code", c.textContent.replace(/\n$/, ""), { lang: "Plain" })); }
      else if (t === "BLOCKQUOTE") { flush(); inline(c); flush("quote"); }
      else if (t === "HR") { flush(); out.push(block("divider")); }
      else if (t === "TABLE") { flush(); out.push(block("table", "", { head: Boolean(c.querySelector("th")), rows: [...c.rows].slice(0, 200).map((r) => [...r.cells].slice(0, 30).map((d) => { inline(d); const q = tidy(line); line = []; return q; })) })); }
      else { flush(); walk(c, lv, list); flush(); }
    }
  };
  walk(doc.body, 0, "bullet");
  flush();
  return out;
}
function toMd(blocks) {
  const inl = (runs) => (runs ?? []).map((r) => { let t = r.at ? atText(r.at) : r.t; if (r.at) return t; if (r.c) t = `\`${t}\``; if (r.b) t = `**${t}**`; if (r.i) t = `*${t}*`; if (r.s) t = `~~${t}~~`; if (r.a) t = `[${t}](${r.a})`; return t; }).join("");
  return blocks.map((b) => { const p = "  ".repeat(b.lv ?? 0), t = inl(b.text); return p + ({ h1: `# ${t}`, h2: `## ${t}`, h3: `### ${t}`, bullet: `- ${t}`, number: `1. ${t}`, todo: `- [${b.checked ? "x" : " "}] ${t}`, toggle: `- ${t}`, quote: `> ${t}`, code: `\`\`\`\n${raw(b.text)}\n\`\`\``, divider: "---", page: `[${find(b.page)?.title ?? "Page"}]`, table: (b.rows ?? []).map((r, i) => `| ${r.map(inl).join(" | ")} |${i === 0 ? `\n|${" --- |".repeat(r.length)}` : ""}`).join("\n") }[b.type] ?? t); }).join("\n");
}
