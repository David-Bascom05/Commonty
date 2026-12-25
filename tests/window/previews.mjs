// The file viewers in a real window (docs/design/previews.md): a part is
// drawn, turned, seen as text; a change is drawn beside and over the old one;
// a file that is none of these, a machine that can't draw and a picture that
// is lost all leave its text.
//   node previews.mjs <app/web> <chromium> [folder for pictures]
// Its files are made up (tests/web/preview/shapes.mjs).
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, pixels, serve } from "./corner.mjs";
import { ball, binary, block, parts, plate, text } from "../web/preview/shapes.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
const made = {
  "plate.stl": binary(plate(60, 40, 6, [20, 20], 9)),
  "plate2.stl": binary([...plate(60, 40, 6, [24, 20], 9), ...block([48, 5, 6], [56, 13, 14])]),
  "words.stl": text([["block", block([0, 0, 0], [20, 10, 5])], ["ball", ball([30, 5, 5], 5, 16)]]),
  "parts.3mf": parts(),
  "large.stl": binary(ball([0, 0, 0], 50, 300)),
  "cut.stl": binary(plate(60, 40, 6, [20, 20], 9)).subarray(0, 5000),
};
const SCRIPT = `window.show = async (name, other) => {
  const { preview, changed } = await import("/shared/preview/preview.js");
  const { el } = await import("/kit/dom.js");
  const bytes = (n) => async () => window.made[n];
  const plain = () => el("pre", { text: "the text of " + name });
  window.p = other ? changed({ id: name + other, name, old: bytes(name), now: bytes(other), text: true, plain }) : preview({ id: name, name, size: 1, text: true, bytes: bytes(name), plain });
  document.body.replaceChildren(window.p);
};`;
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
if (pictures) await mkdir(pictures, { recursive: true });

async function open(at, more = "") {
  const p = await page(b, { ...at, script: SCRIPT + more });
  await p.open(site.url);
  // as the app gives them: base64
  await p.run("window.made = {}");
  for (const [name, bytes] of Object.entries(made)) await p.run(`window.made[${JSON.stringify(name)}] = ${JSON.stringify(bytes.toString("base64"))}, 0`);
  p.show = async (...names) => { await p.run(`window.show(${names.map((n) => JSON.stringify(n)).join()})`); await p.until("['done', 'plain'].includes(window.p.dataset.state)", names.join()); await p.rest(); };
  p.keep = async (name) => { await p.until("p.view ? p.view.still : true", "the whole is drawn"); const s = await p.shot(); if (pictures) await writeFile(join(pictures, `${name}.png`), s); return pixels(s); };
  return p;
}
// how much of the picture is of this kind of colour
const share = ({ step, out }, like) => { let n = 0; for (let i = 0; i < out.length; i += step) if (like(out[i], out[i + 1], out[i + 2])) n++; return (n * step) / out.length; };
const BLUE = (r, g, bl) => bl > r + 60 && bl > g + 25, RED = (r, g) => r > g + 70, GREEN = (r, g) => g > r + 35, GREY = (r, g, bl) => Math.abs(r - bl) < 25 && r > 120 && r < 225;

