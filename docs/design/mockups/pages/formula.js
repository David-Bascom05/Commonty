// The formula language as core/pages/core/src/formula.rs has it, enough of it for
// the mock: columns by their names, sums, comparisons, and functions. An error
// says where it is, in words
"use strict";

const FN = {
  if: ["if(test, then, else)", "One of two values"],
  prop: ['prop("Name")', "A column's value"],
  and: ["a and b", "Both"], or: ["a or b", "Either"], not: ["not a", "The other way round"],
  round: ["round(number, places)", "To the nearest"], floor: ["floor(number)", "Down to a whole"], ceil: ["ceil(number)", "Up to a whole"], abs: ["abs(number)", "Without its sign"],
  min: ["min(a, b)", "The least"], max: ["max(a, b)", "The most"], sum: ["sum(list)", "All added"],
  length: ["length(text)", "How long"], empty: ["empty(value)", "Whether nothing is there"], contains: ["contains(text, part)", "Whether it has a part"],
  upper: ["upper(text)", "In capitals"], lower: ["lower(text)", "In small letters"], replace: ["replace(text, old, new)", "One part for another"], concat: ["concat(a, b)", "Put together"], join: ["join(list, between)", "A list as text"], format: ["format(value)", "As text"], toNumber: ["toNumber(text)", "As a number"],
  now: ["now()", "Today"], dateAdd: ['dateAdd(date, 7, "days")', "A later day"], dateSubtract: ['dateSubtract(date, 7, "days")', "An earlier day"], dateBetween: ['dateBetween(a, b, "days")', "From b to a"], formatDate: ["formatDate(date)", "A day as text"],
};
class FErr extends Error { constructor(m, at) { super(m); this.at = at; } }

