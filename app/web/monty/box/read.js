// The little language Monty writes his own scenes in (docs/design/monty.md,
// Mania mode): looks like JavaScript, and is read here into a tree that
// run.js carries out step by step. The browser never runs any of it. What is
// not in this file cannot be written: no class, new, this, import, async.
"use strict";

export class Bad extends Error {
  constructor(why, line = 0) { super(line ? `line ${line}: ${why}` : why); }
}

const MOST = 12_000; // letters of a program
const DEEP = 40; // things within things
const LONG = 200; // a chain: a + b + c, or a.b.c

const SPACE = /(?:[ \t\r\n\u00a0\ufeff]|\/\/[^\n]*|\/\*[^]*?\*\/)+/y;
const NAME = /[A-Za-z_$][\w$]*/y;
const NUMBER = /0[xX][\da-fA-F]+|(?:\d+\.?\d*|\.\d+)(?:[eE][+-]?\d+)?/y;
const SIGN = /\.\.\.|=>|===|!==|\*\*=|>>>=|<<=|>>=|>>>|&&=|\|\|=|\?\?=|==|!=|<=|>=|&&|\|\||\?\?|\?\.(?!\d)|\+\+|--|\+=|-=|\*=|\/=|%=|&=|\|=|\^=|\*\*|<<|>>|[-+*/%&|^~!<>=?:;,.(){}[\]]/y;
const WORDS = new Set(["let", "const", "var", "function", "if", "else", "for", "of", "while", "do", "break", "continue", "return", "switch", "case", "default", "true", "false", "null", "undefined", "typeof"]);
const NOT_HERE = new Set(["class", "new", "this", "super", "import", "export", "async", "await", "yield", "try", "catch", "finally", "throw", "delete", "in", "instanceof", "void", "with", "debugger", "enum", "static"]);
const ESCAPES = new Map([["n", "\n"], ["t", "\t"], ["r", "\r"], ["b", "\b"], ["0", "\0"]]);

// the words and signs of a text: { k: kind, v: value, line, nl: a new line before it }
function words(src) {
  let i = 0, line = 1, nested = 0;
  const at = (re) => { re.lastIndex = i; const m = re.exec(src); if (!m) return null; i = re.lastIndex; return m[0]; };
  const lines = (s) => { for (const c of s) if (c === "\n") line++; };

  function text(end) {
    let s = "";
    for (;;) {
      const c = src[i++];
      if (c === undefined || (c === "\n" && end !== "`")) throw new Bad("a text that does not end", line);
      if (c === end) return { s, more: false };
      if (c === "\n") line++;
      if (end === "`" && c === "$" && src[i] === "{") { i++; return { s, more: true }; }
      if (c !== "\\") { s += c; continue; }
      const e = src[i++];
      if (e === "u" || e === "x") {
        const m = (e === "x" ? /^[\da-fA-F]{2}/ : /^(?:[\da-fA-F]{4}|\{[\da-fA-F]{1,6}\})/).exec(src.slice(i, i + 8));
        const code = m ? parseInt(m[0].replace(/[{}]/g, ""), 16) : -1;
        if (code < 0 || code > 0x10ffff) throw new Bad("a letter's number that is none", line);
        i += m[0].length;
        s += String.fromCodePoint(code);
      } else if (e === "\n") line++;
      else s += ESCAPES.get(e) ?? e ?? "";
    }
  }

  function until(close) {
    const out = [];
    let open = 0;
    for (;;) {
      const gap = at(SPACE) ?? "", nl = gap.includes("\n"), from = line + (gap.match(/\n/g) ?? []).length;
      lines(gap);
      const add = (k, v) => out.push({ k, v, line: from, nl });
      if (i >= src.length) {
        if (close) throw new Bad("a text that does not end", line);
        out.push({ k: "end", v: "the end", line, nl: true });
        return out;
      }
      const c = src[i];
      if (close && c === "}" && !open) { i++; out.push({ k: "end", v: "}", line, nl }); return out; }
      if (/[\d.]/.test(c)) {
        const n = at(NUMBER);
        if (n !== null) {
          if (/[\w$]/.test(src[i] ?? "")) throw new Bad(`${n}${src[i]} is no number`, line);
          add("number", Number(n));
          continue;
        }
      }
      const name = at(NAME);
      if (name !== null) {
        if (NOT_HERE.has(name)) { if (out.at(-1)?.v !== "." && out.at(-1)?.v !== "?.") throw new Bad(`there is no "${name}" here`, line); }
        add(WORDS.has(name) ? "word" : "name", name);
        continue;
      }
      if (c === "\"" || c === "'") { i++; add("text", text(c).s); continue; }
      if (c === "`") {
        i++;
        if (++nested > 4) throw new Bad("texts within texts too deep", line);
        const parts = [];
        for (let t = text("`"); ; t = text("`")) {
          parts.push(t.s);
          if (!t.more) break;
          parts.push(until(true));
        }
        nested--;
        add("template", parts);
        continue;
      }
      const sign = at(SIGN);
      if (sign === null) throw new Bad(`${c} is not known here`, line);
      if (sign === "{") open++;
      if (sign === "}") open--;
      add("sign", sign);
    }
  }
  return until(false);
}

