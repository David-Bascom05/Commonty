// Carries out what read.js read, step by step (docs/design/monty.md, Mania
// mode). A program has numbers, texts, lists, records, its own functions and
// what it is given, and nothing else: a record is a Map, so no name in it
// ever reaches something of the browser's; a list is only ever asked for a
// number, its length or a way of LISTS. Every step and everything kept is
// counted, and it ends where there is too much of either.
"use strict";

import { Bad } from "./read.js";

export const LIMITS = {
  steps: 300_000, // in one go: the start, or a frame
  kept: 4_000_000, // in all: a number in a list is 1, about 16 bytes
  calls: 60, // functions within functions
  list: 10_000,
  text: 2_000,
};

/** The program did too much of something */
export class Over extends Bad {}

/** Something given to the program, a pen say: it answers for itself */
export class Given {
  read() { return undefined; }
  write(name) { throw new Bad(`${name} can't be set`); }
  call(name) { throw new Bad(`there is no ${name} here`); }
}

/** A function given to it: takes the box and what it was called with */
export class Native { constructor(act) { this.act = act; } }
class Fn { constructor(of, scope) { this.of = of; this.scope = scope; } }

class Scope {
  constructor(up) { this.up = up; this.names = new Map(); }
  find(name) {
    for (let s = this; s; s = s.up) { const c = s.names.get(name); if (c) return c; }
    return null;
  }
}

const BREAK = Symbol("break"), CONTINUE = Symbol("continue"), RETURN = Symbol("return");

// JavaScript's own turning of one thing into another asks the thing: never here
export const num = (v) => (typeof v === "number" ? v : typeof v === "string" ? Number(v) : v === true ? 1 : v === false || v === null ? 0 : NaN);
export const str = (v) => (typeof v === "string" ? v : v === null || typeof v !== "object" ? String(v) : Array.isArray(v) ? "[list]" : "[thing]");
const whole = (v, or) => { const n = num(v); return Number.isFinite(n) ? Math.trunc(n) : or; };
const callable = (v) => v instanceof Fn || v instanceof Native;
const same = (a, b) => a === b;
const alike = (a, b) => a === b || ((a ?? null) === null && (b ?? null) === null) || (typeof a !== "object" && typeof b !== "object" && typeof a !== typeof b && (a ?? null) !== null && (b ?? null) !== null && num(a) === num(b));
const less = (a, b) => (typeof a === "string" && typeof b === "string" ? a < b : num(a) < num(b));
const atMost = (a, b) => (typeof a === "string" && typeof b === "string" ? a <= b : num(a) <= num(b));

const TWO = new Map([
  ["-", (a, b) => num(a) - num(b)], ["*", (a, b) => num(a) * num(b)], ["/", (a, b) => num(a) / num(b)], ["%", (a, b) => num(a) % num(b)], ["**", (a, b) => num(a) ** num(b)],
  ["&", (a, b) => num(a) & num(b)], ["|", (a, b) => num(a) | num(b)], ["^", (a, b) => num(a) ^ num(b)], ["<<", (a, b) => num(a) << num(b)], [">>", (a, b) => num(a) >> num(b)], [">>>", (a, b) => num(a) >>> num(b)],
  ["===", same], ["!==", (a, b) => !same(a, b)], ["==", alike], ["!=", (a, b) => !alike(a, b)],
  ["<", less], [">", (a, b) => less(b, a)], ["<=", atMost], [">=", (a, b) => atMost(b, a)],
]);

// from and to, as slice counts them
const span = (n, a, b) => { const at = (v, or) => { const i = v === undefined ? or : whole(v, 0); return i < 0 ? Math.max(0, n + i) : Math.min(n, i); }; const from = at(a, 0); return [from, Math.max(from, at(b, n))]; };

