// c-button: other words on it are the same button, so whoever pressed it from
// the keyboard is still there
//   node --test tests/kit/button.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import "./page.mjs";

const { el } = await import("../../app/web/kit/dom.js");
await import("../../app/web/kit/button.js");
await import("../../app/web/kit/iconbutton.js");

test("a new label keeps the button and its focus", () => {
  const b = el("c-button", { label: "Mark read", icon: "read" });
  document.body.append(b);
  b.button.focus();
  const was = b.button;
  b.label = "Mark unread";
  assert.equal(b.textContent, "Mark unread");
  assert.equal(b.label, "Mark unread");
  assert.equal(document.activeElement, was);
  assert.ok(b.querySelector(".icon"));
  // set before it is on the page, and after it was built anew
  const c = el("c-button", { label: "One" });
  c.label = "Two";
  document.body.append(c);
  assert.equal(c.textContent, "Two");
  c.busy = true;
  c.label = "Three";
  assert.equal(c.textContent, "Three");
  c.busy = false;
  assert.equal(c.textContent, "Three");
});

test("a button with a menu says so, before it is on the page and after, on the same button", () => {
  const b = el("c-button", { label: "Move" });
  b.popup = "menu"; b.expanded = false;
  document.body.append(b);
  const was = b.button;
  assert.equal(was.ariaHasPopup, "menu");
  assert.equal(was.ariaExpanded, "false");
  b.expanded = true;
  assert.equal(b.button, was);
  assert.equal(was.ariaExpanded, "true");
  assert.equal(el("c-button", { label: "x" }).button?.ariaExpanded ?? null, null);
});

test("a button says whether what it shows is open", () => {
  const b = el("c-iconbutton", { icon: "menu", label: "Folders", expanded: false });
  document.body.append(b);
  assert.equal(b.button.ariaExpanded, "false");
  b.expanded = true;
  assert.equal(b.button.ariaExpanded, "true");
  assert.equal(el("c-iconbutton", { label: "x" }).button?.ariaExpanded ?? null, null);
});
