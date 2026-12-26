// The kit's tooltip over a stand-in page: node --test tests/kit/tip.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import "./page.mjs";

const told = {};
document.addEventListener = window.addEventListener = (name, f) => { (told[name] ??= []).push(f); };
Object.assign(globalThis, { innerWidth: 800, innerHeight: 600 });
HTMLElement.prototype.getBoundingClientRect = () => ({ left: 10, top: 100, right: 60, bottom: 130, width: 50, height: 30, x: 10, y: 100 });
Object.defineProperty(HTMLElement.prototype, "style", { get() { return {}; } });
await import("../../app/web/kit/tip.js");
const { el } = await import("../../app/web/kit/dom.js");

test("a tooltip with nothing to say is none", () => {
  const b = el("span", {});
  document.body.append(b);
  b.matches = () => true;
  b.closest = (q) => (q.startsWith("[data-tip]") ? b : q.startsWith(".c-toasts") || q === ".c-dark" ? null : document.body);
  const said = (tip) => {
    b.dataset.tip = tip;
    for (const f of told.focusin) f({ target: b });
    const t = document.querySelector(".c-tip")?.textContent ?? null;
    for (const f of told.focusout) f({ target: b });
    return t;
  };
  assert.equal(said("This address takes no replies"), "This address takes no replies");
  assert.equal(said(""), null);
});

test("a tooltip goes when the page moves under it or the window changes size", () => {
  const b = el("span", {});
  document.body.append(b);
  b.dataset.tip = "Rotate";
  b.matches = () => true;
  b.closest = (q) => (q.startsWith("[data-tip]") ? b : q.startsWith(".c-toasts") || q === ".c-dark" ? null : document.body);
  for (const moved of ["scroll", "resize"]) {
    for (const f of told.focusin) f({ target: b });
    assert.equal(document.querySelector(".c-tip")?.textContent, "Rotate");
    for (const f of told[moved]) f({});
    assert.equal(document.querySelector(".c-tip"), null, moved);
  }
});