const LISTS = new Map(Object.entries({
  push(x, l, v) { x.grows(l, v.length); for (const one of v) l.push(one); return l.length; },
  pop: (x, l) => l.pop(),
  shift(x, l) { x.step(l.length >> 3); return l.shift(); },
  unshift(x, l, v) { x.grows(l, v.length); x.step(l.length >> 3); l.unshift(...v); return l.length; },
  slice(x, l, [a, b]) { return x.list(l.slice(...span(l.length, a, b))); },
  splice(x, l, [a, n, ...v]) {
    const [from] = span(l.length, a), out = Math.max(0, Math.min(l.length - from, n === undefined ? l.length : whole(n, 0)));
    x.grows(l, v.length);
    x.step(l.length >> 3);
    return x.list(l.splice(from, out, ...v));
  },
  concat(x, l, v) { let out = l; for (const more of v) { x.step(out.length >> 3); x.room(out.length + (Array.isArray(more) ? more.length : 1)); out = out.concat(Array.isArray(more) ? more : [more]); } return x.list(out === l ? l.slice() : out); },
  join(x, l, [by = ","]) { let s = ""; l.forEach((v, i) => { x.step(1); s = x.text(s + (i ? str(by) : "") + str(v ?? "")); }); return s; },
  reverse(x, l) { x.step(l.length >> 3); return l.reverse(); },
  fill(x, l, [v, a, b]) { x.step(l.length >> 3); return l.fill(v, ...span(l.length, a, b)); },
  at: (x, l, [i]) => l.at(whole(i, 0)),
  indexOf(x, l, [v]) { x.step(l.length >> 3); return l.indexOf(v); },
  includes(x, l, [v]) { x.step(l.length >> 3); return l.includes(v); },
  map(x, l, [f]) { return x.list(l.map((v, i) => x.call(f, [v, i, l]))); },
  forEach(x, l, [f]) { l.forEach((v, i) => x.call(f, [v, i, l])); },
  filter(x, l, [f]) { return x.list(l.filter((v, i) => x.call(f, [v, i, l]))); },
  find: (x, l, [f]) => l.find((v, i) => x.call(f, [v, i, l])),
  findIndex: (x, l, [f]) => l.findIndex((v, i) => x.call(f, [v, i, l])),
  some: (x, l, [f]) => l.some((v, i) => x.call(f, [v, i, l])),
  every: (x, l, [f]) => l.every((v, i) => x.call(f, [v, i, l])),
  reduce(x, l, [f, ...first]) { const act = (a, v, i) => x.call(f, [a, v, i, l]); if (!first.length && !l.length) throw new Bad("nothing to reduce"); return first.length ? l.reduce(act, first[0]) : l.reduce(act); },
  sort(x, l, [f]) { x.step(l.length); return l.sort(f === undefined ? (a, b) => { x.step(1); return str(a) < str(b) ? -1 : str(a) > str(b) ? 1 : 0; } : (a, b) => num(x.call(f, [a, b])) || 0); },
  flat(x, l) { const out = []; for (const v of l) { const more = Array.isArray(v) ? v : [v]; x.room(out.length + more.length); for (const one of more) out.push(one); } return x.list(out); },
}));

const looks = (x, s, v) => x.step((s.length * str(v).length) >> 6);
const TEXTS = new Map(Object.entries({
  slice: (x, s, [a, b]) => s.slice(...span(s.length, a, b)),
  charAt: (x, s, [i]) => s.charAt(whole(i, 0)),
  indexOf(x, s, [v]) { looks(x, s, v); return s.indexOf(str(v)); },
  includes(x, s, [v]) { looks(x, s, v); return s.includes(str(v)); },
  split(x, s, [by]) { looks(x, s, by); return x.pieces(by === undefined ? [s] : s.split(str(by)), s); },
  padStart: (x, s, [n, by = " "]) => s.padStart(Math.min(LIMITS.text, whole(n, 0)), str(by)),
  repeat(x, s, [n]) { const times = Math.max(0, whole(n, 0)); if (s.length * times > LIMITS.text) throw new Over("a text too long"); return s.repeat(times); },
  toUpperCase: (x, s) => s.toUpperCase(),
  toLowerCase: (x, s) => s.toLowerCase(),
}));

const NUMBERS = new Map(Object.entries({
  toFixed: (x, n, [d]) => n.toFixed(Math.max(0, Math.min(20, whole(d, 0)))),
  toString: (x, n, [r]) => n.toString(Math.max(2, Math.min(36, whole(r, 10)))),
}));

const record = (o) => new Map(Object.entries(o));
const maths = () => {
  const all = new Map(["abs", "acos", "asin", "atan", "atan2", "cbrt", "ceil", "cos", "exp", "floor", "log", "log10", "log2", "pow", "round", "sign", "sin", "sqrt", "tan", "tanh", "trunc"].map((n) => [n, new Native((x, v) => Math[n](num(v[0]), num(v[1])))]));
  for (const n of ["min", "max", "hypot"]) all.set(n, new Native((x, v) => { x.step(v.length); return Math[n](...v.map(num)); }));
  for (const n of ["PI", "E", "SQRT2", "LN2"]) all.set(n, Math[n]);
  return all;
};
// the same numbers for the same seed: a scene plays as it was tried
export function dice(seed) {
  let s = seed | 0;
  return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; };
}

