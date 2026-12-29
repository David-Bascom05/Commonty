// Tables in the frame (open.js): rows and columns, and what changed in them by
// cell. Its worker holds the file; only the cells in view are on the page.
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { adopt } from "../../kit/style.js";

const HIGH = 32, ROWS = 100, COLUMNS = 40; // of a row, and of what is asked for at once
const KEPT = 80; // of those kept
const LONGEST = 20_000; // ms its worker may take for the next cells
const CELL = 1200; // cells on the page at most

adopt("preview-table", `
.pv-table { position: relative; overflow: auto; max-height: min(70vh, 760px); font-size: var(--t-sm); overscroll-behavior: contain; }
.pv.change:has(.pv-table):not(:has(> .pv-plain)) { max-height: var(--pv-room); }
:is(.pv.change, .pv.fill) .pv-body:has(> .pv-table):not([hidden]) { display: flex; flex-direction: column; } :is(.pv.change, .pv.fill) .pv-table { max-height: none; min-height: 0; } :is(.pv.change, .pv.fill) .pv-notes { flex: none; }
.pv-table:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-table .all { position: relative; min-width: 100%; }
.pv-table .r { position: absolute; left: 0; height: ${HIGH}px; min-width: 100%; border-bottom: 1px solid var(--line-soft); }
.pv-table .top { position: sticky; top: 0; z-index: 2; background: var(--bar); font-weight: 600; border-bottom: 1px solid var(--line); }
.pv-table .n { position: sticky; left: 0; z-index: 1; display: inline-block; box-sizing: border-box; height: ${HIGH - 1}px; padding: 0 10px; line-height: ${HIGH - 1}px; text-align: right; color: var(--ink-4); background: var(--bar); border-right: 1px solid var(--line-soft); font: 12px/${HIGH - 1}px var(--mono); }
.pv-table .c { position: absolute; top: 0; box-sizing: border-box; height: ${HIGH - 1}px; padding: 0 12px; line-height: ${HIGH - 1}px; white-space: pre; overflow: hidden; text-overflow: ellipsis; }
.pv-table .num { text-align: right; font-variant-numeric: tabular-nums; }
.pv-table .new, .pv-table .new .n { background: var(--add-bg); color: var(--add-ink); }
.pv-table .gone, .pv-table .gone .n { background: var(--del-bg); color: var(--del-ink); }
.pv-table .is { background: var(--add-bg); color: var(--add-ink); }
.pv-table .was { color: var(--del); margin-right: 8px; }
.pv-notes { margin: 0; padding: 8px 14px; max-height: 118px; overflow: auto; border-bottom: 1px solid var(--line); color: var(--ink-3); font-size: var(--t-sm); line-height: 1.5; white-space: pre-wrap; overflow-wrap: anywhere; }
.pv-notes div { min-height: 1.5em; } .pv-notes .new { background: var(--add-bg); color: var(--add-ink); } .pv-notes .gone { background: var(--del-bg); color: var(--del-ink); }
.pv-table .found { background: var(--mark); }
.pv-table .left-out { background: var(--panel); color: var(--ink-4); }
`);

const count = (n, one, many) => `${n.toLocaleString("en")} ${n === 1 ? one : many}`;

