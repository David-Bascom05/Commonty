// What a chart (chart.js) comes to on `w` by `h` px: boxes, lines, slices and
// words with their places, as Excel would set them. Pure: `wide(text, px, bold)`
// measures, `written(code)` writes a number; who draws them is sheets.js.
"use strict";

import { general } from "./format.js";

const SMALL = 11, LARGE = 16.5, RULE = "#d9d9d9", SPOT = 6;
const MOST_NAME = 0.4; // of the chart's width or height, for the names beside it
const TURNED = Math.PI / 4;

// round numbers to write along an axis `long` px, with `room` px for each
export function ticks(low, high, long, room, { min = null, max = null, step = null, log = false } = {}) {
  if (log && high > 0) {
    const a = Math.floor(Math.log10(min > 0 ? min : low > 0 ? low : 1)), z = Math.max(a + 1, Math.ceil(Math.log10(max > 0 ? max : high)));
    return Array.from({ length: Math.min(300, z - a + 1) }, (_, i) => 10 ** (a + i));
  }
  if (!(low <= high)) [low, high] = [0, 1];
  // as Excel does: from nothing, unless all lie close together
  const over = (high - low) * 0.05;
  let from = min ?? (low >= 0 && (high === low || (high - low) / high > 1 / 6) ? 0 : low < 0 ? low - over : low - (high - low) / 2), to = max ?? (high <= 0 && (high === low || (low - high) / low > 1 / 6) ? 0 : high + over);
  if (!(to > from)) to = from + (Math.abs(from) || 1);
  let by = step;
  if (!(by > 0) || (to - from) / by > 200) {
    const raw = (to - from) / Math.max(1, Math.floor(long / room)), p = 10 ** Math.floor(Math.log10(raw));
    by = [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw * (1 - 1e-9)) ?? 10 * p;
  }
  if (min === null) from = Math.floor(from / by + 1e-9) * by;
  const n = max === null ? Math.ceil((to - from) / by - 1e-9) : Math.floor((to - from) / by + 1e-9);
  return Array.from({ length: Math.max(1, n) + 1 }, (_, i) => Number((from + i * by).toPrecision(12)));
}

