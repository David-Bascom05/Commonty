// Which frames are a page's own (app/extension/ownframe.js)
import { test } from "node:test";
import assert from "node:assert/strict";
import "../../app/extension/ownframe.js";

const { ownFrame } = globalThis.commonty;

test("a frame is the page's own at the same address, or by https at a name under it", () => {
  for (const [frame, page] of [
    ["https://shop.example", "https://shop.example"],
    ["http://shop.example", "http://shop.example"],
    ["https://login.shop.example", "https://shop.example"],
    ["https://login.shop.example", "https://www.shop.example"],
    ["https://shop.example", "https://www.shop.example"],
    ["https://a.login.shop.example:8443", "https://shop.example:8443"],
  ]) assert.equal(ownFrame(frame, page), true, `${frame} in ${page}`);
});

test("and nowhere else", () => {
  for (const [frame, page] of [
    ["https://shop.example", "https://ana.shop.example"],
    ["https://login.shop.example", "https://ana.shop.example"],
    ["https://evilshop.example", "https://shop.example"],
    ["https://shop.example.evil.example", "https://shop.example"],
    ["http://login.shop.example", "http://shop.example"],
    ["https://login.shop.example", "http://shop.example"],
    ["http://login.shop.example", "https://shop.example"],
    ["https://login.shop.example:8443", "https://shop.example"],
    ["https://shop.example", "https://example"],
    ["https://shop.example", "https://www.example"],
    ["null", "null"], ["https://shop.example", "null"], [null, null], [undefined, "https://shop.example"],
  ]) assert.equal(ownFrame(frame, page), false, `${frame} in ${page}`);
});
