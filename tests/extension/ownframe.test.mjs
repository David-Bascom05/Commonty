// Which frames are a page's own (app/extension/ownframe.js)
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import "../../app/extension/suffixes.js";
import "../../app/extension/ownframe.js";

const { ownFrame, siteOf } = globalThis.commonty;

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

test("a host where people get names of their own is nobody's site", () => {
  const no = (frame, page) => assert.equal(ownFrame(`https://${frame}`, `https://${page}`), false, `${frame} in ${page}`);
  const all = globalThis.suffixes.split(" ").filter((r) => !r.startsWith("!"));
  assert.ok(all.length > 9000);
  // every one of the list: a person's name there in the host's own page, by
  // www, in another person's, and one deeper
  for (const r of all) {
    const host = r.replace("*", "any");
    for (const page of [host, `www.${host}`, `bob.${host}`]) { no(`ana.${host}`, page); no(`login.ana.${host}`, page); }
  }
  // a shared host inside a company's own name
  no("ana.s3.amazonaws.com", "amazonaws.com");
  no("ana.blogspot.com", "blogspot.com");
  // while a person's own page there has its own frames
  for (const [frame, page] of [["login.ana.github.io", "ana.github.io"], ["login.shop.co.uk", "www.shop.co.uk"], ["login.city.kawasaki.jp", "city.kawasaki.jp"], ["a.github.io", "a.github.io"]]) assert.equal(ownFrame(`https://${frame}`, `https://${page}`), true, `${frame} in ${page}`);
  // every page around it counts, not the outermost alone
  assert.equal(ownFrame("https://login.ana.github.io", "https://ana.github.io", "https://ana.github.io", "https://github.io"), false);
  assert.equal(ownFrame("https://a.example"), false);
});

test("the app has the same list", () => {
  const own = readFileSync(new URL("../../core/passwords/pages/suffixes.txt", import.meta.url), "utf8").split("\n").filter((l) => l && !l.startsWith("//"));
  assert.deepEqual(own, globalThis.suffixes.split(" "));
});

test("the site of a name, as the list has it", () => {
  for (const [host, site] of [["www.shop.example", "shop.example"], ["example", null], ["a.b.ck", "a.b.ck"], ["www.ck", "www.ck"], ["b.ck", null], ["x.y.co.uk", "y.co.uk"], ["github.io", null], ["ana.github.io", "ana.github.io"], ["login.p33.test", "p33.test"]]) assert.equal(siteOf(host), site, host);
});