const LEVELS = [["??"], ["||"], ["&&"], ["|"], ["^"], ["&"], ["==", "!=", "===", "!=="], ["<", ">", "<=", ">="], ["<<", ">>", ">>>"], ["+", "-"], ["*", "/", "%"], ["**"]];
const LEVEL = new Map(LEVELS.flatMap((signs, n) => signs.map((s) => [s, n + 1])));
const POWER = LEVELS.length;
const ASSIGN = new Set(["=", "+=", "-=", "*=", "/=", "%=", "**=", "<<=", ">>=", ">>>=", "&=", "|=", "^=", "&&=", "||=", "??="]);

class Reader {
  constructor(all, deep = 0) { this.all = all; this.i = 0; this.deep = deep; }

  get now() { return this.all[this.i]; }
  bad(why) { throw new Bad(why, this.now.line); }
  is(v, ahead = 0) { const t = this.all[this.i + ahead]; return t !== undefined && (t.k === "sign" || t.k === "word") && t.v === v; }
  take(v) { if (!this.is(v)) return false; this.i++; return true; }
  need(v) { if (!this.take(v)) this.bad(`${v} is missing before ${this.said()}`); }
  said() { return this.now.k === "template" ? "a text" : JSON.stringify(this.now.v); }
  name() { if (this.now.k !== "name") this.bad(`${this.said()} is not a name`); return this.all[this.i++].v; }
  // a property's name may be any word
  key() { if (this.now.k !== "name" && this.now.k !== "word") this.bad(`${this.said()} is not a name`); return this.all[this.i++].v; }
  within(what) {
    if (++this.deep > DEEP) this.bad("too much within itself");
    const got = what();
    this.deep--;
    return got;
  }
  end() { if (!this.take(";") && !this.is("}") && this.now.k !== "end" && !this.now.nl) this.bad(`${this.said()} is not expected`); }

  program() {
    const all = [];
    while (this.now.k !== "end") all.push(this.statement());
    return all;
  }

  block() {
    this.need("{");
    const all = [];
    while (!this.is("}")) { if (this.now.k === "end") this.bad("} is missing"); all.push(this.statement()); }
    this.i++;
    return all;
  }

  statement() { return this.within(() => this.statementOf()); }
  statementOf() {
    const { line } = this.now;
    if (this.take(";")) return { t: "none", line };
    if (this.is("{")) return { t: "block", line, all: this.block() };
    if (this.is("function") && this.all[this.i + 1].k === "name") {
      this.i++;
      const name = this.name();
      return { t: "function", line, name, of: this.func(line) };
    }
    if (this.is("let") || this.is("const") || this.is("var")) { const d = this.declared(); this.end(); return d; }
    if (this.take("if")) {
      this.need("(");
      const test = this.expr();
      this.need(")");
      const yes = this.statement();
      return { t: "if", line, test, yes, no: this.take("else") ? this.statement() : null };
    }
    if (this.take("while")) {
      this.need("(");
      const test = this.expr();
      this.need(")");
      return { t: "for", line, first: null, test, step: null, body: this.statement() };
    }
    if (this.take("do")) {
      const body = this.statement();
      this.need("while");
      this.need("(");
      const test = this.expr();
      this.need(")");
      this.take(";");
      return { t: "do", line, test, body };
    }
    if (this.take("for")) return this.loop(line);
    if (this.take("return")) {
      const none = this.is(";") || this.is("}") || this.now.k === "end" || this.now.nl;
      const of = none ? null : this.expr();
      this.end();
      return { t: "return", line, of };
    }
    if (this.is("break") || this.is("continue")) { const t = this.all[this.i++].v; this.end(); return { t, line }; }
    if (this.take("switch")) {
      this.need("(");
      const of = this.expr();
      this.need(")");
      this.need("{");
      const cases = [];
      while (!this.take("}")) {
        const test = this.take("default") ? null : (this.need("case"), this.expr());
        this.need(":");
        const all = [];
        while (!this.is("case") && !this.is("default") && !this.is("}")) { if (this.now.k === "end") this.bad("} is missing"); all.push(this.statement()); }
        cases.push({ test, all });
      }
      return { t: "switch", line, of, cases };
    }
    const of = this.expr();
    this.end();
    return { t: "do it", line, of };
  }