export class Box {
  /** `program`: a tree of read.js; `given`: { name: value }, each a value of the language, Given or Native */
  constructor(program, given = {}, seed = 1) {
    this.steps = 0;
    this.kept = 0;
    this.deep = 0;
    this.got = undefined; // what a function gives back, on its way up
    const roll = dice(seed);
    this.world = new Scope(null);
    const math = maths();
    math.set("random", new Native(() => roll()));
    const all = {
      Math: math, Infinity, NaN,
      Number: new Native((x, [v]) => num(v)), String: new Native((x, [v]) => x.text(str(v))), Boolean: new Native((x, [v]) => Boolean(v)),
      parseInt: new Native((x, [v]) => parseInt(str(v), 10)), parseFloat: new Native((x, [v]) => parseFloat(str(v))), isNaN: new Native((x, [v]) => Number.isNaN(num(v))),
      Array: record({
        from: new Native((x, [of, f]) => {
          const l = of instanceof Map ? new Array(x.room(Math.max(0, whole(of.get("length"), 0)))).fill(undefined) : Array.isArray(of) ? of.slice() : typeof of === "string" ? x.pieces([...of], of) : [];
          return x.list(f === undefined ? l : l.map((v, i) => x.call(f, [v, i])));
        }),
        isArray: new Native((x, [v]) => Array.isArray(v)),
      }),
      Object: record({
        keys: new Native((x, [v]) => x.list(v instanceof Map ? [...v.keys()] : [])),
        values: new Native((x, [v]) => x.list(v instanceof Map ? [...v.values()] : [])),
        entries: new Native((x, [v]) => x.list(v instanceof Map ? [...v].map((e) => x.list(e)) : [])),
      }),
      ...given,
    };
    for (const [name, v] of Object.entries(all)) this.world.names.set(name, { v, fixed: true });
    this.own = new Scope(this.world);
    this.run = this.block(program);
  }

  step(n = 1) { if ((this.steps += n) > LIMITS.steps) throw new Over("too many steps"); }
  keep(n) { if ((this.kept += n) > LIMITS.kept) throw new Over("too much kept"); }
  room(n) { if (n > LIMITS.list) throw new Over("a list too long"); return n; }
  list(l) { this.room(l.length); this.step(l.length >> 3); this.keep(4 + l.length); return l; }
  grows(l, n) { this.room(l.length + n); this.step(n); this.keep(n); }
  // every text made comes by here, whichever way it was: a head of its own, and two bytes a letter
  text(s) { if (s.length > LIMITS.text) throw new Over("a text too long"); this.keep(2 + (s.length >> 3)); return s; }
  // a text taken apart: each of them has a head
  pieces(l, of) { this.keep(2 * l.length + (of.length >> 3)); return this.list(l); }
  made(v) { return typeof v === "string" ? this.text(v) : v; }

  /** Runs the whole of it once: its functions and what it keeps are there then */
  start() {
    this.steps = 0;
    this.deep = 0;
    this.run(this.own);
  }
  /** Something it has by that name, or undefined */
  value(name) { return this.own.names.get(name)?.v; }
  /** Calls one of its functions, its steps counted from none */
  go(name, args) {
    this.steps = 0;
    this.deep = 0;
    return this.call(this.value(name), args);
  }

  call(f, args) {
    this.step(2);
    if (f instanceof Native) return f.act(this, args);
    if (!(f instanceof Fn)) throw new Bad("this is not a function");
    if (++this.deep > LIMITS.calls) throw new Over("functions within functions too deep");
    this.keep(4 + args.length);
    const scope = new Scope(f.scope), { params, body, of } = f.of;
    params.forEach((p, i) => (p.rest ? p.rest(scope, this.list(args.slice(i))) : p.to(scope, args[i])));
    let out;
    if (of) out = of(scope);
    else if (body(scope) === RETURN) { out = this.got; this.got = undefined; }
    this.deep--;
    return out;
  }

  get(o, key, line) {
    if (o instanceof Map) return o.get(str(key));
    if (Array.isArray(o)) return key === "length" ? o.length : Number.isInteger(num(key)) && num(key) >= 0 ? o[num(key)] : undefined;
    if (typeof o === "string") return key === "length" ? o.length : Number.isInteger(num(key)) ? this.made(o.charAt(num(key)) || undefined) : undefined;
    if (o instanceof Given) return o.read(str(key));
    if ((o ?? null) === null) throw new Bad(`nothing there to read ${str(key).slice(0, 40)} of`, line);
    return undefined;
  }