export function make({ of, root, body, size, offer, ask, plainly }) {
  let all = null, way = "all", lefts = [], first = 0, drawnAs = "", soon = 0, looks = null, asked = 0, late = 0;
  let found = -1; // the row a search found, its header being 0
  const kept = new Map();
  const top = el("div", { className: "r top", role: "row" }), rows = el("div", { role: "rowgroup" }), inner = el("div", { className: "all" }, top, rows);
  const box = el("div", { className: "pv-table", role: "table", tabIndex: 0, ariaLabel: of.name, onscroll: () => later() }, inner);
  const later = () => { soon ||= requestAnimationFrame(() => { soon = 0; draw(); }); };
  const total = () => (way === "changes" ? all.changes : all.shown);

  // its worker answers one after the other: each has its time from the last
  function due(by) {
    asked += by;
    clearTimeout(late);
    late = asked ? setTimeout(() => plainly("This table takes too long to be shown."), LONGEST) : 0;
  }
  // the cells there, asked for once where they are not
  function block(from, left) {
    const key = `${way} ${from} ${left}`, had = kept.get(key);
    kept.delete(key);
    kept.set(key, had ?? null);
    if (had === undefined) { due(1); ask({ way, from, to: Math.min(total(), from + ROWS), left, right: Math.min(all.columns.length, left + COLUMNS) }); }
    if (kept.size > KEPT) kept.delete(kept.keys().next().value);
    return had?.rows;
  }
  function draw(again) {
    if (!all || !box.isConnected) return;
    const seen = box.scrollLeft + box.clientWidth;
    let left = 0;
    while (left < all.columns.length - 1 && lefts[left + 1] <= box.scrollLeft) left++;
    let right = left + 1;
    while (right < all.columns.length && lefts[right] < seen) right++;
    const from = Math.max(0, Math.floor(box.scrollTop / HIGH) - 4);
    const to = Math.min(total(), Math.ceil((box.scrollTop + box.clientHeight) / HIGH) + 4, from + Math.max(8, Math.floor(CELL / (right - left))));
    const as = [way, from, to, left, right].join();
    if (as === drawnAs && !again) return;
    drawnAs = as;
    const place = (e, c) => { e.style.left = `${lefts[c]}px`; e.style.width = `${lefts[c + 1] - lefts[c]}px`; return e; };
    const kind = (c) => `c${all.number[c] ? " num" : ""}`;
    const number = (text) => { const n = el("span", { className: "n", role: "rowheader", text }); n.style.width = `${first}px`; return n; };
    const line = (row) => { row.style.width = `${lefts[all.columns.length]}px`; return row; };
    top.replaceChildren(number(""));
    for (let c = left; c < right; c++) top.append(place(el("span", { className: `${kind(c)} ${all.columns[c].said}`, role: "columnheader", text: all.columns[c].name, title: all.columns[c].name }), c)); // c, num, new, gone alone
    line(top);
    const out = [];
    for (let i = from; i < to; i++) {
      const made = line(el("div", { className: "r", role: "row" }));
      made.ariaRowIndex = String(i + 2);
      made.style.top = `${(i + 1) * HIGH}px`;
      out.push(made);
      const b = Math.floor(i / ROWS) * ROWS;
      for (let l = Math.floor(left / COLUMNS) * COLUMNS; l < right; l += COLUMNS) {
        const got = block(b, l)?.[i - b];
        if (got === undefined) continue;
        if (got === null) { made.classList.add("left-out"); if (!made.firstChild) made.append(number("⋯")); continue; }
        const [n, is, cells] = got;
        if (!made.firstChild) made.append(number(String(n)));
        if (is === "new" || is === "gone") made.classList.add(is);
        for (let c = Math.max(left, l); c < Math.min(right, l + COLUMNS); c++) {
          const v = cells[c - l], column = is === "gone" || is === "new" ? "" : ` ${all.columns[c].said}`;
          const e = Array.isArray(v)
            ? el("span", { className: `${kind(c)} is`, role: "cell", title: `${v[0]} → ${v[1]}` }, el("del", { className: "was", text: v[0] || "empty" }), v[1] || "empty") // c, num alone
            : el("span", { className: `${kind(c)}${column}`, role: "cell", text: v, title: v });
          made.append(place(e, c));
        }
      }
      if (i + 1 === found && way === "all") made.classList.add("found");
    }
    rows.replaceChildren(...out);
  }
  function lay() {
    inner.style.height = `${(total() + 1) * HIGH}px`;
    box.ariaRowCount = String(total() + 1);
    drawnAs = "";
    draw();
  }

  return {
    asks: true, // its worker is wanted for as long as it is shown
    heard(data) {
      if (data.is === "rows") {
        due(-1);
        const key = `${data.way} ${data.from} ${data.left}`;
        if (kept.has(key)) { kept.set(key, data); if (data.way === way) { drawnAs = ""; later(); } }
        return false;
      }
      if (data.is === "found") {
        due(-1);
        found = data.row;
        // a third down
        if (found > 0 && found <= all.shown) box.scrollTop = found * HIGH - box.clientHeight / 3;
        drawnAs = "";
        later();
        return false;
      }
      all = data;
      first = String(all.shown).length * 8 + 22;
      lefts = [first];
      for (const w of all.wide) lefts.push(lefts[lefts.length - 1] + Math.round(w * 9.6 + 26));
      const notes = all.notes.length ? [el("div", { className: "pv-notes", tabIndex: 0, role: "note" }, ...all.notes.map(([said, text]) => el("div", { className: said, text })))] : [];
      body.replaceChildren(...notes, box);
      looks = watchSizes(() => draw());
      looks.observe(box);
      const whole = count(all.rows, "row", "rows") + (all.shown < all.rows ? `, the first ${all.shown.toLocaleString("en")} shown` : "");
      if (!all.count) {
        size.textContent = `${whole}, ${count(all.columns.length, "column", "columns")}`;
        offer([["all", of.change ? (of.old ? "Before" : "After") : "Table"]]);
      } else {
        const { changed, new: added, gone } = all.count, cols = all.columns.filter((c) => c.said);
        const said = [changed && `${count(changed, "row", "rows")} changed`, added && `${added.toLocaleString("en")} added`, gone && `${gone.toLocaleString("en")} removed`,
          cols.length && `${count(cols.length, "column", "columns")} added or removed`].filter(Boolean).join(", ");
        size.textContent = [said || "The same cells", all.notes.some(([s]) => s) && "notes changed"].filter(Boolean).join(", ");
        offer(changed || added || gone ? [["changes", "Changes"], ["all", "All rows"]] : [["all", "All rows"]]);
      }
      root.view = { box };
      if (of.found && !all.count) { due(1); ask({ line: of.found.number }); }
      return "done";
    },
    show(next) {
      if (next !== way) { way = next; box.scrollTop = 0; }
      lay();
    },
    leave() { cancelAnimationFrame(soon); clearTimeout(late); looks?.disconnect(); kept.clear(); all = null; inner.replaceChildren(); },
  };
}