for (const [width, height, coarse] of [[1100, 800, false], [390, 844, true]]) {
  const at = `at ${width}x${height}`, p = await open({ width, height, coarse });
  const tab = (t) => p.run(`[...document.querySelectorAll("c-preview [role=tab]")].find((b) => b.textContent === ${JSON.stringify(t)}).click()`);
  await p.show("parts.3mf");
  const first = await p.keep(`parts-${width}`);
  hold(await p.run("p.dataset.state") === "done", `parts.3mf is drawn ${at}`);
  hold(await p.run("p.querySelector('.size').textContent") === "60 × 40 × 20 mm", `its size ${at}`);
  hold(share(first, BLUE) > 0.04 && share(first, RED) > 0.005, `the plate is blue and the knobs red ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `nothing is wider than the window ${at}`);
  // from below no knob is seen but through the hole
  await p.run("p.view.from([0, 0, -1])");
  await p.rest();
  const below = await p.keep(`below-${width}`);
  hold(share(below, RED) < share(first, RED) / 2 && share(below, BLUE) > 0.04, `from below the plate hides the knobs ${at}`);
  await p.run("p.view.from([1, -1, 1])");
  await p.rest();
  const camera = await p.run("JSON.stringify(p.view.camera())");
  await p.run("p.querySelector('canvas').focus()");
  await p.key("ArrowLeft", 37);
  hold(await p.run("JSON.stringify(p.view.camera())") !== camera, `the arrow keys turn it ${at}`);
  await tab("Text");
  hold(await p.run("p.querySelector('pre')?.textContent") === "the text of parts.3mf", `its text ${at}`);
  await p.show("plate.stl", "plate2.stl");
  hold(await p.run("p.querySelector('.size').textContent") === "60 × 40 × 6 mm → 60 × 40 × 14 mm", `both sizes ${at}`);
  hold(share(await p.keep(`beside-${width}`), GREY) > 0.08, `both are drawn ${at}`);
  await tab("Overlay");
  await p.rest();
  const over = await p.keep(`overlay-${width}`);
  hold(share(over, GREEN) > 0.004 && share(over, RED) > 0.0005, `what came is green and what went red ${at}`);
  await p.show("cut.stl");
  hold(await p.run("p.innerText") === "This STL file ends before its last triangle.\nthe text of cut.stl", `a damaged file says so and shows its text ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  // lost, and back
  await p.show("large.stl");
  await p.run("window.lost = p.view.lose(), lost.loseContext()");
  await new Promise((r) => setTimeout(r, 200));
  await p.run("lost.restoreContext()");
  await p.rest();
  hold(share(await p.keep(`back-${width}`), GREY) > 0.05, `a picture lost and given back is drawn again ${at}`);
  await p.run("lost.loseContext()");
  await p.until("p.dataset.state === 'plain'", `a picture lost for good leaves the text ${at}`);
  await p.close();
}
{
  // What is held of a file, by its reader, its picture and its element: none
  // of it is there after a lock, nor after the file is left
  const p = await open({ width: 1000, height: 700 }, `window.readers = new Set(); window.pictures = new Set(); window.addresses = new Set();
    { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); readers.add(this); } terminate() { readers.delete(this); super.terminate(); } }; }
    { const made = URL.createObjectURL, gone = URL.revokeObjectURL; URL.createObjectURL = (b) => { const u = made.call(URL, b); addresses.add(u); return u; }; URL.revokeObjectURL = (u) => { addresses.delete(u); gone.call(URL, u); }; }
    HTMLCanvasElement.prototype.getContext = ((real) => function (kind, ...a) { const c = real.call(this, kind, ...a); if (c && kind.startsWith("webgl")) pictures.add(c); return c; })(HTMLCanvasElement.prototype.getContext);`);
  const held = () => p.run("JSON.stringify([readers.size, [...pictures].filter((c) => !c.isContextLost()).length, addresses.size, p.childNodes.length, p.of ?? null, p.view ?? null, p.leave ?? null].map((v) => (v === null ? 0 : typeof v === 'number' ? v : 1)))");
  const NONE = "[0,0,0,0,0,0,0]", lock = "window.dispatchEvent(new CustomEvent('commonty-locked'))";
  for (const names of [["parts.3mf"], ["plate.stl", "plate2.stl"]]) {
    await p.show(...names);
    hold(await held() !== NONE, `${names} is held while it is shown`);
    await p.run(lock);
    hold(await held() === NONE, `nothing of ${names} is held after a lock: ${await held()}`);
    await p.show(...names);
    hold(await p.run("p.dataset.state") === "done", `${names} opens again after an unlock`);
    await p.run("p.remove()");
    await p.until("p.over", `${names} is let go of once it is left`);
    hold(await held() === NONE, `nothing of ${names} is held once it is left: ${await held()}`);
  }
  // locked while it is read
  await p.run('window.show("large.stl").then(() => 0)');
  await p.until("readers.size", "a file is being read");
  await p.run(lock);
  hold(await held() === NONE, `nothing is held of a file locked while it is read: ${await held()}`);
  await new Promise((r) => setTimeout(r, 500));
  hold(await held() === NONE, `nor does any of it come after the lock: ${await held()}`);
  await p.close();
}
{
  // a reader's answer that comes once the text stands in its place
  const p = await open({ width: 1000, height: 700 }, `window.told = [];
    { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); this.addEventListener("message", ({ data }) => { if (data.is === "done") told.push([this, data]); }); } }; }`);
  await p.show("plate.stl");
  await p.run("p.view.lose().loseContext()");
  await p.until("p.dataset.state === 'plain'", "the text stands in the picture's place");
  const shown = await p.run("p.innerHTML");
  await p.run("told[0][0].dispatchEvent(new MessageEvent('message', { data: told[0][1] })), told[0][0].dispatchEvent(new ErrorEvent('error', { message: 'late' }))");
  await p.rest();
  hold(shown.includes("the text of plate.stl") && await p.run("p.innerHTML") === shown && await p.run("p.dataset.state") === "plain", "a late answer draws nothing over the text");
  // an ending that is a word of the language is no kind of file
  hold(await p.run(`import("/shared/preview/preview.js").then(({ preview, changed }) => ["a.constructor", "a.__proto__", "a.toString", "stl", "a.stl.txt"].every((name) => [preview, changed].every((f) => f({ id: name, name, bytes: 1, now: 1, plain: () => null }) === null)))`), "a file of no known kind has no viewer");
  await p.close();
}
{
  const p = await open({ width: 1000, height: 700 }, "HTMLCanvasElement.prototype.getContext = ((real) => function (kind, ...a) { return kind.startsWith('webgl') ? null : real.call(this, kind, ...a); })(HTMLCanvasElement.prototype.getContext);");
  await p.show("plate.stl");
  hold(await p.run("p.innerText") === "This device can't draw 3D here.\nthe text of plate.stl", "without WebGL the text is shown");
  await p.close();
}
await b.close();
site.close();
if (failed.length) { console.error(`${failed.length} of the viewers' checks failed`); process.exit(1); }
console.log("the viewers draw, compare and give way to the text");
