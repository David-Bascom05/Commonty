// The sealed box Monty's own scenes run in (app/web/monty/box): that what is
// written in it does what JavaScript would, and all the ways out of it that
// are known are none. docs/design/monty.md, Mania mode.
//   node --test tests/web/monty_box.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { Bad, read } from "../../app/web/monty/box/read.js";
import { Box, Given, LIMITS, Native, Over, dice } from "../../app/web/monty/box/run.js";
import { MOST } from "../../app/web/monty/box/pen.js";
import { Flashes, POSE, Scene, posed, tried } from "../../app/web/monty/box/scene.js";

const run = (code, given) => { const b = new Box(read(code), given); b.start(); return b; };
const gives = (code, given) => run(`const got = ${code};`, given).value("got");
const plain = (v) => (v instanceof Map ? Object.fromEntries([...v].map(([k, x]) => [k, plain(x)])) : Array.isArray(v) ? v.map(plain) : v);

// a canvas that writes down what is asked of it
function sheets() {
  const said = [];
  const canvas = (width, height) => {
    const ctx = new Proxy({}, {
      get: (o, k) => (k in o ? o[k] : String(k).startsWith("create") ? (...a) => { said.push([k, ...a]); return { addColorStop: (...c) => said.push(["addColorStop", ...c]) }; } : (...a) => { said.push([k, ...a]); }),
      set: (o, k, v) => { o[k] = v; said.push([`${k}=`, v]); return true; },
    });
    return { getContext: () => ctx, width, height };
  };
  return { said, canvas };
}
const scene = (code, more = {}) => { const { said, canvas } = sheets(), s = new Scene({ code, seed: 3, season: "winter", hour: 22, scale: 2, canvas, ...more }); said.length = 0; return { s, said }; };
const draws = (body) => { const it = scene(`function frame(t) { ${body} }`); it.s.frame(0); return it; };

test("it does what JavaScript does", () => {
  for (const code of [
    "1 + 2 * 3 - 4 / 2 % 3", "2 ** 3 ** 2", "-7 % 3", "7 & 3 | 8 ^ 1", "1 << 4 >> 2 >>> 1", "~5", "0xff + 1e3 + .5", "'a' + 1 + 2", "1 + 2 + 'a'", "'3' * '4'", "`${1 + 1} and ${`in ${'side'}`}`",
    "[1, 2, 3].map((x) => x * 2)", "[3, 1, 2].sort((a, b) => a - b)", "[10, 9, 1].sort()", "[1, 2, 3, 4].filter((x) => x % 2).concat([9], 8)", "[1, 2, 3].reduce((a, b) => a + b, 10)", "[1, [2, 3]].flat()",
    "[1, 2, 3, 4, 5].slice(-3, -1)", "[...'abc', ...[1, 2]]", "Array.from({ length: 4 }, (_, i) => i * i)", "[5, 6].includes(6) && ![5].includes(6)", "[1, 2, 3].join('-')", "[1, 2, 3].indexOf(2)", "[0, 0].fill(7)", "'abc'.slice(1)", "'a,b'.split(',')",
    "(255).toString(16).padStart(4, '0')", "(1.005).toFixed(1)", "null ?? 4", "0 || 5", "0 ?? 5", "1 && 0", "undefined?.x", "({ a: { b: 2 } }).a?.b", "({ a: 1, ...{ b: 2 }, ['c' + 1]: 3, 'd e': 4 })", "typeof 1 + typeof 'a' + typeof undefined + typeof (() => 1)",
    "1 == '1'", "null == undefined", "null == 0", "1 === '1'", "'b' > 'a'", "'10' < 9", "3 > 2 ? 'yes' : 'no'", "((a, b = a * 2, ...c) => [a, b, c])(1, undefined, 3, 4)", "(({ x, y: { z = 5 } }) => x + z)({ x: 1, y: {} })",
    "Math.max(1, 5, 3) + Math.hypot(3, 4) + Math.round(2.5) + Math.sign(-3)", "Math.min(...[4, 2, 8])", "Object.keys({ a: 1, b: 2 })", "Object.entries({ a: 1 })", "parseInt('12px') + parseFloat('1.5em')", "(1, 2, 3)", "'\\u0041\\x42\\n'", "[1, 2, 3].at(-1)", "'ab'.repeat(3)", "!0",
    "(() => { let s = 0; for (let i = 0; i < 10; i++) { if (i === 3) continue; if (i > 6) break; s += i; } return s; })()",
    "(() => { const f = []; for (let i = 0; i < 3; i++) f.push(() => i); return f.map((g) => g()); })()",
    "(() => { let [a, b, ...c] = [1, 2, 3, 4]; [a, b] = [b, a]; return [a, b, c]; })()",
    "(() => { let n = 0; do { n++; } while (n < 5); while (true) { if (n-- < 2) break; } return n; })()",
    "(() => { let s = ''; for (const [k, v] of Object.entries({ a: 1, b: 2 })) s += k + v; return s; })()",
    "(() => { switch (3) { case 1: return 'a'; case 3: { const x = 'b'; if (x) break; } default: return 'c'; } return 'd'; })()",
    "(() => { const o = { n: 1, up() { return 5; } }; o.n += 2; o.n++; o.m ??= 9; o['n'] *= 2; return [o.n, o.m, o.up(), --o.n]; })()",
    "(() => { function odd(n) { return n === 0 ? false : even(n - 1); } function even(n) { return n === 0 ? true : odd(n - 1); } return odd(9); })()",
    "(() => { const a = [1, 2, 3, 4]; const b = a.splice(1, 2, 'x'); a.unshift(0); a.length = 3; return [a, b, a.shift(), a.pop()]; })()",
    "(() => { let a = 1\n let b = 2\n return a\n + b })()", "(() => { if (0) return 1; else if (1) return 2; else return 3 })()",
  ]) assert.deepEqual(plain(gives(code)), new Function(`return ${code}`)(), code);
});