export function plot(chart, w, h, { wide, written }) {
  const INK = chart.ground && on(chart.ground) === "#ffffff" ? "#f2f2f2" : "#595959";
  const out = [], hits = [], area = { x: 8, y: 8, w: w - 16, h: h - 16 };
  const say = (code) => { const f = code && code !== "General" ? written(code) : null; return (v) => f?.(v) ?? general(v, 10); };
  const cut = (text, most, px = SMALL) => { let s = String(text).replace(/\s+/g, " ").slice(0, 200); if (wide(s, px) <= most) return s; while (s && wide(`${s}…`, px) > most) s = s.slice(0, -1); return s ? `${s}…` : ""; };
  const write = (text, x, y, more = {}) => { if (text !== "") out.push({ is: "text", text, x, y, px: SMALL, fill: INK, across: "center", ...more }); };
  if (chart.ground !== null) out.push({ is: "box", x: 0, y: 0, w, h, fill: chart.ground ?? "#ffffff" });
  if (chart.edge !== null) out.push({ is: "line", points: [[0.5, 0.5], [w - 0.5, 0.5], [w - 0.5, h - 0.5], [0.5, h - 0.5], [0.5, 0.5]], stroke: chart.edge ?? RULE, width: 1 });
  if (chart.title && area.h > 60) { write(cut(chart.title, area.w, LARGE), w / 2, area.y + LARGE * 0.6, { px: LARGE }); area.y += LARGE * 1.5; area.h -= LARGE * 1.5; }

  const groups = chart.groups.filter((g) => g.series.length), round = groups.find((g) => g.kind === "pie" || g.kind === "ring");
  // what the names stand beside: each slice of a round one, else each series
  const slice = (g, s, i) => { const own = s.points.find(([n]) => n === i); return own ? own[1] : g.vary ? chart.hues[i % chart.hues.length] : s.colour; };
  let names = round ? round.series[0].vals.map((_, i) => ({ name: String(round.series[0].cats?.[i] ?? i + 1), fill: slice(round, round.series[0], i), mark: "box" }))
    : groups.flatMap((g) => (g.vary ? g.series[0].vals.map((_, i) => ({ name: String(g.series[0].cats?.[i] ?? i + 1), fill: slice(g, g.series[0], i), mark: "box" })) : g.series.map((s) => ({ name: s.name, fill: s.colour ?? s.dot, mark: g.kind === "line" || (g.kind === "dots" && s.colour && !g.bare) ? "line" : g.kind === "dots" ? "dot" : "box" }))));
  names = names.filter((_, i) => !chart.unlisted.includes(i)).slice(0, 300);
  if (chart.legend && names.length && area.w > 90 && area.h > 60) {
    const HIGH = 17, key = 20, side = chart.legend === "l" || chart.legend === "r" || chart.legend === "tr";
    const lay = (n, x, y, most) => {
      if (n.fill) { if (n.mark === "line") out.push({ is: "line", points: [[x, y], [x + 16, y]], stroke: n.fill, width: 2 }); else if (n.mark === "dot") out.push({ is: "dot", x: x + 8, y, r: SPOT / 2, fill: n.fill }); else out.push({ is: "box", x: x + 6, y: y - 4, w: 8, h: 8, fill: n.fill }); }
      write(cut(n.name, most), x + key, y, { across: "left" });
    };
    if (side) {
      const all = names.slice(0, Math.max(1, Math.floor(area.h / HIGH))), most = Math.min(area.w * MOST_NAME, Math.max(...all.map((n) => wide(String(n.name).slice(0, 200), SMALL))) + key + 2), x = chart.legend === "l" ? area.x : area.x + area.w - most;
      let y = area.y + (area.h - all.length * HIGH) / 2 + HIGH / 2;
      for (const n of all) { lay(n, x, y, most - key); y += HIGH; }
      if (chart.legend === "l") area.x += most + 8;
      area.w -= most + 8;
    } else {
      const lines = [[]];
      let x = 0;
      for (const n of names) { const long = Math.min(area.w, wide(String(n.name).slice(0, 200), SMALL) + key + 12); if (x + long > area.w && x) { lines.push([]); x = 0; } lines.at(-1).push([n, long]); x += long; }
      const shown = lines.slice(0, Math.max(1, Math.floor((area.h * MOST_NAME) / HIGH))), tall = shown.length * HIGH + 4;
      let y = (chart.legend === "t" ? area.y : area.y + area.h - tall + 4) + HIGH / 2;
      for (const line of shown) { x = area.x + (area.w - line.reduce((n, [, l]) => n + l, 0)) / 2; for (const [n, long] of line) { lay(n, x, y, long - key - 8); x += long; } y += HIGH; }
      if (chart.legend === "t") area.y += tall;
      area.h -= tall;
    }
  }
  if (round) { rounds(round); return { out, hits }; }
  if (area.w > 30 && area.h > 30 && groups.length) flat();
  return { out, hits };

  function rounds(g) {
    const rows = g.kind === "pie" ? g.series.slice(0, 1) : g.series, r = Math.max(4, Math.min(area.w, area.h) / 2 - 4), cx = area.x + area.w / 2, cy = area.y + area.h / 2, hole = g.kind === "ring" ? (r * g.hole) / 100 : 0, thick = (r - hole) / rows.length;
    rows.forEach((s, k) => {
      const all = s.vals.reduce((n, v) => n + Math.abs(v ?? 0), 0), number = say(s.labels?.code ?? s.code);
      let a = ((g.turn - 90) * Math.PI) / 180;
      s.vals.forEach((v, i) => {
        if (!v || !all) return;
        const share = Math.abs(v) / all, b = a + share * 2 * Math.PI, fill = slice(g, s, i), from = hole + thick * k, to = from + thick, mid = (a + b) / 2, at = from ? (from + to) / 2 : to * 0.68, name = String(s.cats?.[i] ?? i + 1);
        out.push({ is: "slice", x: cx, y: cy, from, to, a, b, fill, edge: chart.ground ?? "#ffffff" });
        hits.push({ x: cx, y: cy, from, to, a, b, say: `${name}: ${number(v)} (${Math.round(share * 1000) / 10}%)` });
        const text = labelOf(s.labels, { value: number(v), share: `${Math.round(share * 100)}%`, name, series: s.name }), px = cx + Math.cos(mid) * at, py = cy + Math.sin(mid) * at;
        if (text && wide(text, SMALL) < Math.max(at * (b - a), share > 0.45 ? to : 0) + 6) write(text, px, py, { fill: fill ? on(fill) : INK });
        a = b;
      });
    });
  }
  function labelOf(l, said) { return l ? ["series", "name", "value", "share"].filter((k) => l[k]).map((k) => said[k]).join(", ") : ""; }

  function flat() {
    const lying = groups.some((g) => g.kind === "bar" && g.lying), dots = groups.every((g) => g.kind === "dots");
    // a second axis across only where numbers have one of their own
    const ys = [...new Set(groups.map((g) => g.y))].slice(0, 2), first = groups[0], x = first.x ?? {};
    const many = Math.max(1, ...groups.flatMap((g) => g.series.map((s) => Math.max(s.vals.length, s.cats?.length ?? 0))));
    // sums of what stands one on the other
    for (const g of groups) {
      const all = Array.from({ length: many }, (_, i) => g.series.reduce((n, s) => n + Math.abs(s.vals[i] ?? 0), 0)), up = new Float64Array(many), down = new Float64Array(many);
      for (const s of g.series) s.spans = Array.from({ length: many }, (_, i) => {
        const v = s.vals[i] ?? null;
        if (v === null && !(g.stack && g.kind !== "bar") && !(g.kind === "area") && chart.blanks !== "zero") return null;
        if (!g.stack) return [0, v ?? 0];
        const part = g.stack === "share" ? (all[i] ? (v ?? 0) / all[i] : 0) : v ?? 0, to = part < 0 && g.kind === "bar" ? down : up;
        to[i] += part;
        return [to[i] - part, to[i]];
      });
    }
    const values = ys.map((a) => { const own = groups.filter((g) => g.y === a), all = own.flatMap((g) => g.series.flatMap((s) => s.spans.flatMap((p) => (!p ? [] : g.stack || g.kind === "bar" || g.kind === "area" ? p : [p[1]])))); return { axis: a ?? {}, share: own.every((g) => g.stack === "share"), low: least(all), high: most(all), code: a?.code ?? own.flatMap((g) => g.series).find((s) => s.code)?.code }; });
    const longest = lying ? area.w : area.h, space = lying ? 60 : 26;
    for (const v of values) {
      v.ticks = v.share && v.axis.max === null && v.axis.min === null ? (v.low < 0 ? [-1, -0.8, -0.6, -0.4, -0.2] : []).concat([0, 0.2, 0.4, 0.6, 0.8, 1]) : ticks(v.low, v.high, longest * 0.8, space, v.axis);
      v.say = say(v.share && !v.axis.code ? "0%" : v.code);
      v.words = v.axis.hidden ? [] : v.ticks.map(v.say);
      v.room = v.axis.hidden ? 0 : lying ? SMALL + 8 : Math.min(area.w * 0.35, Math.max(0, ...v.words.map((t) => wide(t, SMALL))) + 8);
    }
    // what is written along the other axis
    const head = groups.flatMap((g) => g.series).find((s) => s.cats), byName = say(x.code ?? head?.catCode);
    let across = null;
    if (dots) {
      const all = groups.flatMap((g) => g.series.flatMap((s) => s.vals.map((v, i) => (v === null ? null : s.at ? s.at[i] ?? null : i + 1)).filter((v) => v !== null)));
      across = { ticks: ticks(least(all), most(all), area.w * 0.85, 48, x), say: say(x.code ?? null) };
    }
    const cats = across ? [] : Array.from({ length: many }, (_, i) => { const c = head?.cats[i]; return head ? (typeof c === "number" ? byName(c) : String(c ?? "")) : String(i + 1); });
    const titles = [x.title, ...values.map((v) => (v.axis.hidden ? "" : v.axis.title))], line = SMALL + 7;
    const sides = { l: 0, r: 0, t: 0, b: 0 };
    const second = values[1] && !values[1].axis.hidden;
    if (lying) {
      sides.b = values[0].room + (titles[1] ? line : 0);
      if (second) sides.t = values[1].room + (titles[2] ? line : 0);
      sides.l = (x.hidden ? 0 : Math.min(area.w * MOST_NAME, Math.max(0, ...cats.slice(0, 2000).map((c) => wide(c.slice(0, 200), SMALL))) + 8)) + (titles[0] ? line : 0);
    } else {
      sides.l = values[0].room + (titles[1] ? line : 0);
      if (second) sides.r = values[1].room + (titles[2] ? line : 0);
    }
    const wideAll = area.w - sides.l - sides.r, slot = wideAll / many, longName = Math.max(0, ...cats.slice(0, 2000).map((c) => wide(c.slice(0, 200), SMALL)));
    let turned = false, every = 1, room = 0;
    if (!lying && !x.hidden) {
      if (across) room = SMALL + 8; else {
        // names that have no room side by side stand aslant, then only some are written
        turned = longName > slot - 4 && slot * many > 60;
        every = Math.max(1, Math.ceil((turned ? SMALL + 5 : Math.min(longName + 4, slot)) / Math.max(0.01, slot)));
        room = turned ? Math.min(area.h * MOST_NAME, longName * Math.sin(TURNED) + SMALL + 4) : SMALL + 8;
      }
      sides.b = room + (titles[0] ? line : 0);
    }
    const p = { x: area.x + sides.l, y: area.y + sides.t + 4, w: Math.max(1, wideAll - (across ? 8 : 0)), h: Math.max(1, area.h - sides.t - sides.b - 4) };
    // px of a number on its axis, and of a place among the names
    const scale = (all, axis, from, long) => { const f = axis.log ? (v) => Math.log10(Math.max(v, 1e-300)) : (v) => v, a = f(all[0]), z = f(all.at(-1)); return (v) => { const at = Math.min(1.0001, Math.max(-0.0001, (f(v) - a) / (z - a || 1))); return from + (axis.back ? 1 - at : at) * long; }; };
    for (const v of values) v.at = lying ? scale(v.ticks, v.axis, p.x, p.w) : ((f) => (n) => 2 * p.y + p.h - f(n))(scale(v.ticks, v.axis, p.y, p.h));
    // Excel sets lying bars from the bottom up
    const long = lying ? p.h : p.w, edge = groups.some((g) => g.kind === "bar") || groups.every((g) => g.kind === "line") || many < 2, place = (i) => { const at = edge ? (i + 0.5) / many : i / (many - 1), on_ = Boolean(x.back) !== lying ? 1 - at : at; return (lying ? p.y : p.x) + on_ * long; };
    const xAt = across ? scale(across.ticks, x, p.x, p.w) : null;
    // the lines behind, and what is written at them
    values.forEach((v, k) => v.ticks.forEach((t, i) => {
      const at = Math.round(v.at(t)) + 0.5;
      if (k === 0 && v.axis.lines && v.axis.line !== null) out.push({ is: "line", points: lying ? [[at, p.y], [at, p.y + p.h]] : [[p.x, at], [p.x + p.w, at]], stroke: "#e2e2e2", width: 1 });
      if (v.axis.hidden) return;
      if (lying) write(v.words[i], at, k ? p.y - 10 : p.y + p.h + 11); else write(cut(v.words[i], v.room), k ? p.x + p.w + 6 : p.x - 6, at, { across: k ? "left" : "right" });
    }));
    if (!x.hidden) {
      if (across) across.ticks.forEach((t) => { const at = Math.round(xAt(t)) + 0.5; if (x.lines) out.push({ is: "line", points: [[at, p.y], [at, p.y + p.h]], stroke: "#e2e2e2", width: 1 }); write(across.say(t), at, p.y + p.h + 11); });
      else if (lying) { const step = Math.max(1, Math.ceil((SMALL + 3) / (p.h / many))); cats.forEach((c, i) => { if (i % step === 0) write(cut(c, sides.l - 8 - (titles[0] ? line : 0)), p.x - 6, place(i), { across: "right" }); }); } else cats.forEach((c, i) => { if (i % every === 0) write(cut(c, turned ? (room - 4) / Math.sin(TURNED) : Math.max(slot * every, 12)), place(i) + (turned ? 3 : 0), p.y + p.h + (turned ? 8 : 11), turned ? { turn: -TURNED, across: "right" } : {}); });
    }
    if (titles[0]) { if (lying) write(cut(titles[0], p.h), area.x + SMALL / 2, p.y + p.h / 2, { turn: -Math.PI / 2 }); else write(cut(titles[0], p.w), p.x + p.w / 2, p.y + p.h + room + line / 2); }
    [[titles[1], 0], [titles[2], 1]].forEach(([t, k]) => { if (t && values[k]) { if (lying) write(cut(t, p.w), p.x + p.w / 2, k ? area.y + SMALL / 2 : p.y + p.h + values[0].room + line / 2); else write(cut(t, p.h), k ? area.x + area.w - SMALL / 2 : area.x + SMALL / 2, p.y + p.h / 2, { turn: -Math.PI / 2 }); } });

    // areas behind, then bars, lines and dots
    const ORDER = ["area", "bar", "line", "dots"], tops = [];
    for (const g of [...groups].sort((a, b) => ORDER.indexOf(a.kind) - ORDER.indexOf(b.kind))) {
      const v = values[ys.indexOf(g.y)] ?? values[0], zero = v.at(Math.min(v.ticks.at(-1), Math.max(v.ticks[0], v.axis.log ? v.ticks[0] : 0))), n = g.series.length;
      const share = g.stack ? 1 : n - ((n - 1) * g.overlap) / 100, bar = (long / many) / (share + g.gap / 100);
      g.series.forEach((s, k) => {
        const number = say(s.labels?.code ?? s.code), text = (i) => `${dots ? `${across.say(s.at ? s.at[i] ?? 0 : i + 1)}, ` : `${cats[i] || i + 1}, `}${s.name}: ${number(s.vals[i])}`, points = [];
        for (let i = 0; i < many; i++) {
          const span = s.spans[i];
          if (!span || (dots && s.at && (s.at[i] ?? null) === null)) { points.push(null); continue; }
          const [a, b] = [g.stack && span[0] !== 0 ? v.at(span[0]) : zero, v.at(span[1])], own = labelOf(s.labels, { value: s.vals[i] === null || s.vals[i] === undefined ? "" : number(s.vals[i]), share: "", name: cats[i] ?? "", series: s.name });
          if (g.kind === "bar") {
            const at = place(i) - (bar * share) / 2 + (g.stack ? 0 : (Boolean(x.back) !== lying ? n - 1 - k : k) * bar * (1 - g.overlap / 100)), box = lying ? { x: Math.min(a, b), y: at, w: Math.abs(b - a), h: bar } : { x: at, y: Math.min(a, b), w: bar, h: Math.abs(b - a) }, fill = slice(g, s, i);
            if (fill) out.push({ is: "box", ...box, fill });
            if (s.vals[i] !== null && s.vals[i] !== undefined) hits.push({ ...box, say: text(i) });
            // on what it stands with, or past its end
            if (own) { const inside = Boolean(g.stack), mid = { x: box.x + box.w / 2, y: box.y + box.h / 2 }; if (!inside || (box.h > SMALL && box.w > wide(own, SMALL))) tops.push([own, inside ? mid.x : lying ? b + (b < a ? -6 : 6) : mid.x, inside ? mid.y : lying ? mid.y : b + (b > a ? 8 : -8), { across: !inside && lying ? (b < a ? "right" : "left") : "center", fill: inside && fill ? on(fill) : INK }]); }
          } else {
            const at = [across ? xAt(s.at ? s.at[i] : i + 1) : place(i), b, a];
            points.push(at);
            if (s.vals[i] !== null && s.vals[i] !== undefined) hits.push({ x: at[0], y: at[1], near: true, say: text(i) });
            if (own) tops.push([own, at[0], at[1] - 10, {}]);
          }
        }
        if (g.kind === "bar") return;
        const runs = chart.blanks === "span" ? [points.filter(Boolean)] : points.reduce((all, q) => { if (q) all.at(-1).push(q); else if (all.at(-1).length) all.push([]); return all; }, [[]]);
        for (const run of runs) {
          if (!run.length) continue;
          const path = run.map(([a, b]) => [a, b]);
          if (g.kind === "area") { if (s.colour) out.push({ is: "area", points: [...path, ...run.map(([a, , b]) => [a, b]).reverse()], fill: s.colour }); continue; }
          if (s.colour && !g.bare && path.length > 1) out.push({ is: "line", points: path, stroke: s.colour, width: 2.25, smooth: s.smooth });
          if (s.marks ?? g.marks ?? false) for (const [a, b] of path.slice(0, 5000)) out.push({ is: "dot", x: a, y: b, r: SPOT / 2, fill: s.dot });
          else if (path.length === 1 && s.colour) out.push({ is: "dot", x: path[0][0], y: path[0][1], r: SPOT / 2, fill: s.colour });
        }
      });
      if (!x.hidden && x.line !== null && g === groups[0]) tops.unshift([zero]);
    }
    for (const [t, ...more] of tops) { if (typeof t === "number") out.push({ is: "line", points: lying ? [[Math.round(t) + 0.5, p.y], [Math.round(t) + 0.5, p.y + p.h]] : [[p.x, Math.round(t) + 0.5], [p.x + p.w, Math.round(t) + 0.5]], stroke: "#bfbfbf", width: 1 }); else if (tops.length < 400) write(t, more[0], more[1], more[2]); }
  }
}
const least = (all) => all.reduce((n, v) => Math.min(n, v), Infinity), most = (all) => all.reduce((n, v) => Math.max(n, v), -Infinity);
// words on a colour: white, or dark on a light one
function on(c) { const [r, g, b] = [1, 3, 5].map((i) => parseInt(c.slice(i, i + 2), 16)); return r * 0.299 + g * 0.587 + b * 0.114 > 150 ? "#262626" : "#ffffff"; }

