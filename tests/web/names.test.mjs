// Every name a script of the window uses is one it declares or brings in, or
// one of the browser's: anything else is an error only once that line runs.
//   node --test tests/web/names.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { spawnSync } from "node:child_process";
import { readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { fileURLToPath } from "node:url";
import vm from "node:vm";

// Node's own JavaScript reader, which only a Node started with this flag gives
const READER = "internal/deps/acorn/acorn/dist/acorn";
const FLAG = "--expose-internals";

// what the browser gives the scripts; a script that begins to use another of the browser's names adds it here
const BROWSER = new Set(`AbortController AbortSignal Blob BroadcastChannel CSS CSSStyleSheet ClipboardEvent ClipboardItem CustomEvent DOMException DOMMatrix DOMParser
  DataTransfer DecompressionStream CompressionStream Event EventTarget File FileReader FontFace FormData HTMLElement HTMLInputElement HTMLSelectElement HTMLTextAreaElement
  Headers Highlight Image ImageData IntersectionObserver KeyboardEvent MediaSource MessageChannel MouseEvent MutationObserver Node NodeFilter Notification OffscreenCanvas
  Path2D PerformanceObserver PointerEvent Range ReadableStream Request ResizeObserver Response SVGTextContentElement TextDecoder TextEncoder TransformStream URL URLSearchParams
  WebSocket Worker WritableStream XMLSerializer addEventListener atob btoa caches cancelAnimationFrame clearInterval clearTimeout console createImageBitmap crypto customElements
  devicePixelRatio dispatchEvent document fetch getComputedStyle getSelection history indexedDB innerHeight innerWidth localStorage location matchMedia navigator performance
  postMessage print queueMicrotask removeEventListener requestAnimationFrame requestIdleCallback screen scrollBy scrollTo self sessionStorage setInterval setTimeout
  structuredClone visualViewport window`.split(/\s+/));

// the names in `source` that no scope around them declares, as "name:line"
function undeclared(acorn, source) {
  const tree = acorn.parse(source, { ecmaVersion: "latest", sourceType: "module", locations: true, allowHashBang: true });
  const used = [];
  const scope = (up, whole) => ({ up, whole, names: new Set() });
  const outer = (s) => { while (!s.whole) s = s.up; return s; };
  const declare = (p, s) => {
    if (!p) return;
    if (p.type === "Identifier") s.names.add(p.name);
    else if (p.type === "ObjectPattern") for (const q of p.properties) declare(q.value ?? q.argument, s);
    else if (p.type === "ArrayPattern") for (const q of p.elements) declare(q, s);
    else declare(p.left ?? p.argument, s);
  };
  const inside = (n, s) => {
    for (const [key, v] of Object.entries(n)) {
      if (key === "loc") continue;
      for (const x of Array.isArray(v) ? v : [v]) if (typeof x?.type === "string") walk(x, s, n, key);
    }
  };
  const walk = (n, s, parent, key) => {
    switch (n.type) {
      case "Identifier": {
        const named = !parent.computed && (parent.type === "MemberExpression" && key === "property" || ["Property", "MethodDefinition", "PropertyDefinition"].includes(parent.type) && key === "key");
        if (!named && !["LabeledStatement", "BreakStatement", "ContinueStatement", "MetaProperty"].includes(parent.type)) used.push([n.name, n.loc.start.line, s]);
        return;
      }
      case "ImportDeclaration": for (const x of n.specifiers) s.names.add(x.local.name); return;
      case "ExportAllDeclaration": return;
      case "ExportNamedDeclaration": if (n.source) return; if (!n.declaration) { for (const x of n.specifiers) walk(x.local, s, n, "local"); return; } break;
      case "FunctionDeclaration": case "FunctionExpression": case "ArrowFunctionExpression": {
        if (n.type === "FunctionDeclaration" && n.id) s.names.add(n.id.name);
        const own = scope(s, true);
        if (n.type !== "ArrowFunctionExpression") own.names.add("arguments");
        if (n.type === "FunctionExpression" && n.id) own.names.add(n.id.name);
        for (const p of n.params) { declare(p, own); walk(p, own, n, "params"); }
        walk(n.body, own, n, "body");
        return;
      }
      case "ClassDeclaration": case "ClassExpression": {
        if (n.type === "ClassDeclaration" && n.id) s.names.add(n.id.name);
        const own = scope(s, false);
        if (n.id) own.names.add(n.id.name);
        inside({ ...n, id: null }, own);
        return;
      }
      case "VariableDeclaration": for (const d of n.declarations) declare(d.id, n.kind === "var" ? outer(s) : s); break;
      case "BlockStatement": case "StaticBlock": case "ForStatement": case "ForInStatement": case "ForOfStatement": case "SwitchStatement": s = scope(s, n.type === "StaticBlock"); break;
      case "CatchClause": s = scope(s, false); declare(n.param, s); break;
    }
    inside(n, s);
  };
  walk(tree, scope(null, true), {}, "");
  const known = (name, s) => { for (; s; s = s.up) if (s.names.has(name)) return true; return false; };
  return used.filter(([name, , s]) => !known(name, s)).map(([name, line]) => `${name}:${line}`);
}

if (!process.execArgv.includes(FLAG)) {
  test("the names in the window's scripts are declared", () => {
    const { NODE_TEST_CONTEXT, ...env } = process.env;
    const run = spawnSync(process.execPath, [FLAG, "--test-reporter=tap", fileURLToPath(import.meta.url)], { encoding: "utf8", env });
    assert.equal(run.status, 0, run.stdout + run.stderr);
    assert.match(run.stdout, /^# pass 2$/m, run.stdout);
  });
} else {
  const acorn = createRequire(import.meta.url)(READER);

  test("a name declared nowhere, or only out of reach, is found", () => {
    const found = (source) => undeclared(acorn, source).join(" ");
    assert.equal(found("import { a } from './a.js';\nconst f = async () => { await a(); await draw(); };\nf();"), "draw:2");
    assert.equal(found("function a() { let typed = 1; return typed; }\nfunction b() { return typed; }"), "typed:2");
    assert.equal(found("for (const x of []) x;\nx;"), "x:2");
    assert.equal(found("try { a.b(); } catch (e) { e; }\ne;"), "a:1 e:2");
    assert.equal(found("const o = { a, b: 1, [c]: 2 }; o.d; o[e];"), "a:1 c:1 e:1");
    assert.equal(found(`export * from "./a.js"; export { q } from "./b.js"; import * as n from "./c.js";
      later(); function later({ a, b: [c = a, ...d] } = {}, ...rest) { var v; { var w; } return [a, c, d, rest, v, w, arguments, n]; }
      class K extends n.L { #p = 1; static s = K; m() { return this.#p; } static { var z = 1; z; } }
      const g = function me() { return me; }, { u: { t } } = g; here: for (;;) { break here; }
      switch (t) { case 1: let y; y; } new K(import.meta.url);`), "");
  });

  test("every name is declared, brought in or the browser's", () => {
    const web = new URL("../../app/web/", import.meta.url);
    const language = new Set(vm.runInNewContext("Object.getOwnPropertyNames(globalThis)"));
    const files = readdirSync(web, { recursive: true }).filter((f) => f.endsWith(".js")).sort();
    assert.ok(files.length > 100, `${files.length} scripts under app/web`);
    const wrong = files.flatMap((f) => undeclared(acorn, readFileSync(new URL(f, web), "utf8")).filter((x) => { const name = x.split(":")[0]; return !language.has(name) && !BROWSER.has(name); }).map((x) => { const [name, line] = x.split(":"); return `app/web/${f}:${line} ${name}`; }));
    assert.deepEqual(wrong, [], "used here and declared nowhere: declare it, or add a name of the browser's to BROWSER");
  });
}
