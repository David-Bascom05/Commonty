// What a part of the kit is told to do when it is pressed is done: a handler
// is either an event the page or the part fires, or a property the part calls
// and names in its `handlers`, which el() then sets.
//   node --test tests/kit/handlers.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { settled } from "./page.mjs";

const { el } = await import("../../app/web/kit/dom.js");
await import("../../app/web/kit/row.js");

const web = fileURLToPath(new URL("../../app/web/", import.meta.url));
const files = readdirSync(web, { recursive: true }).map((f) => f.replace(/\\/g, "/"))
  .filter((f) => f.endsWith(".js") && !/(^|\/)vendor\//.test(f)).map((f) => [f, readFileSync(web + f, "utf8")]);

// the page's own events, those used here
const PAGE = new Set(["click", "dblclick", "change", "input", "submit", "load", "error", "focus", "blur", "focusin", "focusout", "keydown", "keyup",
  "paste", "scroll", "wheel", "toggle", "contextmenu", "drop", "dragstart", "dragend", "dragover", "dragenter", "dragleave",
  "pointerdown", "pointermove", "pointerup", "pointercancel", "pointerenter", "pointerleave", "mousedown", "mouseenter", "mouseleave"].map((e) => `on${e}`));

// the parts: what each fires, what it names, and what it calls on itself
const parts = new Map();
for (const [f, text] of files) {
  for (const [, tag] of text.matchAll(/customElements\.define\("([\w-]+)"/g)) {
    parts.set(tag, {
      file: f,
      fires: new Set([...text.matchAll(/new CustomEvent\("([\w-]+)"/g)].map((m) => `on${m[1]}`).concat(/\blink\(/.test(text) ? ["ongo"] : [])),
      names: new Set([...(/static handlers = \[([^\]]*)\]/.exec(text)?.[1] ?? "").matchAll(/"(\w+)"/g)].map((m) => m[1])),
      calls: new Set([...text.matchAll(/\bthis\.(on[a-z]\w*)/g)].map((m) => m[1])),
    });
  }
}

// the names given in the object that begins at `at`: its own, not those in
// what it holds
function given(text, at) {
  const names = [];
  let depth = 0, name = true;
  for (let i = at; i < text.length; i++) {
    const c = text[i];
    if (c === "/" && text[i + 1] === "/") { i = text.indexOf("\n", i); continue; }
    if (c === '"' || c === "'" || c === "`") { i = after(text, i); name = false; continue; }
    if ("{[(".includes(c)) { depth++; continue; }
    if ("}])".includes(c)) { if (--depth === 0) return names; continue; }
    if (depth !== 1) continue;
    if (c === ",") { name = true; continue; }
    const word = name && /^\w+/.exec(text.slice(i, i + 40));
    if (word) { names.push(word[0]); i += word[0].length - 1; name = false; }
  }
  throw new Error("an object without an end");
}
// the end of the words that begin at `i`; a template's ${...} may hold more
function after(text, i) {
  const quote = text[i];
  for (i++; text[i] !== quote; i++) {
    if (text[i] === "\\") i++;
    else if (quote === "`" && text.startsWith("${", i)) {
      for (let depth = 0; ; i++) {
        if ("\"'`".includes(text[i])) i = after(text, i);
        else if (text[i] === "{") depth++;
        else if (text[i] === "}" && --depth === 0) break;
      }
    }
  }
  return i;
}

// the handlers in `text` that nothing would ever call
function lost(text) {
  const out = [];
  for (const m of text.matchAll(/\bel\("(c-[\w-]+)",\s*(?=\{)/g)) {
    const part = parts.get(m[1]);
    for (const n of given(text, m.index + m[0].length)) {
      if (/^on[a-z]/.test(n) && n !== "one" && !PAGE.has(n) && !part?.fires.has(n) && !part?.names.has(n)) out.push(`${m[1]} ${n}`);
    }
  }
  // set as a property, only the page's own and those a part calls are heard
  const called = new Set([...parts.values()].flatMap((p) => [...p.names]));
  // (and a worker's messages, by the browser); "one" is a word of its own
  const worker = /\bnew Worker\(/.test(text);
  for (const [, of, n] of text.matchAll(/([\w)\]]+)\.(on[a-z]\w*) = /g)) {
    if (n === "one" || (n === "onmessage" && (worker || of === "self"))) continue;
    if (!PAGE.has(n) && !called.has(n)) out.push(`.${n} =`);
  }
  return out;
}

test("a part names every handler it calls, and one it names is not an event", () => {
  assert.ok(parts.size > 20);
  for (const [tag, p] of parts) {
    assert.deepEqual([...p.calls].filter((n) => !p.names.has(n)), [], `${tag} (${p.file}) calls these: add them to its static handlers`);
    assert.deepEqual([...p.names].filter((n) => PAGE.has(n) || p.fires.has(n)), [], `${tag} (${p.file}): an event, not a handler`);
  }
});

test("a lost handler is found, wherever it is given", () => {
  assert.deepEqual(lost('el("c-row", { title: `${a ? "}" : f({ b })}`, onaction: () => el("c-button", { onclick }), onpress })'), ["c-row onpress"]);
  assert.deepEqual(lost('el("c-button", { label: "a, onaction: b", onaction: go })'), ["c-button onaction"]);
  assert.deepEqual(lost('el("c-table", { rows, onpick: go }); t.onpick = go; r.onaction = go; b.onclick = go;'), [".onpick ="]);
  assert.deepEqual(lost("n.one = true; t.onone = go; t.onmessage = go;"), [".onone =", ".onmessage ="]);
  assert.deepEqual(lost('const w = new Worker("read.js"); w.onmessage = go; w.onpick = go;'), [".onpick ="]);
  assert.deepEqual(lost("self.onmessage = go;"), []);
});

test("every handler a screen gives a part is one it calls or fires", () => {
  assert.deepEqual(files.flatMap(([f, text]) => lost(text).map((n) => `${f}: ${n}`)), []);
});

test("a row's actions given to el() are done, once each", async () => {
  const done = [];
  const row = el("c-row", { title: "One", action: "Open", action2: "Copy", onaction: () => done.push("open"), onaction2: () => done.push("copy") });
  document.body.append(row);
  for (const word of ["Open", "Copy"]) {
    [...row.querySelectorAll("button")].find((b) => b.textContent === word).click();
    await settled();
  }
  assert.deepEqual(done, ["open", "copy"]);
});
