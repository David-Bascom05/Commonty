import test from "node:test";
import assert from "node:assert/strict";
import { hex, fromHex, toHsv, fromHsv, toHsl, fromHsl } from "./colours.js";

test("every way there and back gives the same colour", () => {
  for (let r = 0; r <= 255; r += 15) for (let g = 0; g <= 255; g += 17) for (let b = 0; b <= 255; b += 5) {
    const c = { r, g, b };
    assert.deepEqual(fromHsv(toHsv(c)), c);
    assert.deepEqual(fromHsl(toHsl(c)), c);
    assert.deepEqual(fromHex(hex(c)), c);
  }
});

test("known colours", () => {
  assert.equal(hex(fromHsl({ h: 210, s: 0.5, l: 0.4 })), "#336699");
  assert.deepEqual(toHsv({ r: 255, g: 0, b: 255 }), { h: 300, s: 1, v: 1 });
  assert.equal(hex(fromHsv({ h: 359, s: 1, v: 1 })), "#FF0004");
});

test("HEX as people type it", () => {
  assert.deepEqual(fromHex(" #1a2 "), { r: 17, g: 170, b: 34 });
  assert.deepEqual(fromHex("1D5C4280"), { r: 29, g: 92, b: 66, a: 128 / 255 });
  for (const bad of ["", "#12", "#12345", "#GG0000", "red"]) assert.equal(fromHex(bad), null);
});