  declared() {
    const { line } = this.now, fixed = this.is("const");
    this.i++;
    const all = [];
    do {
      const to = this.pattern();
      all.push({ to, from: this.take("=") ? this.one() : null });
    } while (this.take(","));
    return { t: "declare", line, fixed, all };
  }

  loop(line) {
    this.need("(");
    const declares = this.is("let") || this.is("const") || this.is("var");
    if (declares) {
      const from = this.i, fixed = this.is("const");
      this.i++;
      const to = this.pattern();
      if (this.take("of")) {
        const of = this.expr();
        this.need(")");
        return { t: "each", line, fixed, to, of, body: this.statement() };
      }
      this.i = from;
    }
    const first = this.is(";") ? null : declares ? this.declared() : { t: "do it", line, of: this.expr() };
    this.need(";");
    const test = this.is(";") ? null : this.expr();
    this.need(";");
    const step = this.is(")") ? null : this.expr();
    this.need(")");
    return { t: "for", line, first, test, step, body: this.statement() };
  }

  // what a value is given to: a name, or [a, b] and { a, b: c } with `= else`
  pattern() { return this.within(() => this.patternOf()); }
  patternOf() {
    const { line } = this.now;
    if (this.take("[")) {
      const all = [];
      while (!this.take("]")) {
        if (this.take(",")) { all.push(null); continue; }
        all.push(this.take("...") ? { rest: this.pattern() } : this.otherwise(this.pattern()));
        if (!this.is("]")) this.need(",");
      }
      return { t: "list", line, all };
    }
    if (this.take("{")) {
      const all = [];
      while (!this.take("}")) {
        const key = this.key();
        all.push({ key, ...this.otherwise(this.take(":") ? this.pattern() : { t: "name", line, name: key }) });
        if (!this.is("}")) this.need(",");
      }
      return { t: "record", line, all };
    }
    return { t: "name", line, name: this.name() };
  }
  otherwise(to) { return { to, or: this.take("=") ? this.one() : null }; }

  func(line) {
    this.need("(");
    const params = [];
    while (!this.take(")")) {
      params.push(this.take("...") ? { rest: this.pattern() } : this.otherwise(this.pattern()));
      if (!this.is(")")) this.need(",");
    }
    return { t: "fn", line, params, body: this.within(() => this.block()), of: null };
  }

  expr() {
    let of = this.one();
    for (let n = 0; this.is(","); n++) {
      if (n > LONG) this.bad("too long");
      const { line } = this.all[this.i++];
      of = { t: "then", line, a: of, b: this.one() };
    }
    return of;
  }

  one() { return this.within(() => this.oneOf()); }
  oneOf() {
    const { line } = this.now;
    if (this.arrow()) {
      const params = [];
      if (this.now.k === "name") params.push({ to: { t: "name", line, name: this.name() }, or: null });
      else {
        this.need("(");
        while (!this.take(")")) {
          params.push(this.take("...") ? { rest: this.pattern() } : this.otherwise(this.pattern()));
          if (!this.is(")")) this.need(",");
        }
      }
      this.need("=>");
      return this.is("{") ? { t: "fn", line, params, body: this.block(), of: null } : { t: "fn", line, params, body: null, of: this.one() };
    }
    const left = this.binary(1);
    if (this.take("?")) {
      const yes = this.one();
      this.need(":");
      return { t: "if else", line, test: left, yes, no: this.one() };
    }
    if (this.now.k === "sign" && ASSIGN.has(this.now.v)) {
      const sign = this.all[this.i++].v;
      const to = sign === "=" ? this.target(left) : left;
      if (sign !== "=" && left.t !== "name" && left.t !== "get") this.bad("this can't be given a value");
      return { t: "assign", line, sign: sign.slice(0, -1), to, from: this.one() };
    }
    return left;
  }

  arrow() {
    if (this.now.k === "name") return this.is("=>", 1);
    if (!this.is("(")) return false;
    let open = 0;
    for (let j = this.i; j < this.all.length; j++) {
      const { k, v } = this.all[j];
      if (k !== "sign") continue;
      if (v === "(" || v === "[" || v === "{") open++;
      else if ((v === ")" || v === "]" || v === "}") && !--open) return this.all[j + 1]?.k === "sign" && this.all[j + 1].v === "=>";
    }
    return false;
  }