  set(o, key, v, line) {
    if (o instanceof Map) {
      const k = str(key);
      if (!o.has(k)) { this.room(o.size); this.keep(6 + (k.length >> 3)); }
      o.set(k, v);
    } else if (Array.isArray(o)) {
      const i = num(key);
      if (key === "length" && Number.isInteger(num(v)) && num(v) >= 0 && num(v) <= o.length) { o.length = num(v); return; }
      if (!Number.isInteger(i) || i < 0) throw new Bad("a list has only numbered places", line);
      if (i >= o.length) { this.grows(o, i + 1 - o.length); while (o.length < i) o.push(undefined); }
      o[i] = v;
    } else if (o instanceof Given) o.write(str(key), v);
    else throw new Bad(`nothing there to set ${str(key).slice(0, 40)} of`, line);
  }

  // a.b(c): one of its own first, then what lists, texts and numbers can do
  ask(o, key, args, line) {
    const name = str(key);
    if (o instanceof Map) { const f = o.get(name); if (!callable(f)) throw new Bad(`there is no ${name.slice(0, 40)} here`, line); return this.call(f, args); }
    this.step(2);
    if (o instanceof Given) { const v = o.call(name, args); if (v instanceof Given) this.keep(64); return v; }
    const ways = Array.isArray(o) ? LISTS : typeof o === "string" ? TEXTS : typeof o === "number" ? NUMBERS : null;
    const f = ways?.get(name);
    if (!f) throw new Bad(ways ? `there is no ${name.slice(0, 40)} here` : `nothing there to call ${name.slice(0, 40)} of`, line);
    // (a list gives what it holds, or counts what it makes)
    return Array.isArray(o) ? f(this, o, args) : this.made(f(this, o, args));
  }

  // the things of a list, a text or a record's entries, for `of` and `...`
  each(v, line) {
    if (Array.isArray(v)) return v;
    if (typeof v === "string") return this.pieces([...v], v);
    throw new Bad("this is not a list", line);
  }

  block(all) {
    const first = all.filter((s) => s.t === "function").map((s) => [s.name, this.value1(s.of)]), rest = all.filter((s) => s.t !== "function").map((s) => this.act(s));
    return (scope) => {
      for (const [name, f] of first) scope.names.set(name, { v: f(scope), fixed: false });
      for (const s of rest) { const how = s(scope); if (how) return how; }
      return undefined;
    };
  }
  // a block with names of its own has a place of its own for them
  inner(all) {
    const run = this.block(all);
    if (!all.some((s) => s.t === "declare" || s.t === "function")) return run;
    return (scope) => { this.keep(4); return run(new Scope(scope)); };
  }

