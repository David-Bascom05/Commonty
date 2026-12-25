// The kit's popup over a stand-in page: node --test tests/kit/popup.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import "./page.mjs";

const { popup } = await import("../../app/web/shared/kit/popup.js");
const { el } = await import("../../app/web/shared/kit/dom.js");
document.getElementById = () => null;
document.removeEventListener = () => { /* none was told of */ };

test("the page is told it closed before the focus goes back into it", () => {
  // as a page made inert under its popup: nothing in it takes the focus
  let inert = false;
  const opener = el("button", {}), focus = opener.focus;
  opener.focus = function () { if (!inert) focus.call(this); };
  document.body.append(opener);
  opener.focus();
  const p = popup({ title: "Film", body: el("input", {}), onclose: () => { inert = false; } });
  inert = true;
  assert.equal(document.activeElement.tagName, "input");
  p.close();
  assert.equal(document.activeElement, opener);
});

test("where its opener put the focus, it stays", () => {
  const opener = el("button", {}), next = el("button", {});
  document.body.append(opener, next);
  opener.focus();
  popup({ title: "Film", body: el("input", {}), onclose: () => next.focus() }).close();
  assert.equal(document.activeElement, next);
});
