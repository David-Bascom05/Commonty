// How a table is drawn besides as one: a board, a list, a gallery, a calendar and a
// timeline (docs/design/pages.md, Databases). Each gets the rows the app has filtered
// and sorted, and the view that is shown; what a person chooses in one is a part of it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { carry } from "../../kit/carry.js";
import { paintOf } from "./filter.js";
import { kindOf } from "./grid.js";
import { canPut, DAY, daysOf, groupsOf, linesOf, marksOf, putInto, SCALES, spanOf, startOf, stepped } from "./groups.js";
import { moved, resized } from "./when.js";

const iso = (ms) => new Date(ms).toISOString().slice(0, 10);
const today = () => { const n = new Date(); return Date.UTC(n.getFullYear(), n.getMonth(), n.getDate()); };
const word = (ms, how) => new Date(ms).toLocaleDateString(undefined, { ...how, timeZone: "UTC" });
const nameOf = (r) => r.cells.name || "Untitled";

// the column a view is grouped by, where it has one
export const groupedBy = (d, v) => d.columns.find((c) => c.id === v.group && c.id !== "name") ?? null;
// the column a calendar or a timeline begins at, and the one it goes to
export const datesOf = (d, v) => {
  const all = d.columns.filter((c) => c.type === "date"), from = all.find((c) => c.id === v.date) ?? all[0];
  // (before one could be chosen, a timeline went to the next one)
  return { from, until: v.until === "none" ? null : all.find((c) => c.id === v.until && c !== from) ?? (v.type === "timeline" ? all.find((c) => c !== from) ?? null : null) };
};