  // a thing to do: gives BREAK, CONTINUE or RETURN where it ends more than itself
  act(s) {
    const does = this.actOf(s);
    return (scope) => {
      this.step();
      try { return does(scope); } catch (e) { throw this.placed(e, s.line); }
    };
  }
  placed(e, line) {
    if (e instanceof Bad && !/^line /.test(e.message)) e.message = `line ${line}: ${e.message}`;
    return e;
  }
  actOf(s) {
    switch (s.t) {
      case "none": return () => undefined;
      case "block": return this.inner(s.all);
      case "function": { const f = this.value1(s.of); return (scope) => { scope.names.set(s.name, { v: f(scope), fixed: false }); }; }
      case "do it": { const of = this.value1(s.of); return (scope) => { of(scope); }; }
      case "declare": {
        const all = s.all.map(({ to, from }) => ({ to: this.give(to, s.fixed ? "const" : "let"), from: from && this.value1(from) }));
        return (scope) => { for (const { to, from } of all) to(scope, from ? from(scope) : undefined); };
      }
      case "if": {
        const test = this.value1(s.test), yes = this.act(s.yes), no = s.no && this.act(s.no);
        return (scope) => (test(scope) ? yes(scope) : no?.(scope));
      }
      case "for": {
        const first = s.first && this.act(s.first), test = s.test && this.value1(s.test), step = s.step && this.value1(s.step), body = this.act(s.body);
        return (outer) => {
          let scope = first ? new Scope(outer) : outer;
          first?.(scope);
          while (!test || test(scope)) {
            this.step();
            const how = body(scope);
            if (how === BREAK) break;
            if (how === RETURN) return how;
            // each turn has its own: a function made in it keeps that
            if (first) { this.keep(4); const next = new Scope(outer); for (const [name, c] of scope.names) next.names.set(name, { v: c.v, fixed: c.fixed }); scope = next; }
            step?.(scope);
          }
          return undefined;
        };
      }
      case "do": {
        const test = this.value1(s.test), body = this.act(s.body);
        return (scope) => {
          do {
            this.step();
            const how = body(scope);
            if (how === BREAK) break;
            if (how === RETURN) return how;
          } while (test(scope));
          return undefined;
        };
      }
      case "each": {
        const of = this.value1(s.of), to = this.give(s.to, s.fixed ? "const" : "let"), body = this.act(s.body);
        return (outer) => {
          const all = this.each(of(outer), s.line);
          for (let i = 0; i < all.length; i++) {
            this.step();
            this.keep(4);
            const scope = new Scope(outer);
            to(scope, all[i]);
            const how = body(scope);
            if (how === BREAK) break;
            if (how === RETURN) return how;
          }
          return undefined;
        };
      }
      case "return": { const of = s.of && this.value1(s.of); return (scope) => { this.got = of ? of(scope) : undefined; return RETURN; }; }
      case "break": return () => BREAK;
      case "continue": return () => CONTINUE;
      case "switch": {
        const of = this.value1(s.of), cases = s.cases.map((c) => ({ test: c.test && this.value1(c.test), all: this.block(c.all) }));
        return (outer) => {
          const v = of(outer), scope = new Scope(outer);
          let at = cases.findIndex((c) => { this.step(); return c.test && c.test(scope) === v; });
          if (at < 0) at = cases.findIndex((c) => !c.test);
          for (; at >= 0 && at < cases.length; at++) { const how = cases[at].all(scope); if (how === BREAK) break; if (how) return how; }
          return undefined;
        };
      }
      default: throw new Bad("not known", s.line);
    }
  }

  // gives a value to a name, to a place, or to the names of a pattern. `how`: let or const, or none for one that is there
  give(to, how) {
    if (to.t === "name") {
      const { name, line } = to;
      if (how) return (scope, v) => { this.keep(2); scope.names.set(name, { v, fixed: how === "const" }); };
      return (scope, v) => {
        const c = scope.find(name);
        if (!c) throw new Bad(`${name} is not there`, line);
        if (c.fixed) throw new Bad(`${name} stays as it is`, line);
        c.v = v;
      };
    }
    if (to.t === "get") {
      const of = this.value1(to.of), key = this.value1(to.key);
      return (scope, v) => this.set(of(scope), key(scope), v, to.line);
    }
    const all = to.all.map((p) => p && (p.rest ? { rest: this.give(p.rest, how) } : { key: p.key, to: this.or(p, how) }));
    if (to.t === "record") return (scope, v) => { for (const p of all) p.to(scope, this.get(v, p.key, to.line)); };
    return (scope, v) => {
      const from = this.each(v, to.line);
      all.forEach((p, i) => { if (p) { if (p.rest) p.rest(scope, this.list(from.slice(i))); else p.to(scope, from[i]); } });
    };
  }
  // with `= else` for one that is not there
  or(p, how) {
    const to = this.give(p.to, how), or = p.or && this.value1(p.or);
    return or ? (scope, v) => to(scope, v === undefined ? or(scope) : v) : to;
  }

  args(all) {
    const parts = all.map((a) => (a.t === "spread" ? { more: this.value1(a.of), line: a.line } : { one: this.value1(a) }));
    if (!parts.some((p) => p.more)) return (scope) => parts.map((p) => p.one(scope));
    return (scope) => {
      const out = [];
      for (const p of parts) {
        if (p.one) { out.push(p.one(scope)); continue; }
        const more = this.each(p.more(scope), p.line);
        this.room(out.length + more.length);
        this.step(more.length >> 3);
        for (const v of more) out.push(v);
      }
      return out;
    };
  }

  two(sign) {
    if (sign === "+") return (a, b) => (typeof a === "string" || typeof b === "string" ? this.text(str(a) + str(b)) : num(a) + num(b));
    return TWO.get(sign);
  }

