import test from "node:test";
import assert from "node:assert/strict";
import { boxMeta } from "./box-meta.js";

test("a box on battery says so, with what is left where it is known", () => {
  assert.match(boxMeta({ seen: 1000, onBattery: true, batteryPercent: 40 }, 1060), /^On battery, 40% · Last heard /);
  assert.match(boxMeta({ seen: 1000, onBattery: true, batteryPercent: null }, 1060), /^On battery · Last heard /);
  assert.match(boxMeta({ seen: 1000, onBattery: false }, 1060), /^Last heard /);
  assert.equal(boxMeta({ seen: 0, onBattery: false }, 1060), "Not heard from yet");
});

test("a box the control service does not have, or did not answer for, is not said to be new", () => {
  assert.match(boxMeta({ seen: 0, lifecycle: "gone" }, 1060), /^Never finished joining/);
  assert.match(boxMeta({ seen: 0, lifecycle: "unknown" }, 1060), /could not be read$/);
});

test("a box not heard for twenty minutes has not been reached since", () => {
  assert.match(boxMeta({ seen: 1000, onBattery: false }, 1000 + 19 * 60), /^Last heard /);
  assert.match(boxMeta({ seen: 1000, onBattery: false }, 1000 + 20 * 60), /^Not reached since /);
  assert.match(boxMeta({ seen: 1000, onBattery: true, batteryPercent: 8 }, 9000), /^On battery, 8% · Not reached since /);
});