// edit(page, edits): said and thrown where it fails; openRow, newRow(page, redraw, cells), menu,
// seen(col, value, d): a cell in words; src(page, file): its picture; drop(page, row, redraw)
export function views({ edit, openRow, newRow, menu, seen, tag, src, drop }) {
  const change = async (page, edits, redraw) => { try { await edit(page, edits); } catch { return; } redraw(); }; // `edit` said why
  const tone = (d, v, r) => { const t = paintOf(v, r, d.columns); return t ? ` painted bg-${t}` : ""; };

  // a card's cells that have something in them, each under its column's name
  const lines = (d, r, but = "") => d.laid.filter((c) => c.id !== "name" && c.id !== but).map((c) => [c, seen(c, r.cells[c.id], d)]).filter(([, x]) => x).slice(0, 6)
    .map(([c, x]) => el("span", { className: "gline", title: c.name }, ["select", "choices", "checkbox"].includes(kindOf(c)) ? null : el("i", { text: c.name }), x));
  // the picture on a card: the cover of the row's page, or the first one in a column of files
  function picture(page, d, v, r) {
    if (!v.card || v.card === "none") return null;
    const c = v.card === "cover" ? d.covers?.[r.id] : null, col = d.columns.find((x) => x.id === v.card);
    const file = c?.file ?? (Array.isArray(r.cells[col?.id]) ? r.cells[col.id] : []).map((f) => f.id).find((n) => /\.(png|jpe?g|gif|webp|heic|avif)$/i.test(n ?? ""));
    const box = el("span", { className: `gpic${c?.pick ? ` pcover-${c.pick}` : ""}` });
    if (file) src(page, file).then((s) => { if (s) box.append(el("img", { alt: "", src: s, style: `object-position: 50% ${c?.y ?? 50}%` })); }, () => null); // the card is there without it
    return box;
  }
  const sizeOf = (v) => (["small", "large"].includes(v.size) ? ` ${v.size}` : "");

  // ---- groups ----

  // the head of a group: its name as its column shows it, how many, and what can be done with it.
  // at: its place among those shown; keep(set): the view's parts
  function headOf({ page, d, v, col, g, all, at, keep, redraw, folded = null, toggle = null }) {
    const label = g.key !== "" && !g.stage && ["select", "choices"].includes(kindOf(col)) ? tag(col, g.value) : el("span", { text: g.name, title: g.name });
    const order = (to) => { const keys = all.map((x) => x.key); keys.splice(to, 0, ...keys.splice(all.indexOf(g), 1)); keep({ lanes: keys }); };
    const i = all.indexOf(g);
    const more = el("c-iconbutton", { icon: "more", size: "small", label: `More for ${g.name}`, popup: "menu", onclick: () => menu(more, [
      ...(i > 0 ? [{ label: "Move back", onpick: () => order(i - 1) }] : []), ...(i < all.length - 1 ? [{ label: "Move on", onpick: () => order(i + 1) }] : []),
      { label: "Hide this group", onpick: () => keep({ shut: [...new Set([...(v.shut ?? []), g.key])] }) }], { label: g.name }) });
    const add = canPut(col) || g.value?.date != null ? el("c-iconbutton", { icon: "plus", size: "small", label: `New row in ${g.name}`, onclick: () => newRow(page, redraw, given(col, g)) }) : null;
    return el("div", { className: "dbgroup", dataset: { group: g.key } }, toggle ? el("c-iconbutton", { icon: "down", size: "small", className: folded ? "shut" : "", label: folded ? `Open ${g.name}` : `Fold ${g.name}`, onclick: toggle }) : null,
      label, el("span", { className: "many", text: String(g.rows.length) }), more, add);
  }
  const given = (col, g) => { const value = putInto(col, null, null, g); return value == null ? [] : [{ prop: col.id, value }]; };
  // the groups that are left out, each to be shown again
  const shutLine = (groups, v, keep) => groups.shut.length ? el("div", { className: "dbshut" }, el("span", { text: "Hidden:" }), ...groups.shut.map((g) => el("c-button", { variant: "quiet", size: "small", label: `${g.name} ${g.rows.length}`, onclick: () => keep({ shut: (v.shut ?? []).filter((k) => k !== g.key) }) }))) : null;

  // any view in groups, one under the other. body(rows): that view of those rows
  function grouped({ page, d, v, state, keep, redraw }, body) {
    const col = groupedBy(d, v);
    if (!col) return null;
    const groups = groupsOf(d.rows, col, v, d.options);
    state.folded ??= new Set();
    return el("div", { className: "dbgroups" }, ...groups.shown.map((g) => {
      const key = `${v.id} ${g.key}`, folded = state.folded.has(key);
      return el("section", { ariaLabel: g.name }, headOf({ page, d, v, col, g, all: groups.all, keep, redraw, folded, toggle: () => { if (!state.folded.delete(key)) state.folded.add(key); redraw(); } }), folded ? null : body(g.rows, given(col, g)));
    }), shutLine(groups, v, keep));
  }

  // ---- the board ----

  // a lane for each group, a card for each row. A card is drawn to another lane, or to a place
  // among the cards; a lane to another's place. Its menu does the same
  function board({ page, d, v, state, keep, redraw }) {
    const col = groupedBy(d, v) ?? d.columns.find((c) => c.id === d.group) ?? d.columns.find((c) => c.type === "select");
    const groups = groupsOf(d.rows, col, v, d.options), sorted = Boolean(v.sort?.length), all = d.rows.map((r) => r.id);
    const move = (r, from, to, before) => {
      const edits = [];
      if (from !== to && canPut(col)) edits.push({ do: "set_cell", row: r.id, prop: col.id, value: putInto(col, r.cells[col.id], from, to) });
      if (before !== undefined && !sorted && before !== r.id) {
        const others = all.filter((id) => id !== r.id), i = before === null ? others.length : others.indexOf(before);
        const after = others[i - 1] ?? null;
        if (after !== (all[all.indexOf(r.id) - 1] ?? null)) edits.push({ do: "move_row", row: r.id, after });
      }
      if (edits.length) change(page, edits, redraw);
    };
    const card = (r, g) => {
      const more = el("c-iconbutton", { icon: "more", size: "small", label: `More for ${nameOf(r)}`, popup: "menu", onclick: () => menu(more, [
        { label: "Open", icon: "full", onpick: () => openRow(page, r) },
        ...(canPut(col) ? ["-", { heading: "Move to" }, ...groups.all.map((x) => ({ label: x.name, checked: x === g, onpick: () => move(r, g, x) })), "-"] : []),
        { label: "Delete", icon: "trash", danger: true, onpick: () => drop(page, r, redraw) }], { label: nameOf(r) }) });
      const c = el("div", { className: `card-b${tone(d, v, r)}`, dataset: { row: r.id } }, picture(page, d, v, r), el("div", { className: "cardhead" }, el("button", { type: "button", className: "cardname", text: nameOf(r), onclick: () => openRow(page, r) }), more), // the card's name opens it
        ...lines(d, r, col.id));
      carry(c, { over: (x, y) => { const at = document.elementFromPoint(x, y); return at?.closest(".card-b") ?? at?.closest(".lane") ?? null; }, drop: (to) => {
        const lane = to.closest(".lane");
        if (lane?.parentElement !== c.closest(".lanes") || to === c) return;
        const into = groups.shown[Number(lane.dataset.lane)];
        // onto a card: before it, or behind it where it came from above in the same lane
        const row = to.dataset.row, ids = into.rows.map((x) => x.id), from = ids.indexOf(r.id), at = ids.indexOf(row);
        move(r, g, into, row === undefined ? undefined : from >= 0 && from < at ? ids[at + 1] ?? all[all.indexOf(row) + 1] ?? null : row);
      } });
      return c;
    };
    const lanes = groups.shown.map((g, i) => {
      const head = headOf({ page, d, v, col, g, all: groups.all, keep, redraw });
      const lane = el("section", { className: `lane${sizeOf(v)}`, ariaLabel: g.name, dataset: { lane: String(i) } }, el("h3", {}, head), ...g.rows.map((r) => card(r, g)),
        canPut(col) || g.value?.date != null ? el("c-button", { variant: "quiet", size: "small", icon: "plus", label: "New", onclick: () => newRow(page, redraw, given(col, g)) }) : null);
      carry(head, { over: (x, y) => { const l = document.elementFromPoint(x, y)?.closest(".lane"); return l && l !== lane && l.parentElement === lane.parentElement ? l : null; }, drop: (to) => {
        const keys = groups.all.map((x) => x.key), a = keys.indexOf(g.key), b = keys.indexOf(groups.shown[Number(to.dataset.lane)].key);
        keys.splice(b, 0, ...keys.splice(a, 1));
        keep({ lanes: keys });
      } });
      return lane;
    });
    return el("div", { className: "board" }, el("div", { className: "lanes" }, ...lanes), shutLine(groups, v, keep));
  }

  // ---- the list and the gallery ----

  const list = ({ page, d, v }, rows = d.rows) => {
    const rest = d.laid.filter((c) => c.id !== "name");
    return el("div", { className: "dblist" }, ...rows.map((r) => el("button", { type: "button", className: `dbrow${tone(d, v, r)}`, onclick: () => openRow(page, r) }, // a row is one button
      el("b", { text: nameOf(r) }), el("span", { className: "rest" }, ...rest.map((c) => seen(c, r.cells[c.id], d)).filter(Boolean).map((x) => el("span", {}, x))))));
  };
  // a card a row, its first few cells on it
  const gallery = ({ page, d, v }, rows = d.rows) => el("div", { className: `gallery${sizeOf(v)}` }, ...rows.map((r) => el("button", { type: "button", className: `gcard${tone(d, v, r)}`, onclick: () => openRow(page, r) }, // a card is one button
    picture(page, d, v, r), el("b", { text: nameOf(r) }), ...lines(d, r))));

  // a day further: every date of the row that the view shows
  const shift = (page, r, { from, until }, by, redraw, only = null) => {
    const edits = [from, until].filter((c, i, l) => c && l.indexOf(c) === i && (only === null || c === only) && r.cells[c.id]?.date != null).map((c) => ({ do: "set_cell", row: r.id, prop: c.id, value: moved(r.cells[c.id], by) }));
    if (by && edits.length) change(page, edits, redraw);
  };

  // ---- the calendar ----

  // a month or a week, each row on its day, or on all its days
  function calendar({ page, d, v, state, redraw }) {
    const dates = datesOf(d, v), col = dates.from, first = v.week === 0 ? 0 : 1, span = v.span === "week" ? "week" : "month";
    state.dateCol = col.id;
    state.day ??= iso(today());
    const days = daysOf(state.day, span, first), month = startOf(Date.parse(state.day), "month"), rows = d.rows.map((r) => ({ r, ...spanOf(r, col.id, dates.until?.id) })).filter((x) => x.a !== undefined);
    const step = (n) => { state.day = stepped(state.day, span, n); redraw(); };
    const add = (day) => newRow(page, redraw, [{ prop: col.id, value: { date: day } }]);
    // drawn to another day, it is on that one, with all its days
    const entry = (x, day) => {
      if (!x) return el("span", { className: "calrow gap", ariaHidden: "true" });
      const { r, a, b } = x, starts = day === a, ends = day === b, names = starts || day === days[0] || new Date(day).getUTCDay() === first % 7;
      const e = el("button", { type: "button", className: `calrow${starts ? "" : " goes"}${ends ? "" : " on"}${tone(d, v, r)}`, title: nameOf(r), text: names ? nameOf(r) : "\u00a0", ...(names ? {} : { tabIndex: -1, ariaHidden: "true" }), dataset: { row: r.id }, onclick: () => openRow(page, r) }); // an entry of a day
      carry(e, { over: (px, py) => document.elementFromPoint(px, py)?.closest(".calday[data-date]") ?? null, drop: (to) => { if (to.closest(".calgrid") === e.closest(".calgrid")) shift(page, r, dates, Math.round((Number(to.dataset.date) - day) / DAY), redraw); } });
      return e;
    };
    const cells = [];
    for (let i = 0; i < days.length; i += 7) {
      const week = days.slice(i, i + 7), on = linesOf(rows, week);
      week.forEach((day, k) => {
        const n = new Date(day).getUTCDate(), out = span === "month" && startOf(day, "month") !== month;
        cells.push(el("div", { className: `calday${out ? " out" : ""}${day === today() ? " today" : ""}`, dataset: { ...(out ? {} : { day: String(n) }), date: String(day) }, onclick: (e) => { if (e.target === e.currentTarget) add(day); } },
          el("button", { type: "button", className: "calnum", ariaLabel: `Add a row on ${word(day, { day: "numeric", month: "long" })}`, text: String(n), onclick: () => add(day) }), // the day's number
          // on a phone, where the month is a list
          el("span", { className: "calwd", ariaHidden: "true", text: word(day, { weekday: "short" }) }),
          ...on[k].map((x) => entry(x, day))));
      });
    }
    return el("div", { className: `cal ${span}` },
      el("div", { className: "calbar" },
        el("c-iconbutton", { icon: "back", size: "small", label: `Previous ${span}`, onclick: () => step(-1) }),
        el("b", { text: span === "week" ? `${word(days[0], { day: "numeric", month: "short" })} – ${word(days[6], { day: "numeric", month: "short", year: "numeric" })}` : word(month, { month: "long", year: "numeric" }) }),
        el("c-iconbutton", { className: "onward", icon: "back", size: "small", label: `Next ${span}`, onclick: () => step(1) }),
        el("c-button", { variant: "quiet", size: "small", label: "Today", onclick: () => { state.day = iso(today()); redraw(); } })),
      el("div", { className: "calgrid" }, ...days.slice(0, 7).map((x) => el("div", { className: "calh", text: word(x, { weekday: "short" }) })), ...cells));
  }

  // ---- the timeline ----

  // a bar a row, from its first day to its last. Drawn, it is on other days; drawn by an end, it
  // is longer or shorter
  function timeline({ page, d, v, state, keep, redraw }, rows = d.rows, inGroup = false) {
    const dates = datesOf(d, v), scale = SCALES.find(([k]) => k === v.scale) ?? SCALES[1], px = scale[2];
    const all = rows.map((r) => ({ r, ...spanOf(r, dates.from.id, dates.until?.id) })), dated = all.filter((x) => x.a !== undefined), none = all.length - dated.length;
    if (!dated.length) return el("div", { className: "empty", text: `Give a row a ${dates.from.name} date to place it` });
    const pad = Math.ceil(120 / px), lo = Math.min(today(), ...dated.map((x) => x.a)) - pad * DAY, hi = Math.max(today(), ...dated.map((x) => x.b)) + pad * DAY;
    const days = Math.min(Math.round((hi - lo) / DAY) + 1, 8000), wide = `width:${days * px}px`, at = (ms) => Math.round((ms - lo) / DAY) * px;
    const side = v.beside === true;
    const barOf = ({ r, a, b }) => {
      // its days are those of the one cell, and not from one column to the other
      const own = r.cells[dates.from.id]?.date != null && (!dates.until || r.cells[dates.until.id]?.date == null) && (!dates.until || r.cells[dates.from.id].until !== undefined);
      const short = (Math.round((b - a) / DAY) + 1) * px < 160;
      const bar = el("button", { type: "button", className: `tlbar${short ? " short" : ""}${tone(d, v, r)}`, title: `${word(a, { day: "numeric", month: "short", year: "numeric" })} to ${word(b, { day: "numeric", month: "short", year: "numeric" })}`, // a bar with its ends
        style: `left:${at(a)}px;width:${(Math.round((b - a) / DAY) + 1) * px}px`, onclick: () => openRow(page, r) }, el("span", { text: nameOf(r) }));
      const drag = (handle, end) => handle.addEventListener("pointerdown", (p) => {
        if (p.button || p.pointerType === "touch") return;
        p.stopPropagation();
        const l = at(a), w = (Math.round((b - a) / DAY) + 1) * px;
        let by = 0, far = false;
        const move = (m) => {
          if (!far && Math.abs(m.clientX - p.clientX) < 4) return;
          far = true;
          by = Math.round((m.clientX - p.clientX) / px);
          if (end === "a") by = Math.min(by, Math.round((b - a) / DAY)); else if (end === "b") by = Math.max(by, -Math.round((b - a) / DAY));
          bar.classList.add("moved");
          if (end !== "b") bar.style.left = `${l + by * px}px`;
          if (end) bar.style.width = `${w + (end === "a" ? -by : by) * px}px`;
        };
        const done = (keepIt) => {
          for (const [type, f] of on) document.removeEventListener(type, f, true);
          bar.classList.remove("moved");
          if (!keepIt || !by) { bar.style.left = `${l}px`; bar.style.width = `${w}px`; }
          if (!far) return;
          const stop = (c) => { c.preventDefault(); c.stopPropagation(); };
          document.addEventListener("click", stop, { capture: true, once: true });
          setTimeout(() => document.removeEventListener("click", stop, true));
          if (!keepIt || !by) return;
          if (!end) { shift(page, r, dates, by, redraw); return; }
          if (own) { change(page, [{ do: "set_cell", row: r.id, prop: dates.from.id, value: resized(r.cells[dates.from.id], end, by) }], redraw); return; }
          // (the first day may stand in either column)
          const [x, y] = [dates.from, dates.until].map((c) => r.cells[c.id]?.date);
          const c = x == null || y == null ? (end === "a" ? dates.from : dates.until) : (end === "a") === (x <= y) ? dates.from : dates.until;
          change(page, [{ do: "set_cell", row: r.id, prop: c.id, value: r.cells[c.id] ? moved(r.cells[c.id], by) : { date: (end === "a" ? a : b) + by * DAY } }, ...(x == null || y == null ? [{ do: "set_cell", row: r.id, prop: (c === dates.from ? dates.until : dates.from).id, value: { date: end === "a" ? b : a } }] : [])], redraw);
        };
        const on = [["pointermove", move], ["pointerup", () => done(true)], ["pointercancel", () => done(false)], ["keydown", (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); done(false); } }], ["selectstart", (s) => s.preventDefault()]];
        for (const [type, f] of on) document.addEventListener(type, f, true);
      });
      drag(bar, null);
      for (const end of ["a", "b"]) { const h = el("i", { className: `tlend ${end}`, ariaHidden: "true" }); drag(h, end); bar.append(h); }
      return bar;
    };
    const names = side ? (x) => el("button", { type: "button", className: "tlname", text: x ? nameOf(x.r) : "", onclick: x ? () => openRow(page, x.r) : null }) : () => null; // the table beside the bars
    const box = el("div", { className: `tl${side ? " beside" : ""}` },
      el("div", { className: "tlhead", style: wide }, side ? el("span", { className: "tlname", text: "Name" }) : null, ...marksOf(lo, days, scale[0]).map((m) => el("span", { className: "tltick", style: `left:${m.i * px}px`, text: m.text }))),
      ...dated.map((x) => el("div", { className: "tlrow", style: wide }, names(x), barOf(x))),
      el("div", { className: "tltoday", ariaHidden: "true", style: `left:${at(today()) + px / 2}px` }));
    const seenAt = `${v.id} ${scale[0]}`, show = (left) => { box.scrollLeft = left; };
    // where the person had it, today in the middle the first time
    requestAnimationFrame(() => show(state.tl?.of === seenAt ? at(state.tl.day) : at(today()) - box.clientWidth / 2));
    box.addEventListener("scroll", () => { const day = lo + Math.round(box.scrollLeft / px) * DAY; state.tl = { of: seenAt, day }; }, { passive: true });
    const bar = inGroup ? null : el("div", { className: "calbar" }, ...SCALES.map(([k, label]) => el("c-button", { variant: "quiet", size: "small", label, className: k === scale[0] ? "on" : "", onclick: () => { state.tl = null; keep({ scale: k }); } })),
      el("c-button", { variant: "quiet", size: "small", label: "Today", onclick: () => show(at(today()) - box.clientWidth / 2) }));
    return el("div", { className: "tlbox" }, bar, box, none ? el("p", { className: "tlnone", text: `${none === 1 ? "1 row has" : `${none} rows have`} no ${dates.from.name} date and ${none === 1 ? "is" : "are"} not shown` }) : null);
  }

  const draw = (at) => {
    const kind = at.state.mode;
    if (kind === "board") return board(at);
    if (kind === "calendar") return calendar(at);
    const one = { list, gallery, timeline: (a, rows) => timeline(a, rows, Boolean(rows)) }[kind];
    return one ? grouped(at, (rows) => (rows.length ? one(at, rows) : null)) ?? one(at) : null;
  };
  return { draw, grouped, tone };
}