function lexF(src) {
  const out = []; const re = /\s+|(\d+(?:\.\d+)?)|"((?:[^"\\]|\\.)*)"|([A-Za-z_]\w*)|(==|!=|<=|>=|[-+*/%<>(),])/y;
  while (re.lastIndex < src.length) {
    const at = re.lastIndex, m = re.exec(src);
    if (!m) throw new FErr(src[at] === '"' ? "This text has no closing quote" : `"${src[at]}" does not belong here`, at);
    if (m[1]) out.push({ k: "n", v: Number(m[1]), at }); else if (m[2] !== undefined) out.push({ k: "s", v: m[2].replace(/\\(.)/g, "$1"), at }); else if (m[3]) out.push({ k: "w", v: m[3], at }); else if (m[4]) out.push({ k: "y", v: m[4], at });
  }
  return out;
}
const parsedF = new Map();
function parseF(src) {
  if (parsedF.has(src)) return parsedF.get(src);
  const t = lexF(src); let i = 0;
  const end = src.length;
  const is = (v) => t[i] && (t[i].k === "y" || t[i].k === "w") && t[i].v === v;
  const eat = (v) => { if (!is(v)) throw new FErr(`"${v}" is missing`, t[i]?.at ?? end); i++; };
  const LV = [["or"], ["and"], ["==", "!=", "<", "<=", ">", ">="], ["+", "-"], ["*", "/", "%"]];
  const level = (n) => {
    if (n === LV.length) return unary();
    let a = level(n + 1);
    while (t[i] && t[i].k !== "s" && LV[n].includes(t[i].v)) { const op = t[i++]; a = { op: op.v, a, b: level(n + 1), at: op.at }; }
    return a;
  };
  const unary = () => { if (is("not")) { const at = t[i++].at; return { op: "not", a: unary(), at }; } if (is("-")) { const at = t[i++].at; return { op: "neg", a: unary(), at }; } return prim(); };
  const prim = () => {
    const x = t[i];
    if (!x) throw new FErr("Something is missing at the end", end);
    if (x.k === "n" || x.k === "s") { i++; return { v: x.v, at: x.at }; }
    if (x.k === "w") {
      i++;
      if (x.v === "true" || x.v === "false") return { v: x.v === "true", at: x.at };
      if (!is("(")) throw new FErr(FN[x.v] ? `"(" is missing after ${x.v}` : `"${x.v}" is not known. A column is written prop("${x.v}")`, x.at);
      if (!FN[x.v]) throw new FErr(`There is no function "${x.v}"`, x.at);
      eat("(");
      const args = [];
      while (!is(")")) { args.push(level(0)); if (is(",")) i++; else break; }
      eat(")");
      return { fn: x.v, args, at: x.at };
    }
    if (is("(")) { i++; const e = level(0); eat(")"); return e; }
    throw new FErr(`"${x.v}" does not belong here`, x.at);
  };
  const e = level(0);
  if (t[i]) throw new FErr(`"${t[i].v}" does not belong here`, t[i].at);
  if (parsedF.size > 200) parsedF.clear();
  parsedF.set(src, e);
  return e;
}
const textF = (v) => (v === null || v === undefined ? "" : v.a ? sayDate(v, { near: false }) : Array.isArray(v) ? v.map(textF).join(", ") : typeof v === "number" ? String(Math.round(v * 1e6) / 1e6) : v === true ? "Yes" : v === false ? "No" : String(v));
const emptyF = (v) => v === null || v === undefined || v === "" || (Array.isArray(v) && !v.length);
// `prop(name)` gives a column's value; it throws when there is none
function evalF(e, prop, steps = { n: 0 }) {
  if (++steps.n > 10000) throw new FErr("Too long to work out", 0);
  const ev = (x) => evalF(x, prop, steps);
  const num = (x, at) => { if (emptyF(x)) return 0; if (typeof x === "number") return x; if (typeof x === "boolean") return Number(x); throw new FErr(`"${textF(x)}" is not a number`, at); };
  if ("v" in e) return e.v;
  if (e.op) {
    if (e.op === "not") return !ev(e.a);
    if (e.op === "neg") return -num(ev(e.a), e.at);
    if (e.op === "and") return Boolean(ev(e.a)) && Boolean(ev(e.b));
    if (e.op === "or") return Boolean(ev(e.a)) || Boolean(ev(e.b));
    const a = ev(e.a), b = ev(e.b), key = (x) => (x?.a ?? (emptyF(x) ? null : x));
    if (e.op === "==") return key(a) === key(b);
    if (e.op === "!=") return key(a) !== key(b);
    if ("<>".includes(e.op[0])) { if (emptyF(a) || emptyF(b)) return false; const x = key(a), y = key(b); return { "<": x < y, "<=": x <= y, ">": x > y, ">=": x >= y }[e.op]; }
    if (e.op === "+" && (typeof a === "string" || typeof b === "string")) return textF(a) + textF(b);
    const x = num(a, e.at), y = num(b, e.at);
    if (e.op === "/" && y === 0) return null;
    return { "+": x + y, "-": x - y, "*": x * y, "/": x / y, "%": x % y }[e.op];
  }
  const need = (n, m = n) => { if (e.args.length < n || e.args.length > m) throw new FErr(`${e.fn} is written ${FN[e.fn][0]}`, e.at); };
  if (e.fn === "if") { need(2, 3); return ev(e.args[0]) ? ev(e.args[1]) : e.args[2] ? ev(e.args[2]) : null; }
  if (e.fn === "prop") { need(1); const n = e.args[0].v; const v = prop(n, e.args[0].at); return v; }
  const a = e.args.map(ev), n = (i) => num(a[i], e.at);
  switch (e.fn) {
    case "round": { need(1, 2); const p = 10 ** (a[1] ?? 0); return Math.round(n(0) * p) / p; }
    case "floor": need(1); return Math.floor(n(0));
    case "ceil": need(1); return Math.ceil(n(0));
    case "abs": need(1); return Math.abs(n(0));
    case "min": case "max": case "sum": { need(1, 64); const l = a.flat().filter((x) => typeof x === "number"); return e.fn === "sum" ? l.reduce((x, y) => x + y, 0) : l.length ? Math[e.fn](...l) : null; }
    case "length": need(1); return Array.isArray(a[0]) ? a[0].length : textF(a[0]).length;
    case "empty": need(1); return emptyF(a[0]);
    case "contains": need(2); return Array.isArray(a[0]) ? a[0].map(textF).includes(textF(a[1])) : textF(a[0]).toLowerCase().includes(textF(a[1]).toLowerCase());
    case "upper": need(1); return textF(a[0]).toUpperCase();
    case "lower": need(1); return textF(a[0]).toLowerCase();
    case "replace": need(3); return textF(a[0]).split(textF(a[1])).join(textF(a[2]));
    case "concat": need(1, 64); return a.map(textF).join("");
    case "join": need(2); return [a[0]].flat().map(textF).join(textF(a[1]));
    case "format": need(1); return textF(a[0]);
    case "toNumber": { need(1); const x = parseFloat(textF(a[0])); return Number.isNaN(x) ? null : x; }
    case "now": need(0); return { a: TODAY };
    case "formatDate": need(1); return a[0]?.a ? sayDay(a[0].a, { near: false, year: true }) : "";
    case "dateAdd": case "dateSubtract": {
      need(3); if (!a[0]?.a) return null;
      const k = (e.fn === "dateAdd" ? 1 : -1) * n(1), u = String(a[2]).replace(/s$/, "");
      if (u === "day" || u === "week") return { a: addDays(a[0].a, k * (u === "week" ? 7 : 1)) };
      const [y, m, d] = a[0].a.split("-").map(Number), months = k * (u === "year" ? 12 : 1);
      const last = new Date(Date.UTC(y, m + months, 0)).getUTCDate();
      return { a: toDay(Date.UTC(y, m - 1 + months, Math.min(d, last))) };
    }
    case "dateBetween": { need(3); if (!a[0]?.a || !a[1]?.a) return null; const d = daysTo(a[1].a, a[0].a), u = String(a[2]).replace(/s$/, ""); return u === "week" ? Math.trunc(d / 7) : u === "month" ? Math.trunc(d / 30.44) : u === "year" ? Math.trunc(d / 365.25) : d; }
    default: throw new FErr(`There is no function "${e.fn}"`, e.at);
  }
}
