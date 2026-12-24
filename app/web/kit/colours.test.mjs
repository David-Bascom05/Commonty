// The colour picker's numbers: node --test app/web/kit/colours.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { fromHex, fromParts, hslToHsv, hsvToHsl, hsvToRgb, remember, rgbToHsv, toHex, write } from "./colours.js";

test("every colour comes back as it went in, by HSV and by HSL", () => {
  for (let r = 0; r < 256; r += 15) for (let g = 0; g < 256; g += 15) for (let b = 0; b < 256; b += 15) {
    const hex = toHex({ r, g, b }), hsv = rgbToHsv({ r, g, b });
    assert.equal(toHex(hsvToRgb(hsv)), hex);
    assert.equal(toHex(hsvToRgb(hslToHsv(hsvToHsl(hsv)))), hex);
    assert.equal(write("hex", { ...hsv, a: 1 }), hex);
  }
});
test("hex as people write it", () => {
  assert.equal(toHex(fromHex("#1d5c42")), "#1D5C42");
  assert.equal(toHex(fromHex(" abc ")), "#AABBCC");
  assert.equal(toHex(fromHex("E0A21B99")), "#E0A21B99");
  assert.equal(toHex(fromHex("#E0A21BFF")), "#E0A21B");
  for (const no of ["", "#", "#12", "#12345", "#1234567", "green", "#12345G", "#1234567890"]) assert.equal(fromHex(no), null, no);
});
test("the alpha is written with the hex", () => assert.equal(write("hex", { h: 0, s: 1, v: 1, a: 0.6 }), "#FF000099"));
test("RGB and HSL, known colours and what is none", () => {
  assert.equal(toHex(hsvToRgb(fromParts("rgb", "29, 92, 66"))), "#1D5C42");
  assert.equal(toHex(hsvToRgb(fromParts("rgb", "rgb(29 92 66)"))), "#1D5C42");
  assert.equal(toHex(hsvToRgb(fromParts("hsl", "120, 100%, 25%"))), "#008000");
  assert.equal(toHex(hsvToRgb(fromParts("hsl", "360, 100, 50"))), "#FF0000");
  assert.equal(write("rgb", rgbToHsv({ r: 29, g: 92, b: 66 })), "29, 92, 66");
  assert.equal(write("hsl", { h: 359.8, s: 1, v: 1 }), "360, 100, 50");
  for (const no of ["", "1, 2", "1, 2, 3, 4", "256, 0, 0", "-1, 0, 0", "a, b, c"]) assert.equal(fromParts("rgb", no), null, no);
  assert.equal(fromParts("hsl", "10, 101, 0"), null);
});
test("a recent colour is there once, the newest first, and no more than fit", () => {
  assert.deepEqual(remember(["#A", "#B"], "#B"), ["#B", "#A"]);
  assert.deepEqual(remember(["#A", "#B"], "#C", 2), ["#C", "#A"]);
});