/// What is said of the mark at `x`, `y`, or of the point near it
export function pointed(hits, x, y) {
  let best = null, far = 24 ** 2;
  for (const t of hits) {
    if (t.near) { const d = (t.x - x) ** 2 + (t.y - y) ** 2; if (d < far) { far = d; best = t; } continue; }
    if (t.to) { const r = Math.hypot(x - t.x, y - t.y); let a = Math.atan2(y - t.y, x - t.x); while (a < t.a) a += 2 * Math.PI; if (r >= t.from && r <= t.to && a <= t.b) return t; continue; }
    if (x >= t.x - 1 && x <= t.x + t.w + 1 && y >= t.y - 2 && y <= t.y + t.h + 2) best = t;
  }
  return best;
}

export function draw(g, marks, family) {
  for (const m of marks) {
    g.fillStyle = m.fill ?? "transparent";
    if (m.is === "box") g.fillRect(m.x, m.y, m.w, m.h);
    else if (m.is === "text") { g.save(); g.translate(m.x, m.y); if (m.turn) g.rotate(m.turn); g.font = `${m.px}px ${family}`; g.textAlign = m.across; g.textBaseline = "middle"; g.fillText(m.text, 0, 0); g.restore(); } else {
      g.beginPath();
      if (m.is === "dot") g.arc(m.x, m.y, m.r, 0, 2 * Math.PI);
      else if (m.is === "slice") { g.arc(m.x, m.y, m.to, m.a, m.b); if (m.from) g.arc(m.x, m.y, m.from, m.b, m.a, true); else g.lineTo(m.x, m.y); g.closePath(); } else if (m.smooth) {
        const p = m.points;
        g.moveTo(...p[0]);
        for (let i = 0; i + 1 < p.length; i++) { const a = p[i - 1] ?? p[i], b = p[i], c = p[i + 1], d = p[i + 2] ?? c; g.bezierCurveTo(b[0] + (c[0] - a[0]) / 6, b[1] + (c[1] - a[1]) / 6, c[0] - (d[0] - b[0]) / 6, c[1] - (d[1] - b[1]) / 6, c[0], c[1]); }
      } else m.points.forEach((q, i) => (i ? g.lineTo(...q) : g.moveTo(...q)));
      if (m.is === "line") { g.strokeStyle = m.stroke; g.lineWidth = m.width; g.lineJoin = g.lineCap = "round"; g.stroke(); } else if (m.fill) g.fill();
      if (m.is === "slice") { g.strokeStyle = m.edge; g.lineWidth = 1.5; g.stroke(); }
    }
  }
}