  // [a, b] = [b, a]: what was read as a list is what is given to
  target(e) {
    if (e.t === "name" || e.t === "get") return e;
    if (e.t === "list") return { t: "list", line: e.line, all: e.all.map((x) => (x.t === "spread" ? { rest: this.target(x.of) } : { to: this.target(x), or: null })) };
    return this.bad("this can't be given a value");
  }

  binary(least) {
    let a = this.unary();
    for (let n = 0; ; n++) {
      const level = this.now.k === "sign" ? LEVEL.get(this.now.v) : undefined;
      if (!level || level < least) return a;
      if (n > LONG) this.bad("too long");
      const { v: sign, line } = this.all[this.i++];
      const b = this.within(() => this.binary(level === POWER ? level : level + 1));
      a = { t: "two", line, sign, a, b };
    }
  }

  unary() {
    const { line } = this.now;
    for (const sign of ["!", "-", "+", "~", "typeof"]) if (this.take(sign)) return { t: "of one", line, sign, a: this.within(() => this.unary()) };
    if (this.is("++") || this.is("--")) {
      const { v } = this.all[this.i++];
      return this.stepped(this.within(() => this.unary()), v, true, line);
    }
    const a = this.reached();
    return (this.is("++") || this.is("--")) && !this.now.nl ? this.stepped(a, this.all[this.i++].v, false, line) : a;
  }
  stepped(to, sign, first, line) {
    if (to.t !== "name" && to.t !== "get") this.bad("this can't be counted up");
    return { t: "count", line, to, by: sign === "++" ? 1 : -1, first };
  }

  // a, a.b, a[b], a(b), a?.b
  reached() {
    let a = this.first();
    for (let n = 0; ; n++) {
      if (n > LONG) this.bad("too long");
      const { line } = this.now;
      const maybe = this.take("?.");
      if (this.take("[")) { const key = this.expr(); this.need("]"); a = { t: "get", line, of: a, key, maybe }; }
      else if (this.take("(")) a = { t: "call", line, of: a, args: this.items(")"), maybe };
      else if (maybe || this.take(".")) a = { t: "get", line, of: a, key: { t: "value", v: this.key() }, maybe };
      else return a;
    }
  }

  items(close) {
    const all = [];
    while (!this.take(close)) {
      const { line } = this.now;
      all.push(this.take("...") ? { t: "spread", line, of: this.one() } : this.one());
      if (!this.is(close)) this.need(",");
    }
    return all;
  }

  first() {
    const t = this.now, { line } = t;
    if (t.k === "number" || t.k === "text") { this.i++; return { t: "value", v: t.v }; }
    if (t.k === "template") {
      this.i++;
      const parts = t.v.map((p) => {
        if (typeof p === "string") return { t: "value", v: p };
        const r = new Reader(p, this.deep + 1), of = r.expr();
        if (r.now.k !== "end") r.bad(`${r.said()} is not expected`);
        return of;
      });
      return { t: "template", line, parts };
    }
    if (t.k === "name") { this.i++; return { t: "name", line, name: t.v }; }
    for (const [w, v] of [["true", true], ["false", false], ["null", null], ["undefined", undefined]]) if (this.take(w)) return { t: "value", v };
    if (this.take("(")) { const of = this.expr(); this.need(")"); return of; }
    if (this.take("[")) return { t: "list", line, all: this.items("]") };
    if (this.take("function")) { if (this.now.k === "name") this.i++; return this.func(line); }
    if (this.take("{")) {
      const all = [];
      while (!this.take("}")) {
        if (this.take("...")) all.push({ spread: this.one() });
        else if (this.take("[")) { const key = this.expr(); this.need("]"); this.need(":"); all.push({ key, of: this.one() }); }
        else {
          const name = this.now, word = name.k === "text" || name.k === "number" ? (this.i++, String(name.v)) : this.key(), key = { t: "value", v: word };
          if (this.is("(")) all.push({ key, of: this.func(line) });
          else if (this.take(":")) all.push({ key, of: this.one() });
          else if (name.k === "name") all.push({ key, of: { t: "name", line, name: word } });
          else this.bad(": is missing");
        }
        if (!this.is("}")) this.need(",");
      }
      return { t: "record", line, all };
    }
    return this.bad(`${this.said()} is not expected`);
  }
}

export function read(text) {
  if (typeof text !== "string" || text.length > MOST) throw new Bad(`longer than ${MOST} letters`);
  return new Reader(words(text)).program();
}