  value1(e) {
    switch (e.t) {
      case "value": { const { v } = e; return () => v; }
      case "name": {
        const { name, line } = e;
        return (scope) => { this.step(); const c = scope.find(name); if (!c) throw new Bad(`${name} is not there`, line); return c.v; };
      }
      case "template": {
        const parts = e.parts.map((p) => this.value1(p));
        return (scope) => { let s = ""; for (const p of parts) s = this.text(s + str(p(scope))); return s; };
      }
      case "list": { const args = this.args(e.all); return (scope) => this.list(args(scope)); }
      case "record": {
        const all = e.all.map((p) => (p.spread ? { spread: this.value1(p.spread) } : { key: this.value1(p.key), of: this.value1(p.of) }));
        return (scope) => {
          this.keep(12);
          const m = new Map();
          for (const p of all) {
            this.step();
            if (!p.spread) { this.set(m, p.key(scope), p.of(scope), e.line); continue; }
            const more = p.spread(scope);
            if (more instanceof Map) for (const [k, v] of more) { this.step(); this.set(m, k, v, e.line); }
          }
          return m;
        };
      }
      case "fn": {
        const of = { params: e.params.map((p) => (p.rest ? { rest: this.give(p.rest, "let") } : { to: this.or(p, "let") })), body: e.body && this.block(e.body), of: e.of && this.value1(e.of) };
        return (scope) => { this.keep(6); return new Fn(of, scope); };
      }
      case "then": { const a = this.value1(e.a), b = this.value1(e.b); return (scope) => { a(scope); return b(scope); }; }
      case "if else": { const test = this.value1(e.test), yes = this.value1(e.yes), no = this.value1(e.no); return (scope) => { this.step(); return test(scope) ? yes(scope) : no(scope); }; }
      case "of one": {
        const a = this.value1(e.a), { sign } = e;
        if (sign === "!") return (scope) => { this.step(); return !a(scope); };
        if (sign === "-") return (scope) => { this.step(); return -num(a(scope)); };
        if (sign === "+") return (scope) => { this.step(); return num(a(scope)); };
        if (sign === "~") return (scope) => { this.step(); return ~num(a(scope)); };
        return (scope) => { this.step(); const v = a(scope); return callable(v) ? "function" : typeof v; };
      }
      case "two": {
        const a = this.value1(e.a), b = this.value1(e.b), { sign } = e;
        if (sign === "&&") return (scope) => { this.step(); return a(scope) && b(scope); };
        if (sign === "||") return (scope) => { this.step(); return a(scope) || b(scope); };
        if (sign === "??") return (scope) => { this.step(); return a(scope) ?? b(scope); };
        const two = this.two(sign);
        return (scope) => { this.step(); return two(a(scope), b(scope)); };
      }
      case "get": {
        const of = this.value1(e.of), key = this.value1(e.key), { line, maybe } = e;
        return (scope) => { this.step(); const o = of(scope); return maybe && (o ?? null) === null ? undefined : this.get(o, key(scope), line); };
      }
      case "call": {
        const args = this.args(e.args), { line, maybe } = e;
        if (e.of.t === "get") {
          const of = this.value1(e.of.of), key = this.value1(e.of.key);
          return (scope) => { const o = of(scope); return e.of.maybe && (o ?? null) === null ? undefined : this.ask(o, key(scope), args(scope), line); };
        }
        const f = this.value1(e.of);
        return (scope) => { const g = f(scope); return maybe && (g ?? null) === null ? undefined : this.call(g, args(scope)); };
      }
      case "assign": {
        const from = this.value1(e.from), to = this.give(e.to, "");
        if (!e.sign) return (scope) => { this.step(); const v = from(scope); to(scope, v); return v; };
        const now = this.value1(e.to), { sign } = e;
        if (sign === "&&") return (scope) => { this.step(); const v = now(scope); if (!v) return v; const n = from(scope); to(scope, n); return n; };
        if (sign === "||") return (scope) => { this.step(); const v = now(scope); if (v) return v; const n = from(scope); to(scope, n); return n; };
        if (sign === "??") return (scope) => { this.step(); const v = now(scope); if ((v ?? null) !== null) return v; const n = from(scope); to(scope, n); return n; };
        const two = this.two(sign);
        return (scope) => { this.step(); const v = two(now(scope), from(scope)); to(scope, v); return v; };
      }
      case "count": {
        const now = this.value1(e.to), to = this.give(e.to, "");
        return (scope) => { this.step(); const v = num(now(scope)); to(scope, v + e.by); return e.first ? v + e.by : v; };
      }
      default: throw new Bad("not known here", e.line);
    }
  }
}
