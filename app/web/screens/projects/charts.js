// Reports' charts (docs/design/projects.md, Reports), our own: a canvas
// drawn from the report the app computed, lines, dashed lines and bars,
// with a legend and the facts above it. No chart library
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";

const TONES = ["--navy-2", "--green", "--amber", "--ink-4", "--danger", "--link"];

function tone(i) {
  const v = getComputedStyle(document.documentElement).getPropertyValue(TONES[i % TONES.length]).trim();
  return v || ["#1D4470", "#1D5C42", "#B7791F", "#C0392B", "#5B6B7F", "#2B6CB0"][i % TONES.length];
}

// a round step for the y axis: 1, 2 or 5 times a power of ten
function step(max) {
  if (max <= 0) return 1;
  const raw = max / 4;
  const p = 10 ** Math.floor(Math.log10(raw));
  return [1, 2, 5, 10].map((m) => m * p).find((s) => s >= raw) ?? raw;
}

const shortX = (x) => (/^\d{4}-\d\d-\d\d$/u.test(x) ? `${Number(x.slice(8))}/${Number(x.slice(5, 7))}` : x.length > 14 ? `${x.slice(0, 13)}…` : x);

export function draw(canvas, chart) {
  const dpr = window.devicePixelRatio || 1;
  const w = canvas.clientWidth || 640;
  const h = canvas.clientHeight || 200;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const g = canvas.getContext("2d");
  if (!g) return;
  g.scale(dpr, dpr);
  g.clearRect(0, 0, w, h);
  const left = 44;
  const bottom = 28;
  const top = 10;
  const right = 12;
  const n = chart.x.length;
  const all = chart.series.flatMap((s) => s.values);
  const max = Math.max(1, ...all);
  const st = step(max);
  const ymax = Math.ceil(max / st) * st;
  const pw = w - left - right;
  const ph = h - top - bottom;
  const y = (v) => top + ph - (v / ymax) * ph;
  const ink = getComputedStyle(document.documentElement).getPropertyValue("--ink-4").trim() || "#5B6B7F";
  const line = getComputedStyle(document.documentElement).getPropertyValue("--line-soft").trim() || "#E3E8EF";
  g.font = "11px system-ui, sans-serif";
  g.fillStyle = ink;
  g.strokeStyle = line;
  g.lineWidth = 1;
  g.textAlign = "right";
  g.textBaseline = "middle";
  for (let v = 0; v <= ymax + 1e-9; v += st) {
    g.beginPath();
    g.moveTo(left, Math.round(y(v)) + 0.5);
    g.lineTo(w - right, Math.round(y(v)) + 0.5);
    g.stroke();
    g.fillText(String(Math.round(v * 100) / 100), left - 6, y(v));
  }
  if (!n) return;
  const slot = pw / n;
  const cx = (i) => left + slot * (i + 0.5);
  g.textAlign = "center";
  g.textBaseline = "top";
  const every = Math.max(1, Math.ceil(n / Math.max(1, Math.floor(pw / 56))));
  chart.x.forEach((x, i) => { if (i % every === 0) g.fillText(shortX(x), cx(i), h - bottom + 8); });
  const bars = chart.series.map((s, i) => [s, i]).filter(([s]) => s.style === "bar");
  const bw = Math.max(2, Math.min(28, (slot * 0.7) / Math.max(1, bars.length)));
  bars.forEach(([s, i], b) => {
    g.fillStyle = tone(i);
    g.globalAlpha = bars.length > 1 || chart.series.length === 1 ? 0.85 : 0.35;
    s.values.forEach((v, k) => {
      const x0 = cx(k) - (bw * bars.length) / 2 + b * bw;
      g.fillRect(x0, y(v), bw - 1, top + ph - y(v));
    });
    g.globalAlpha = 1;
  });
  chart.series.forEach((s, i) => {
    if (s.style === "bar") return;
    g.strokeStyle = tone(i);
    g.lineWidth = 2;
    g.setLineDash(s.style === "dashed" ? [5, 4] : []);
    g.beginPath();
    s.values.forEach((v, k) => { if (k === 0) g.moveTo(cx(k), y(v)); else g.lineTo(cx(k), y(v)); });
    g.stroke();
    g.setLineDash([]);
    if (s.values.length === 1) { g.fillStyle = tone(i); g.fillRect(cx(0) - 3, y(s.values[0]) - 3, 6, 6); }
  });
}

// a report: its facts, its chart, a legend and its table
export function reportView(report, { onCsv, table: withTable = true } = {}) {
  const canvas = el("canvas", { className: "pj-chart", role: "img", ariaLabel: `${report.title}: ${report.chart.series.map((s) => s.name).join(", ")}` });
  const box = el("section", { className: "pj-report" },
    el("div", { className: "pj-facts" }, ...report.facts.map(([k, v]) => el("div", { className: "pj-fact" }, el("span", { className: "k", text: k }), el("span", { className: "v", text: v })))),
    el("div", { className: "pj-chartbox" }, canvas),
    el("div", { className: "pj-legend" }, ...report.chart.series.map((s, i) => el("span", { className: `pj-key ${s.style}`, style: `--c:${tone(i)}`, text: s.name }))),
    withTable ? table(report.table, onCsv) : null);
  const paint = () => { if (canvas.isConnected) draw(canvas, report.chart); };
  requestAnimationFrame(paint);
  watchSizes(paint).observe(canvas);
  return box;
}

export function table(t, onCsv) {
  const wrap = el("div", { className: "pj-tablebox" });
  if (onCsv) wrap.append(el("div", { className: "pj-tablebar" }, el("c-button", { label: "Export CSV", variant: "secondary", size: "small", onclick: onCsv })));
  wrap.append(el("table", { className: "pj-table" },
    el("thead", {}, el("tr", {}, ...t.columns.map((c) => el("th", { scope: "col", text: c })))),
    el("tbody", {}, ...t.rows.slice(0, 500).map((r) => el("tr", {}, ...r.map((c) => el("td", { text: c })))))));
  if (t.rows.length > 500) wrap.append(el("p", { className: "pj-more", text: `${t.rows.length - 500} more rows in the CSV` }));
  return wrap;
}