test("what it writes wrong is told with its line", () => {
  for (const [code, why] of [["let a = 1;\nlet b = ;", /^line 2: ";" is not expected/], ["\n\nclass A {}", /^line 3: there is no "class" here/], ["const a = 1;\na = 2;", /^line 2: a stays as it is/], ["let x = 1;\nif (x) {\n  y();\n}", /^line 3: y is not there/],
    ["const s = 'open", /does not end/], ["new Array(3)", /no "new"/], ["let a = null;\na.b", /^line 2: nothing there to read b of/], ["[1].nothing()", /no nothing/], ["let 1a = 2", /no number/], ["(() => { ", /missing/], ["3 = 4", /given a value/]]) {
    assert.throws(() => run(code), (e) => e instanceof Bad && why.test(e.message) || assert.fail(`${code}: ${e.message}`));
  }
});

// everything a program can have in its hands, however deep
function hands(v, seen = new Set()) {
  if (v === null || ["number", "string", "boolean", "undefined"].includes(typeof v) || seen.has(v)) return;
  seen.add(v);
  if (v instanceof Given || v instanceof Native) return;
  const of = Object.getPrototypeOf(v);
  if (of === Array.prototype) v.forEach((x) => hands(x, seen));
  else if (of === Map.prototype) v.forEach((x, k) => { assert.equal(typeof k, "string"); hands(x, seen); });
  else assert.equal(of?.constructor?.name, "Fn", `the browser's own ${typeof v}`);
}
const has = (b) => { for (let s = b.own; s; s = s.up) for (const { v } of s.names.values()) hands(v); };

