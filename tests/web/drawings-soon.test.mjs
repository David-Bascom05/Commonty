// Gerber and DXF files of a few lines that stand for billions
// (docs/design/previews.md). In a file, so a process, of its own: what ran is
// counted from the first time the readers run.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { gerber } from "../../app/web/shared/preview/read/gerber.js";
import { dxf } from "../../app/web/shared/preview/read/dxf.js";
import { gbr, pairs, drawing } from "./preview/boards.mjs";
import { ran, taken, worked } from "./preview/soon.mjs";

const refused = (f, why) => assert.throws(f, (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; });
// blocks of the readers' code; the most any of these does is 44 million, about a second
const MOST = 60_000_000;

// small files that would draw without end: each limit is for the whole file
test("small files that ask for too much end soon", () => {
  const nest = (n, inner) => { let s = `%ADD10C,1*%\n%ABD20*%\n${inner}%AB*%\n`; for (let i = 21; i < n; i++) s += `%ABD${i}*%\nD${i - 1}*\n${"X0Y0D03*\n".repeat(20)}%AB*%\n`; return gbr(`${s}D${n - 1}*\nX0Y0D03*`); };
  const blocks = (body) => drawing({ blocks: Array.from({ length: 30 }, (_, i) => pairs(0, "BLOCK", 2, `B${i}`) + pairs(0, "INSERT", 2, `B${i + 1}`).repeat(20) + pairs(0, "ENDBLK")).join(""), items: body });
  const triangle = pairs(0, "HATCH", 8, 0, 91, 1, 92, 2, 72, 0, 73, 1, 93, 3, 10, 0, 20, 0, 10, 1e6, 20, 0, 10, 0, 20, 1e6);
  const all = {
    "blocks in blocks": () => gerber(nest(60, "D10*\nX0Y0D03*\n")), "empty blocks in blocks": () => gerber(nest(60, "")),
    "a repeat": () => gerber(gbr("%ADD10C,1*%\n%SRX999999Y999999I5J4*%\nD10*\nX0Y0D03*\n%SR*%")),
    "brackets": () => gerber(gbr(`%AMA*\n1,1,${"(".repeat(50_000)}1*%\n%ADD10A*%`)),
    "uses in uses": () => dxf(blocks(pairs(0, "INSERT", 2, "B0"))),
    "a grid of uses": () => dxf(drawing({ blocks: pairs(0, "BLOCK", 2, "A", 0, "ENDBLK"), items: pairs(0, "INSERT", 2, "A", 70, 32767, 71, 32767) })),
    "a hatch as fine as dust": () => dxf(drawing({ items: triangle + pairs(78, 1, 53, 0, 43, 0, 44, 0, 45, 0, 46, 0.00001, 79, 0) })),
  };
  const ms = worked();
  const n = Object.fromEntries(Object.entries(all).map(([name, f]) => [name, ran(() => refused(f))]));
  for (const [name, by] of Object.entries(n)) assert.ok(by < MOST, `${name}: ${by}`);
  // what the language does itself (a search, a sort) is in no block: far more than all take on any machine
  assert.ok(ms() < 60_000, "work outside the readers' code");
  // the count itself sees what is done: this one is let go on to half a million uses
  assert.ok(n["a grid of uses"] > 500_000, `counted only ${n["a grid of uses"]}`);
  // blocks and repeats are counted before any of it is drawn, in each other too
  const inside = gbr("%ADD10C,1*%\n%ABD20*%\n%SRX3000Y3000I5J4*%\nD10*\nX0Y0D03*\n%SR*%\n%AB*%\nD20*\nX0Y0D03*");
  for (const f of [all["blocks in blocks"], all["empty blocks in blocks"], all["a repeat"], () => gerber(inside)]) assert.ok(taken(() => refused(f, /more in it/)) < 10_000);
  // a block that uses itself is left out where it would go on
  assert.ok(dxf(drawing({ blocks: pairs(0, "BLOCK", 2, "A", 0, "INSERT", 2, "A", 0, "LINE", 11, 5, 0, "ENDBLK"), items: pairs(0, "INSERT", 2, "A") })).plan.left > 0);
});
