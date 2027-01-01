import test from "node:test";
import assert from "node:assert/strict";
import { exposure, lens, measure, place, raw } from "./facts.js";

test("how it was taken, as a camera says it", () => {
  assert.equal(exposure({ exposure: 1 / 125, aperture: 6.3, iso: 400 }), "1/125 s, f/6.3, ISO 400");
  assert.equal(exposure({ exposure: 1 / 3 }), "1/3 s");
  assert.equal(exposure({ exposure: 2.5, aperture: 8 }), "2.5 s, f/8");
  assert.equal(exposure({ exposure: null, aperture: null, iso: null }), "");
});

test("the lens, and how long it was", () => {
  assert.equal(lens({ lens: "Main", focal: 6.8, focal35: 26 }), "Main, 6.8 mm (26 mm on 35 mm film)");
  assert.equal(lens({ lens: null, focal: 50, focal35: 50 }), "50 mm");
  assert.equal(lens({ focal35: 26 }), "26 mm on 35 mm film");
  assert.equal(lens({}), "");
});

test("its size, and no made-up one", () => {
  const mb = (n) => `${n / 1e6} MB`;
  assert.equal(measure({ width: 6048, height: 4024, bytes: 27e6 }, mb), "6048 x 4024, 24 megapixels, 27 MB");
  assert.equal(measure({ width: 1920, height: 1080, media: 1, bytes: 5e6 }, mb), "1920 x 1080, 5 MB");
  assert.equal(measure({ width: 640, height: 480 }, mb), "640 x 480");
  assert.equal(measure({ width: 0, height: 0, bytes: 3e6 }, mb), "3 MB");
});

test("the town where one is near, and always the place", () => {
  assert.equal(place({ near: "Boston", place: { lat: 42.36, lon: -71.06 } }), "Near Boston (42.3600, -71.0600)");
  assert.equal(place({ near: null, place: { lat: 30, lon: -45 } }), "30.0000, -45.0000");
  assert.equal(place({ place: null }), "");
});

test("which picture of a raw file it is", () => {
  assert.equal(raw({ raw: "developed" }), "Developed");
  assert.match(raw({ raw: "unread" }), /be edited yet/);
  for (const s of [{}, { raw: null }, { raw: "later" }]) assert.equal(raw(s), "");
});
