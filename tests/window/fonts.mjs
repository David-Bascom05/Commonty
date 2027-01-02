// The shared fonts in a real window (docs/design/app.md, Fonts): the same words
// with the same files as the Rust that writes a picture or a PDF draws them
// (core/fonts/tests/drawn.json, which that crate's test holds Rust to), so what
// is exported is what was seen.
//   node fonts.mjs <core/fonts> <chromium> [folder for a picture of them all]
import { readFile, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page } from "./corner.mjs";

const [fonts, chromium, pictures] = process.argv.slice(2);
const rows = JSON.parse(await readFile(join(fonts, "tests/drawn.json"), "utf8"));
const b = await browser(chromium), p = await page(b, { width: 1000, height: 600 });
const failed = [];
for (const r of rows) {
  const bytes = (await readFile(join(fonts, "files", `${r.file}.ttf`))).toString("base64");
  const got = await p.run(`(async () => {
    const font = new FontFace("one", Uint8Array.from(atob("${bytes}"), (c) => c.charCodeAt(0)), { weight: "1 1000" });
    document.fonts.clear(); document.fonts.add(await font.load());
    const r = ${JSON.stringify(r)}, c = document.createElement("canvas"), g = c.getContext("2d");
    const set = () => { g.font = r.weight + ' 64px "one"'; g.textBaseline = "alphabetic"; };
    set();
    const m = g.measureText(r.text), high = 64 * 1.2, up = m.fontBoundingBoxAscent, down = m.fontBoundingBoxDescent, pad = 64;
    c.width = Math.ceil(m.width) + 2 * pad; c.height = Math.ceil(high) + 2 * pad;
    set();
    g.fillText(r.text, pad, pad + (high - up - down) / 2 + up);
    const d = g.getImageData(0, 0, c.width, c.height).data;
    const parts = (down) => { const ink = new Array(48).fill(0);
    for (let y = 0; y < c.height; y++) for (let x = 0; x < c.width; x++) {
      const at = (v, n) => Math.min(n - 1, Math.max(0, Math.floor(v)));
      ink[at((y + down + 0.5 - pad) / (high / 4), 4) * 12 + at((x + 0.5 - pad) / (m.width / 12), 12)] += d[4 * (y * c.width + x) + 3] / 255;
    }
    return ink; };
    return { width: m.width, inks: [-1, 0, 1].map(parts) };
  })()`);
  const all = r.ink.reduce((a, v) => a + v, 0);
  // the window puts a baseline on a whole pixel, which may be the next one
  const off = Math.min(...got.inks.map((ink) => r.ink.reduce((a, v, i) => a + Math.abs(v - ink[i]), 0) / all));
  // it fits no letters closer across a space, as Rust does where a font asks for it: 1 % of the width
  if (Math.abs(got.width - r.width) > r.width / 100 || off > 0.12) failed.push(`${r.file} at ${r.weight}: ${got.width.toFixed(1)} wide for ${r.width}, ${(off * 100).toFixed(1)} % of the ink elsewhere`);
}
if (pictures) {
  // all of them under each other, as the window draws them
  const list = await Promise.all(rows.map(async (r) => ({ ...r, bytes: (await readFile(join(fonts, "files", `${r.file}.ttf`))).toString("base64") })));
  await p.run(`(async (rows) => {
    document.body.style.cssText = "margin:12px;columns:3;background:#fff";
    for (const [i, r] of rows.entries()) {
      document.fonts.add(await new FontFace("f" + i, Uint8Array.from(atob(r.bytes), (c) => c.charCodeAt(0)), { weight: "1 1000" }).load());
      const e = document.createElement("div"); e.textContent = r.text; e.style.cssText = "break-inside:avoid;white-space:nowrap;font:" + r.weight + " 30px f" + i; document.body.append(e);
    }
  })(${JSON.stringify(list)})`);
  const { data } = await p.send("Page.captureScreenshot", { format: "png" });
  await writeFile(join(pictures, "fonts.png"), Buffer.from(data, "base64"));
}
await b.close();
for (const f of failed) console.error(`NOT SO: ${f}`);
console.log(`${rows.length - failed.length} of ${rows.length} drawn as Rust draws them`);
if (failed.length || rows.length < 30) process.exitCode = 1;
