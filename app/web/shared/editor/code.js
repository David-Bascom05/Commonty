// The languages of a line of code and their colours. What is typed is plain text: the
// colours lie over it (CSS highlights), so the cursor, undo and what is copied know
// nothing of them. A window that has no such thing shows the text without
"use strict";

const words = (t) => new Set(t.split(" "));
const C = "if else for while do switch case default break continue return goto struct enum union typedef static const extern sizeof void int char float double long short unsigned signed bool true false";
const JS = "if else for while do switch case default break continue return function class extends new this super const let var import export from as async await yield try catch finally throw typeof instanceof in of delete void null undefined true false static get set";
// `line`, `block`: how a comment begins; `quotes`: what a text stands in; `long`: one over several lines
const c = { line: ["//"], block: [["/*", "*/"]], quotes: "\"'" }, hash = { line: ["#"], quotes: "\"'" };
export const LANGUAGES = {
  c: { label: "C", ...c, words: words(C) },
  cpp: { label: "C++", ...c, words: words(`${C} class public private protected virtual override template typename namespace using new delete this nullptr auto constexpr try catch throw operator friend inline`) },
  csharp: { label: "C#", ...c, words: words(`${C} class public private protected internal virtual override abstract sealed interface namespace using new this base null var string object async await try catch finally throw foreach in is as get set`) },
  css: { label: "CSS", block: [["/*", "*/"]], quotes: "\"'", words: words("important media supports keyframes import font-face") },
  diff: { label: "Diff" },
  go: { label: "Go", ...c, quotes: "\"'", long: ["`"], words: words("break case chan const continue default defer else fallthrough for func go goto if import interface map package range return select struct switch type var nil true false") },
  haskell: { label: "Haskell", line: ["--"], block: [["{-", "-}"]], quotes: "\"", words: words("case class data deriving do else if import in infix instance let module newtype of then type where") },
  html: { label: "HTML", block: [["<!--", "-->"]], quotes: "\"'", tags: true },
  java: { label: "Java", ...c, words: words(`${C} class public private protected abstract final interface extends implements package import new this super null try catch finally throw throws boolean byte instanceof synchronized var`) },
  javascript: { label: "JavaScript", ...c, long: ["`"], words: words(JS) },
  json: { label: "JSON", quotes: "\"", words: words("true false null") },
  kotlin: { label: "Kotlin", ...c, words: words("as break class continue do else false for fun if in interface is null object package return super this throw true try typealias val var when while import private public override data sealed companion suspend") },
  lua: { label: "Lua", line: ["--"], block: [["--[[", "]]"]], quotes: "\"'", words: words("and break do else elseif end false for function if in local nil not or repeat return then true until while") },
  nix: { label: "Nix", line: ["#"], block: [["/*", "*/"]], quotes: "\"", long: ["''"], words: words("assert else if in inherit let or rec then true false null with import") },
  php: { label: "PHP", line: ["//", "#"], block: [["/*", "*/"]], quotes: "\"'", words: words(`${JS} echo foreach namespace use public private protected function array isset unset elseif endif`) },
  python: { label: "Python", ...hash, long: ['"""', "'''"], words: words("and as assert async await break class continue def del elif else except False finally for from global if import in is lambda None nonlocal not or pass raise return True try while with yield match case self") },
  r: { label: "R", ...hash, words: words("if else for while repeat function return next break TRUE FALSE NULL NA in library") },
  ruby: { label: "Ruby", ...hash, words: words("alias and begin break case class def do else elsif end ensure false for if in module next nil not or redo rescue retry return self super then true undef unless until when while yield require") },
  rust: { label: "Rust", ...c, quotes: "\"", words: words("as async await break const continue crate dyn else enum extern false fn for if impl in let loop match mod move mut pub ref return self Self static struct super trait true type unsafe use where while") },
  shell: { label: "Shell", ...hash, words: words("if then else elif fi for while until do done case esac function in return export local exit echo cd set unset source") },
  sql: { label: "SQL", line: ["--"], block: [["/*", "*/"]], quotes: "\"'", loose: true, words: words("select from where insert into values update set delete create table drop alter add index view join left right inner outer full on as and or not null is in like between order by group having limit offset union all distinct primary key foreign references default case when then else end with begin commit rollback") },
  swift: { label: "Swift", ...c, words: words("as break case class continue default defer do else enum extension false for func guard if import in init inout is let nil operator private protocol public return self static struct super switch throw throws true try typealias var where while async await") },
  toml: { label: "TOML", ...hash, words: words("true false") },
  typescript: { label: "TypeScript", ...c, long: ["`"], words: words(`${JS} interface type enum implements private public protected readonly abstract declare namespace keyof any unknown never string number boolean object`) },
  yaml: { label: "YAML", ...hash, words: words("true false null yes no") },
};
const ALSO = { js: "javascript", jsx: "javascript", mjs: "javascript", ts: "typescript", tsx: "typescript", py: "python", rs: "rust", sh: "shell", bash: "shell", zsh: "shell", console: "shell", "c++": "cpp", cs: "csharp", "c#": "csharp", rb: "ruby", hs: "haskell", kt: "kotlin", yml: "yaml", golang: "go", xml: "html", svg: "html", patch: "diff" };
// the language a fence or another app calls so, or ""
export function languageOf(name) { const n = String(name ?? "").trim().split(/[\s,{]/)[0].toLowerCase(), k = Object.hasOwn(ALSO, n) ? ALSO[n] : n; return Object.hasOwn(LANGUAGES, k) ? k : ""; }

const MOST = 50_000; // longer than this it is not coloured: typing goes on at once
// what is coloured in a text: [from, to, kind], kind "comment", "string", "number", "word", "added" or "gone"
export function parts(text, language) {
  const l = Object.hasOwn(LANGUAGES, language ?? "") ? LANGUAGES[language] : null, out = [];
  if (!l || text.length > MOST) return out;
  if (language === "diff") {
    let at = 0;
    for (const line of text.split("\n")) { if (/^[+-]/.test(line)) out.push([at, at + line.length, line[0] === "+" ? "added" : "gone"]); at += line.length + 1; }
    return out;
  }
  const until = (what, from) => { const i = text.indexOf(what, from); return i < 0 ? text.length : i + what.length; };
  const WORD = /[A-Za-z_$][\w$-]*|\d[\w.]*/y;
  for (let i = 0; i < text.length;) {
    const block = l.block?.find(([a]) => text.startsWith(a, i));
    if (block) { const to = until(block[1], i + block[0].length); out.push([i, to, "comment"]); i = to; continue; }
    // (a # inside a word or an address begins none)
    if (l.line?.some((a) => text.startsWith(a, i) && (a !== "#" || !i || /\s/.test(text[i - 1])))) { const n = text.indexOf("\n", i), to = n < 0 ? text.length : n; out.push([i, to, "comment"]); i = to; continue; }
    const long = l.long?.find((q) => text.startsWith(q, i));
    if (long) { const to = until(long, i + long.length); out.push([i, to, "string"]); i = to; continue; }
    if (l.quotes?.includes(text[i])) {
      let to = i + 1;
      while (to < text.length && text[to] !== text[i] && text[to] !== "\n") to += text[to] === "\\" ? 2 : 1;
      to = Math.min(text.length, text[to] === text[i] ? to + 1 : to);
      out.push([i, to, "string"]);
      i = to;
      continue;
    }
    if (l.tags && text[i] === "<") { const m = /^<\/?[A-Za-z][\w:-]*/.exec(text.slice(i, i + 80)); if (m) { out.push([i, i + m[0].length, "word"]); i += m[0].length; continue; } }
    WORD.lastIndex = i;
    const m = WORD.exec(text);
    if (!m) { i++; continue; }
    // (a hyphen joins words in CSS alone)
    const w = language === "css" ? m[0] : m[0].split("-")[0];
    if (/^\d/.test(w)) out.push([i, i + w.length, "number"]);
    else if (l.words?.has(l.loose ? w.toLowerCase() : w)) out.push([i, i + w.length, "word"]);
    i += w.length;
  }
  return out;
}

// the place `n` letters into an element's text
export function place(nodes, n) {
  for (const x of nodes) { if (n <= x.length) return [x, n]; n -= x.length; }
  const x = nodes.at(-1);
  return [x, x.length];
}
const KINDS = ["comment", "string", "number", "word", "added", "gone"];
const laid = new WeakMap(); // the ranges over each text
// `text`: the element with the code; again whenever that changes
export function colour(text, language) {
  const all = globalThis.CSS?.highlights;
  if (!all || typeof Highlight !== "function") return;
  for (const [k, r] of laid.get(text) ?? []) all.get(k)?.delete(r);
  // (those of lines that are gone go with them)
  for (const k of KINDS) for (const r of all.get(`code-${k}`) ?? []) if (!r.startContainer.isConnected) all.get(`code-${k}`).delete(r);
  const nodes = [], walk = document.createTreeWalker(text, NodeFilter.SHOW_TEXT);
  while (walk.nextNode()) nodes.push(walk.currentNode);
  const made = [];
  if (nodes.length) for (const [a, b, kind] of parts(nodes.map((n) => n.data).join(""), language)) {
    const r = document.createRange(), k = `code-${kind}`;
    r.setStart(...place(nodes, a));
    r.setEnd(...place(nodes, b));
    if (!all.has(k)) all.set(k, new Highlight());
    all.get(k).add(r);
    made.push([k, r]);
  }
  laid.set(text, made);
}