const WAYS_OUT = ["constructor", "__proto__", "prototype", "valueOf", "toString", "hasOwnProperty", "__defineGetter__", "__lookupGetter__", "act", "ctx", "canvas", "call", "apply", "bind", "at", "scope", "of", "world", "own", "real", "caller", "arguments", "names"];
test("no name of any thing leads out", () => {
  const { s } = scene("function frame() {}"), given = { front: s.pens[0], me: new Map([["a", 1]]), face: new Native(() => 1) };
  for (const thing of ["[]", "[1]", "''", "'abc'", "({})", "(1)", "true", "(() => 1)", "Math", "Math.sin", "Array", "Array.from", "Object", "front", "me", "face", "front.createLinearGradient(0, 0, 1, 1)"]) {
    for (const way of WAYS_OUT) for (const code of [`${thing}.${way}`, `${thing}[${JSON.stringify(way)}]`, `${thing}['${way.slice(0, 2)}' + '${way.slice(2)}']`]) assert.equal(gives(`(${code})`, given), undefined, code);
    for (const way of WAYS_OUT) {
      if (/^(?:toString|at|valueOf)$/.test(way)) continue;
      assert.throws(() => gives(`${thing}.${way}("return globalThis")`, given), Bad, `${thing}.${way}()`);
      try { const b = run(`const t = ${thing}; t.${way} = { a: 1 }; const got = [t, ({}).${way}, [].${way}];`, given); has(b); assert.deepEqual(b.value("got").slice(1), [undefined, undefined]); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
    }
  }
  for (const name of ["globalThis", "self", "window", "eval", "Function", "fetch", "postMessage", "importScripts", "XMLHttpRequest", "WebSocket", "Reflect", "Proxy", "Symbol", "Promise", "setTimeout", "document", "indexedDB", "navigator", "location", "close", "arguments", "Map", "console", "Date"]) {
    assert.throws(() => gives(name), /is not there/, name);
    assert.equal(gives(`Object[${JSON.stringify(name)}]`), undefined);
  }
  for (const code of ["import('x')", "import x from 'y'", "this", "new Map()", "async () => 1", "a => await a", "super.x", "try { } catch { }", "delete me.a", "/a+/", "a: 1", "label: for (;;) {}", "#x", "@a", "x`a`", "class { }", "function* g() {}", "with (me) {}", "debugger", "({ get a() { return 1; } })", "\\u0061 = 1", "<!-- a"]) assert.throws(() => { run(code, given); }, Bad, code);
  assert.equal({}.a, undefined);
});

test("a name of the browser's own in a record is a name like any other", () => {
  assert.deepEqual(plain(gives("(() => { const o = {}; o.__proto__ = { a: 1 }; o.constructor = 5; const p = { ...o }; return [o.a, p.constructor, Object.keys(o)]; })()")), [undefined, 5, ["__proto__", "constructor"]]);
  assert.deepEqual(plain(gives("(({ constructor: c = 'none', __proto__: p = 'none' }) => [c, p])({})")), ["none", "none"]);
});

test("whatever takes for ever, or everything, is ended soon", () => {
  const all = {
    "a loop": "while (true) {}", "a loop of nothing": "for (;;);", "do": "do {} while (1)", "itself": "const f = () => f(); f();", "each other": "function a() { b(); } function b() { a(); } a();", "itself, by a list": "const f = (n) => [1].map(() => f(n)); f(1);",
    "a list that grows": "const l = [1]; while (true) l.push(1);", "a list doubled": "let l = [1]; while (true) l = l.concat(l);", "a list spread": "let l = [1]; while (true) l = [...l, ...l];", "a list as it is walked": "const l = [1]; for (const x of l) l.push(x);",
    "a text doubled": "let s = 'aa'; while (true) s += s;", "a text within": "let s = 'aa'; while (true) s = `${s}${s}`;", "repeat": "'a'.repeat(1e9)", "padStart": "let s = ''; while (true) s = 'a'.padStart(1e9) + s;", "join": "const l = Array.from({ length: 9999 }, () => 'aaaaaaaaaa'); l.join('aaaaaaaa');",
    "a great list": "Array.from({ length: 1e9 })", "a length set": "const l = []; l[1e9] = 1;", "records": "let o = {}; while (true) o = { o };", "names": "const o = {}; let i = 0; while (true) o['a' + i++] = 1;", "lists kept": "const k = []; while (true) k.push(Array.from({ length: 9000 }));",
    "sorting": "const l = Array.from({ length: 9000 }, () => Math.random()); while (true) l.sort((a, b) => a - b);", "looking": "const s = 'a'.repeat(2000); while (true) s.indexOf('a'.repeat(999) + 'b');", "functions kept": "const k = []; while (true) k.push(() => k);", "entries": "const o = {}; for (let i = 0; i < 5000; i++) o[i] = i; while (true) Object.entries(o);",
    "calling back": "const f = (l) => l.map(() => f(l)); f([1, 2, 3, 4, 5, 6, 7, 8]);", "spread calls": "const l = Array.from({ length: 9999 }, () => 1); while (true) Math.max(...l, ...l);", "shifting": "const l = Array.from({ length: 9999 }); while (true) { l.unshift(l.shift()); }",
  };
  for (const [name, code] of Object.entries(all)) {
    const from = performance.now();
    assert.throws(() => run(code), (e) => e instanceof Over || assert.fail(`${name}: ${e.stack}`));
    assert.ok(performance.now() - from < 1500, `${name} took ${Math.round(performance.now() - from)} ms`);
  }
  const b = run("function frame() { let n = 0; for (let i = 0; i < 9000; i++) n += i; return n; }");
  for (let i = 0; i < 20; i++) b.go("frame", []); // each has its own steps
  // but what is kept is counted over all of them
  const k = run("const all = []; function frame() { all.push(Array.from({ length: 9000 })); }");
  assert.throws(() => { for (let i = 0; i < 2000; i++) k.go("frame", []); }, Over);
});

test("a text made to take its reader over", () => {
  const n = 5000;
  for (const code of ["(".repeat(n), "[".repeat(n), "{".repeat(n), "!".repeat(n) + "1", "-".repeat(n), "a.".repeat(n / 2), "a" + "+a".repeat(n), "a" + "(1)".repeat(n / 2), "`${".repeat(n / 3), "a?b:".repeat(n / 2), "x=>".repeat(n / 3), "if(1)".repeat(n / 3), "/*".repeat(n), "a,".repeat(n), "(a,".repeat(n / 2), "let [".repeat(1) + "[".repeat(n), "'" + "\\".repeat(n), "a=".repeat(n / 2), "typeof ".repeat(n / 2), " ".repeat(20_000), "a**".repeat(n / 3), "((a)=>".repeat(n / 6)]) {
    const from = performance.now();
    assert.throws(() => run(code), Bad, code.slice(0, 12));
    assert.ok(performance.now() - from < 1000, `${code.slice(0, 12)} took ${Math.round(performance.now() - from)} ms`);
  }
  assert.throws(() => read(undefined), Bad);
});

test("programs put together at random never leave the box", () => {
  const roll = dice(11), one = (l) => l[Math.floor(roll() * l.length)];
  const bits = ["a", "b", "me", "front", "face", "Math", "Object", "Array", "1", "0", "'x'", "''", "[", "]", "{", "}", "(", ")", "=>", "=", "+", "-", ".", ".", ",", ";", "?.", "...", "`${a}`", "let ", "const ", "if", "for", "of ", "while", "return ", "function ", "constructor", "__proto__", "push", "map", "keys", "from", "length", "fill", "call", "?", ":", "&&", "==", "true", "null", "switch", "case ", "++", "\n"];
  let ran = 0;
  for (let i = 0; i < 30_000; i++) {
    const { s } = i % 500 ? { s: null } : scene("function frame() {}");
    const code = i % 3 ? `let a = [1, { b: 2 }], b = (x) => x; ${Array.from({ length: 2 + Math.floor(roll() * 5) }, () => `a = ${one(["a", "b", "me", "Math", "Object", "[a, b]", "{ a, b }", "'x'"])}${one([".", "?."])}${one(["constructor", "__proto__", "push(b)", "map(b)", "keys", "sort(b)", "length", "from(a)", "a", "at(0)", "concat(a)", "act", "slice(1)"])};`).join(one(["", "\n", " if (a) "]))}` : Array.from({ length: 3 + Math.floor(roll() * 14) }, () => one(bits)).join(one(["", " "]));
    let b = null;
    try { b = new Box(read(code), { me: new Map([["a", 1]]), face: new Native(() => 1), front: s?.pens[0] }); b.start(); ran++; } catch (e) { assert.ok(e instanceof Bad, `${code}\n${e.stack}`); }
    if (b) has(b);
  }
  assert.ok(ran > 300, `${ran} ran`);
});

test("a pen takes numbers, colours of its own list, and nothing else", () => {
  const { said } = draws("front.fillStyle = 'url(https://example.com/x.png)'; front.fillStyle = 'image(a)'; front.fillStyle = 'var(--x)'; front.fillStyle = 'red;x:y'; front.fillStyle = {}; front.fillStyle = [1]; front.shadowColor = front.createLinearGradient(0, 0, 1, 1); front.globalCompositeOperation = 'copy'; front.lineWidth = NaN; front.moveTo(NaN, 1); front.lineTo(Infinity, 2); front.lineTo(1e9, 2); front.arc(0, 0, -5, 0, 1); front.lineTo('x', {});");
  assert.deepEqual(said.map(([k]) => k).filter((k) => /Style|shadow|global|lineWidth|moveTo|lineTo|ellipse/.test(k)), []);
  const good = draws("for (const c of ['red', '#fff', '#a1b2c3d4', 'rgb(1, 2, 3)', 'rgba(1 2 3 / 50%)', 'hsl(120.5, 50%, 40%)', 'hsl(-20deg 50% 40%)']) front.fillStyle = c; front.lineWidth = 1e9; front.globalAlpha = 7;").said;
  assert.equal(good.filter(([k]) => k === "fillStyle=").length, 7);
  assert.deepEqual(good.filter(([k]) => /lineWidth|globalAlpha/.test(k)), [["lineWidth=", 200], ["globalAlpha=", 1]]);
  for (const way of ["drawImage(front, 0, 0)", "fillText('PIN?', 0, 0)", "strokeText('a', 0, 0)", "getImageData(0, 0, 9, 9)", "putImageData({}, 0, 0)", "createPattern(front, '')", "getContext('2d')", "toDataURL()", "transferToImageBitmap()", "reset()"]) assert.throws(() => draws(`front.${way}`), /a pen can't/, way);
  for (const way of ["filter = 'blur(9px)'", "font = '9px a'", "canvas = 1", "ctx = 1", "width = 1e9"]) assert.throws(() => draws(`front.${way}`), /a pen has no/, way);
});

test("a picture has its price, and the next one begins clean", () => {
  for (const [body, why] of [["for (let i = 0; i < 20000; i++) front.lineTo(i % 50, 1);", "points"], ["for (let i = 0; i < 2000; i++) front.fillRect(0, 0, 9, 9);", "drawn"], ["front.shadowBlur = 9; for (let i = 0; i < 101; i++) behind.fillRect(0, 0, 9, 9), front.fillRect(0, 0, 9, 9);", "drawn"], ["for (let i = 0; i < 300; i++) front.createLinearGradient(0, 0, 1, 1);", "gradients"],
    ["while (true) front.save();", "restore"], ["front.setLineDash([1, 1]); for (let i = 0; i < 30; i++) front.lineTo(i % 2 ? 999 : -999, 0); front.stroke();", "dashed"]]) assert.throws(() => draws(body), (e) => e instanceof Over && e.message.includes(why) || assert.fail(e.stack), body);
  assert.ok(MOST.inks >= 500);
  // too fine a dash is a whole line
  assert.deepEqual(draws("front.setLineDash([0.001, 0.001]);").said.filter(([k]) => k === "setLineDash"), [["setLineDash", []]]);
  // turned out of all size: nothing is drawn, until it is put back
  const far = draws("front.save(); for (let i = 0; i < 40; i++) front.scale(9, 9); front.fillRect(0, 0, 1, 1); front.restore(); front.fillRect(0, 0, 2, 2);").said;
  assert.deepEqual(far.filter(([k]) => k === "fillRect"), [["fillRect", 0, 0, 2, 2]]);
  assert.ok(far.filter(([k]) => k === "setTransform").every(([, ...m]) => m.every((v) => Math.abs(v) <= 40 * 3 + 1e4)));
  // left open, or left in the middle by a mistake: closed all the same
  for (const body of ["front.save(); front.save(); front.clip();", "front.save(); nothing();"]) {
    const { s, said } = scene(`function frame(t) { if (t < 1) { ${body} } }`);
    try { s.frame(0); } catch { /* the mistake */ }
    assert.equal(said.filter(([k]) => k === "save").length, said.filter(([k]) => k === "restore").length);
  }
});

const HAT = `const kind = "worn"; const name = "  Head\\nphones ";
function frame() { behind.onHead(); behind.lineWidth = 6; behind.beginPath(); behind.arc(0, -2, 27, Math.PI, 0); behind.stroke(); }`;
test("a scene has a reason, an end and a face, each within its own", () => {
  const { s } = scene("const seconds = 1e9; const reason = 'It snows'; function frame(t) { face({ look: 'happy', tilt: 1e9, y: -3, mouth: NaN }); }");
  assert.deepEqual(s.about, { kind: "scene", name: "", reason: "It snows", seconds: 12 });
  assert.deepEqual(s.frame(0), { ...posed(null), look: "happy", tilt: POSE.tilt[1], y: -3 });
  assert.equal(s.frame(12), null);
  assert.equal(scene("const seconds = -4; function frame() {}").s.about.seconds, 1.5);
  assert.equal(scene("const seconds = 'x'; function frame() {}").s.about.seconds, 6);
  assert.deepEqual(scene(HAT).s.about, { kind: "worn", name: "Head phones", reason: "", seconds: 0 });
  assert.throws(() => scene("const a = 1;"), /no function frame/);
  assert.throws(() => scene("face({ hands: 1 }); function frame() {}"), /no hands/);
  assert.throws(() => scene("face(1); function frame() {}"), Bad);
  assert.deepEqual(posed({ look: "constructor", x: "9", tilt: Infinity, wide: {} }), posed(null));
  // the page's numbers as given, and nothing else to know
  assert.deepEqual([...scene("let k; function frame() {}").s.box.world.names.get("me").v.keys()], ["size", "r", "head", "eyes", "mouth", "ears", "hands", "room", "season", "hour"]);
});

test("the same seed plays the same scene; what is worn goes with his head", () => {
  const code = "function frame(t) { front.fillRect(Math.random() * 9, t, 1, 1); }";
  const [a, b, c] = [3, 3, 4].map((seed) => { const it = scene(code, { seed }); it.s.frame(0.5); return JSON.stringify(it.said); });
  assert.equal(a, b);
  assert.notEqual(a, c);
  const { said } = draws("face({ x: 5, y: -2 }); front.onHead(); front.fillRect(0, 0, 1, 1);");
  assert.deepEqual(said.filter(([k]) => k === "setTransform").at(-1), ["setTransform", 2, 0, 0, 2, 2 * 115, 2 * 128]);
});

test("a thing is tried before it is kept: flashing and floating are refused, silly is not", () => {
  const all = (light, more = {}) => () => ({ light: Float32Array.from({ length: 20 }, () => light()), drawn: true, held: false, ...more });
  const silly = "const seconds = 3; function frame(t) { front.fillRect(t, 0, 5, 5); }";
  const flash = (every) => { let n = 0; return all(() => (Math.floor(n++ / 20 / every) % 2 ? 1 : 0)); };
  assert.equal(tried(scene(silly).s, all(() => 1)), "");
  assert.match(tried(scene(silly).s, flash(1)), /flashes/);
  assert.equal(tried(scene(silly).s, flash(8)), "", "once a second is no flashing");
  assert.match(tried(scene(HAT).s, all(() => 1)), /floats/);
  assert.equal(tried(scene(HAT).s, all(() => 1, { held: true })), "");
  assert.match(tried(scene("function frame() {}").s, all(() => 1, { drawn: false })), /nothing is drawn/);
  assert.equal(tried(scene("function frame(t) { face({ tilt: 5 }); }").s, all(() => 1, { drawn: false })), "", "his face alone is something");
  const f = new Flashes(); // a quarter of it is enough, less is not
  const part = (n) => { let most = false; for (let i = 0; i < 40; i++) most ||= f.seen(i / 15, Array.from({ length: 20 }, (_, k) => (k < n && i % 2 ? 0 : 1))); return most; };
  assert.equal(part(3), false);
  assert.equal(part(6), true);
});

test("the worker is made of the box alone", () => {
  const dir = new URL("../../app/web/monty/box/", import.meta.url), text = (f) => readFileSync(new URL(f, dir), "utf8").replace(/^\s*\/\/.*$/gm, "");
  assert.deepEqual(readdirSync(dir).sort(), ["box.js", "pen.js", "read.js", "run.js", "scene.js", "worker.js"]);
  for (const f of ["pen.js", "read.js", "run.js", "scene.js", "worker.js"]) {
    for (const [, from] of text(f).matchAll(/from "([^"]+)"/g)) assert.match(from, /^\.\/(?:pen|read|run|scene)\.js$/, `${f} takes ${from}`);
    for (const word of ["fetch", "eval", "new Function", "XMLHttpRequest", "WebSocket", "import(", "importScripts", "indexedDB", "document", "localStorage", "__TAURI", "invoke"]) assert.ok(!text(f).includes(word), `${f} has ${word}`);
  }
});
