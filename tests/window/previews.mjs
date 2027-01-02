// The file viewers in a real window (docs/design/previews.md): a part is
// drawn, turned, seen as text; a change is drawn beside and over the old one;
// a file that is none of these, a machine that can't draw and a picture that
// is lost all leave its text.
//   node previews.mjs <app/web> <chromium> [folder for pictures]
// Its files are made up (tests/web/preview/).
import { mkdir, writeFile } from "node:fs/promises";
import { availableParallelism } from "node:os";
import { join } from "node:path";
import { browser, page, pixels, serve } from "./corner.mjs";
import { png, rich, svgOf, wrapped } from "../web/preview/pictures.mjs";
import * as kicad from "../web/preview/kicad.mjs";
import * as boards from "../web/preview/boards.mjs";
import * as avif from "../web/preview/avif.mjs";
import * as dwgs from "../web/preview/dwgs.mjs";
import * as objs from "../web/preview/objs.mjs";
import * as robots from "../web/preview/robots.mjs";
import * as office from "../web/preview/office.mjs";
import { written } from "../web/preview/cshp.mjs";
import { ball, binary, block, parts, plate, text } from "../web/preview/shapes.mjs";

const [web, chromium, pictures] = process.argv.slice(2);
// a board: a green ground, a red ring in it, clear outside
const board = (cx, extra) => png(300, 200, (x, y) => (x < 10 || y < 10 || x > 289 || y > 189 ? [0, 0, 0, 0] : Math.abs(Math.hypot(x - cx, y - 100) - 50) < 12 ? [210, 40, 30, 255] : extra && x > 230 && y > 140 ? [240, 200, 40, 255] : [40, 120, 70, 255]));
const flower = (colour, more = "") => svgOf(`<style>.leaf { fill: ${colour}; }</style><defs><ellipse id="l" cx="0" cy="-26" rx="11" ry="24" class="leaf"/></defs><g transform="translate(100 60)">${[0, 60, 120, 180, 240, 300].map((r) => `<use href="#l" transform="rotate(${r})"/>`).join("")}<circle r="13" fill="#e0a21b"/></g>${more}`, 'viewBox="0 0 200 120"');
const list = (rows, f) => Buffer.from(rows.map((i) => f(i).map((c) => (/[",]/.test(c) ? `"${c.replaceAll('"', '""')}"` : c)).join(",")).join("\n"));
const many = Array.from({ length: 5001 }, (_, i) => i), words = ["Bolt M3 × 12", "Washer, spring", 'Nut 1/4" hex', "Bearing 608", "Belt GT2 200 mm"];
const line = (i, price = 1) => (i ? [String(i), words[i % 5], String((i * 37) % 900), (((i * 13) % 700) / 100 * price).toFixed(2), ["Aisle 4", "Aisle 9", ""][i % 3]] : ["Part", "Name", "Stock", "Price", "Place"]);
const part = `# A clamp, turned and bored
shared L = 60mm                # length
shared tilt = 12deg

param hub.r = 18               # radius of the hub
param hub.bore = hub.r / 3
param bolts[left].d = 0.25in

sketch hub(on: xy) {
  outline = disc((0, 0), r)
}
body = extrude(hub, L)
for i in 0..4 { hole(body, d: bolts.d) }
arm = part("parts/arm.fg", at: pose(rz: tilt))
lid = part("../../outside.fg")
<img src=x onerror="window.ran = 1">
`;
const stand = (more = 0, post = [128, 128, 128], left = "Left post") => written({
  parts: [{ name: "Plate", colour: [51, 102, 204], soup: block([0, 0, 0], [60, 40, 4]).flat(2), colours: [[210, 40, 30]], each: block([0, 0, 0], [60, 40, 4]).map((t) => (t.every(([, , z]) => z === 4) ? 1 : 0)) }, { name: "Post", colour: post, soup: block([0, 0, 0], [10, 6, 20 + more]).flat(2) }],
  placed: [["Plate", 0, 0, 0], [left, 5, 5, 4], ["Right post", 40, 25, 4]].map(([name, ...at], i) => ({ part: i ? 1 : 0, m: [1, 0, 0, 0, 1, 0, 0, 0, 1, ...at], path: ["Stand", name] })) });
const made = {
  "clamp.fg": Buffer.from(part), "long.fg": Buffer.from(part.repeat(400)),
  "board.png": board(110), "board2.png": board(170, true),
  "flower.svg": flower("#b3401f"), "flower2.svg": flower("#1d4470", '<rect x="150" y="80" width="40" height="30" fill="#1d5c42"/>'),
  // would write to the page, fetch and run, were it ever put into one
  "script.svg": svgOf(`<style>@import "/fetched.css"; @font-face { font-family: f; src: url(/fetched.woff2); } text { font-family: f; }</style><text y="9">a</text><script>window.ran = 1; parent.ran = 1</script><image href="/fetched.png" width="9" height="9"/><rect width="200" height="100" fill="#d2281e" onload="parent.ran = 1"/>`),
  "page.svg": svgOf('<foreignObject width="50" height="50"><img xmlns="http://www.w3.org/1999/xhtml" src="x" onerror="parent.ran = 1"/></foreignObject>'),
  "rich.svg": rich, "long.svg": svgOf(`<g transform="translate(1 1)">${many.slice(1).map((i) => `<rect x="${(i % 100) * 2}" y="${Math.floor(i / 100) * 2}" width="1.5" height="1.5" fill="hsl(${i % 360}, 60%, 45%)"/>`).join("").repeat(3)}</g>`),
  "bomb.svg": svgOf(`<g id="a0"><path d="M0 0h1"/></g>${many.slice(1, 40).map((i) => `<g id="a${i}"><use href="#a${i - 1}"/><use href="#a${i - 1}"/></g>`).join("")}<use href="#a39"/>`),
  "bomb.png": wrapped(60000, 60000, Buffer.alloc(0)), "cut.png": board(110).subarray(0, 60),
  "photo.avif": Buffer.from("not looked at"), "clear.avif": avif.clear(),
  "stock.csv": list(many, (i) => line(i)),
  // two part numbers whose quick numbers are equal (tests/web/pictures.test.mjs)
  "alike.csv": Buffer.from("id,part\n1,x\n2,3BU97C06\n3,y"),
  "alike2.csv": Buffer.from("id,part\n1,x\n2,HZ84R7N4\n3,y"),
  "stock2.csv": list(many.filter((i) => i !== 40 && i !== 41).flatMap((i) => (i === 900 ? [900, 9001] : [i])), (i) => line(i, i % 1000 === 7 ? 2 : 1)),
  "wide.csv": list(many.slice(0, 300), (i) => Array.from({ length: 400 }, (_, c) => (i ? String(i * c) : `Column ${c + 1}`))),
  "empty.csv": Buffer.from("\n"),
  "noted.csv": Buffer.from("# rings, for bores\n# units: mm\nsize,d1\n8,8.4\n"), "noted2.csv": Buffer.from("# rings, for bores\n# units: inch\nsize,d1\n8,8.4\n"),
  "empty.gbr": Buffer.from("%FSLAX46Y46*%\n%MOMM*%\nM02*\n"),
  "plate.stl": binary(plate(60, 40, 6, [20, 20], 9)),
  "plate2.stl": binary([...plate(60, 40, 6, [24, 20], 9), ...block([48, 5, 6], [56, 13, 14])]),
  "words.stl": text([["block", block([0, 0, 0], [20, 10, 5])], ["ball", ball([30, 5, 5], 5, 16)]]),
  "parts.3mf": parts(),
  "large.stl": binary(ball([0, 0, 0], 50, 300)),
  "lamp.kicad_sch": kicad.sheet(), "lamp2.kicad_sch": kicad.sheet(kicad.placed(40, 60, 130, 0, "U9")),
  "urdf/arm.urdf": robots.robot(), "urdf/arm2.urdf": robots.robot({ elbow: "0 0 0.26" }), "gone.urdf": Buffer.from('<robot><link name="a"><visual><geometry><mesh filename="nowhere.stl"/></geometry></visual></link></robot>'),
  "plan.dwg": dwgs.house(), "plan2.dwg": dwgs.house({ door: 1100 }), "cad/nut.obj": objs.model(), "cad/nut2.obj": objs.model({ tall: 9 }), "cad/paint.mtl": objs.paint(), "odd.obj": Buffer.from("L\u0001\u0002"),
  "arm_parts/meshes/arm.stl": robots.arm(), "meshes/hand.dae": robots.hand(),
  "copper.gbr": boards.copper(), "copper2.gbr": boards.copper("G04 none*"), "holes.drl": boards.holes(), "plate.dxf": boards.plate(), "plate2.dxf": boards.plate(boards.pairs(0, "CIRCLE", 8, "OUTLINE", 10, 28, 20, 30, 40, 8)), "cut.dxf": boards.plate().subarray(0, 40),
  "lamp.kicad_pcb": kicad.board(), "lamp2.kicad_pcb": kicad.board("", kicad.part(20, 20, 0) + kicad.part(40, 18, 90, "R2")),
  "lamp.kicad_mod": kicad.footprint(), "lamp.kicad_sym": kicad.library(...Array.from({ length: 30 }, (_, i) => kicad.CHIP(`CHIP${10 + i}`))),
  "cut.kicad_sch": kicad.sheet().subarray(0, 900),
  // as commonty-shapes gives it (core/shapes): a plate with a red top, and a post placed twice
  "post.fg": Buffer.from("# a post\nh = 40\n"), "post2.fg": Buffer.from("# a post\nh = 52\n"), "post.fg 3D": stand(), "post2.fg 3D": stand(12),
  "broken.fg": Buffer.from("a = 1\nb = c\n"), "sheet.fg": Buffer.from("# an A3\ndrawing\n"),
  "stand.step": stand(), "stand.IGS": stand(), "stand.x_t": stand(), "stand2.step": stand(12), "stand3.step": stand(0, [30, 150, 60], "Left leg"),
  "budget.xlsx": office.budget(), "budget2.xlsx": office.budget({ rent: 1300 }), "filtered.xlsx": office.budget({ only: "Rent" }), "charted.xlsx": office.budget({ chart: true }), "merged.xlsx": office.budget({ merged: "C3:D4" }), "frozen.xlsx": office.budget({ frozen: [3, 2] }), "loose.xlsx": office.budget({ frozen: null }), "charted2.xlsx": office.budget({ chart: [[8, 5], [14, 19]] }), "lined.xlsx": office.budget({ chart: [[8, 5], [14, 19]], lines: true }), "noted.xlsx": office.budget({ notes: [["C3", "Is this right?"], ["B12", "far down"]] }), "noted2.xlsx": office.budget({ notes: [["C3", "It is"], ["B12", "far down"]] }), "noted3.xlsx": office.budget({ notes: [["B12", "far down"]] }), "titled.xlsx": office.budget({ chart: [[8, 5], [14, 19]], lines: true, title: "Rent &amp; food" }),
  // the same with a sheet more, named, moved: by the names of its tabs
  ...Object.fromEntries([[["Budget", 0], ["Merged", 1], ["Sheet1"]], [["Budget", 0], ["Merged", 1], ["Plan"]], [["Budget", 0], ["Plan"], ["Merged", 1]], [["Budget", 0], ["Merged", 1]], [["Merged", 1]]].map((t) => [`tabs ${t.map(([n]) => n)}`, office.budget({ tabs: [...t, ["Secret", 2]] })])),
  "large.xlsx": office.budget({ many: 60_000 }), "accounts.ods": office.accounts(), "report.docx": office.report({ picture: png(240, 120, () => [30, 90, 160, 255]) }), "report2.docx": office.report({ picture: png(240, 120, () => [30, 90, 160, 255]), title: "Another title" }), "letter.odt": office.letter(png(20, 10, () => [30, 90, 160, 255])), "cut.xlsx": office.budget().subarray(0, 900), "cut.docx": Buffer.from("no document"),
  "block.stl": binary(block([0, 0, 0], [100, 60, 10])), "block2.stl": binary(block([0, 0, 0], [100.004, 60, 10])),
  "cut.stl": binary(plate(60, 40, 6, [20, 20], 9)).subarray(0, 5000),
};
// (the app behind the page never answers)
const SCRIPT = `window.wrong = [];
window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: () => new Promise(() => {}) } };
console.error = (...a) => wrong.push(a.join(" "));
addEventListener("error", (e) => wrong.push(e.message));
addEventListener("unhandledrejection", (e) => wrong.push(String(e.reason)));
for (const e of ["lost", "restored"]) addEventListener("webglcontext" + e, () => { window.card = e; }, true);
// the parts of an assembly are hidden by its reader: what was asked of it last, and answered
{ const send = Worker.prototype.postMessage; Worker.prototype.postMessage = function (m, ...a) {
  if (m?.hidden) { window.hiding = m.no; if (!this.told) { this.told = true; this.addEventListener("message", ({ data }) => { if (data.is === "some" && data.no === window.hiding) window.hiding = 0; }); } }
  return send.call(this, m, ...a);
}; }
window.show = async (name, other) => {
  const { preview, changed } = await import("/shared/preview/preview.js");
  const { el } = await import("/kit/dom.js");
  const bytes = (n) => async () => window.made[n];
  const plain = () => el("pre", { text: "the text of " + name });
  const beside = async (at) => { if (!window.made[at]) throw new Error("no such file"); return window.made[at]; };
  const shapes = (n) => async () => { (window.asked ??= []).push(n); await window.gate; if (n.endsWith(".fg")) { if (window.made[n + " 3D"]) return window.made[n + " 3D"]; throw new Error("Line 2: no c here"); } if (window.made[n]) return window.made[n]; throw new Error("This model needs more memory than a preview may use."); };
  window.p = other ? changed({ id: name + other, name, old: bytes(name), now: bytes(other), shapes: { old: shapes(name), now: shapes(other) }, text: true, plain, beside }) : preview({ id: name, name, size: 1, text: !name.endsWith(".avif"), link: (at) => "#blob/" + at, bytes: bytes(name), shapes: /^(clamp|long)/.test(name) ? null : shapes(name), plain, beside, edit: window.app && ((ask) => window.app(ask)) });
  document.body.replaceChildren(window.p);
};`;
// the app's side of a spreadsheet changed, as app/files/src/sheets.rs answers:
// numbers are numbers, "x" can't be typed, all else is words; what stands in C is worked out of B
const APP = `() => {
  const cells = new Map(), steps = [];
  let done = 0, kept = 0, tabs = ["Budget", "Merged"];
  const get = (k) => cells.get(k) ?? null, change = (to) => { const out = {}; for (const [k, v] of to) { cells.set(k, v); const [s, r, c] = k.split("|"); (out[s] ??= []).push([Number(r), Number(c), v?.as ?? v?.kept ?? (v?.stale ? null : v), v?.style ?? 0, v?.kept ? 2 : v?.stale ? 1 : 0]); } return out; };
  const said = (sheets, at) => ({ sheets, at, styles: [[500, 0, { bold: true }], [501, 500, { ground: "#fff2b3" }], [502, 501, { across: "center" }], [503, 0, { bottom: [2, "solid", "#000000"] }], [504, 503, { size: 20 }]], undo: done > 0, redo: done < steps.length, unsaved: done !== kept, stale: [...cells.values()].filter((v) => v?.stale).length, kept: [...cells.values()].filter((v) => v?.kept).length });
  window.asked = [];
  window.back = null;
  window.app = async (ask) => {
    window.asked.push(ask);
    if (ask.do === "open") return { session: 7, back: window.back ?? null };
    if (ask.do === "kept") return Boolean(window.back);
    if (ask.do === "typing") return { unkept: window.full ?? null };
    if (ask.do === "discard" || ask.do === "close") return null;
    if (ask.do === "look") { const v = get([ask.sheet, ask.row, ask.column].join("|")); return { style: v?.style ?? 0, text: v === null ? "as it was" : String(v?.as ?? v), fixed: ask.row === 0 ? "The headings of a table can't be changed here." : null }; }
    if (ask.do === "set" || ask.do === "paste" || ask.do === "fill") {
      if (ask.do !== "set") ask = { ...ask, cells: [[ask.area[0], ask.area[1], "5"]] };
      if (ask.cells.some((c) => c[2] === "x")) throw "This can't be typed here.";
      if (ask.cells.some((c) => c[2] === "=1+")) throw "This formula can't be read. Look at its brackets, commas and quotes.";
      const to = [];
      for (const [r, c, t] of ask.cells) { const n = Number(t); to.push([[ask.sheet, r, c].join("|"), t === "" ? null : Number.isNaN(n) ? t : n]); if (c === 1) to.push([[ask.sheet, r, 2].join("|"), r === 11 ? { stale: true, kept: 41.5 } : { stale: true }]); }
      steps.length = done;
      steps.push({ at: [ask.sheet, ...ask.cells[0].slice(0, 2)], to, from: to.map(([k]) => [k, get(k)]) });
      done++;
      return said(change(to), steps[done - 1].at);
    }
    if (ask.do === "dress") {
      const k = [ask.sheet, ask.area[0], ask.area[1]].join("|"), was = get(k), to = [[k, { as: was?.as ?? was, style: ask.look.borders ? 503 : ask.look.size ? 504 : ask.look.bold ? 500 : ask.look.ground ? 501 : 502 }]];
      steps.length = done; steps.push({ at: [ask.sheet, ask.area[0], ask.area[1]], to, from: [[k, was]] }); done++;
      return said(change(to), steps[done - 1].at);
    }
    // rows and columns: another file, and what was typed since in it
    if (ask.do === "lines") {
      steps.length = done; steps.push({ at: ask.columns ? [ask.sheet, 0, ask.at] : [ask.sheet, ask.at, 0], file: "budget2.xlsx", was: "budget.xlsx" }); done++;
      return { ...said({}, steps[done - 1].at), file: window.made["budget2.xlsx"] };
    }
    if (["add", "rename", "move", "delete"].includes(ask.do)) {
      const i = tabs.indexOf(ask.sheet), was = tabs, to = [...tabs];
      if (ask.name === "Budget") throw "There is a sheet of that name already, or a hidden one.";
      if (ask.do === "add") to.splice(i + 1, 0, "Sheet1"); else if (ask.do === "rename") to[i] = ask.name; else { to.splice(i, 1); if (ask.do === "move") to.splice(ask.before === null ? to.length : to.indexOf(ask.before), 0, ask.sheet); }
      const at = ask.do === "add" ? "Sheet1" : ask.do === "rename" ? ask.name : ask.do === "move" ? ask.sheet : to[Math.min(i, to.length - 1)];
      steps.length = done; steps.push({ at: [ask.sheet, 0, 0], file: "tabs " + to, was: "tabs " + was, tabs: was }); done++; tabs = to;
      return { ...said({}, [at, 0, 0]), file: window.made["tabs " + to] };
    }
    if (ask.do === "filtering") return { area: [0, 0, 60, 4] };
    if (ask.do === "filter") {
      steps.length = done; steps.push({ at: [ask.sheet, 0, ask.column ?? 0], file: "filtered.xlsx", was: "budget.xlsx" }); done++;
      return { ...said({}, steps[done - 1].at), file: window.made["filtered.xlsx"] };
    }
    if (ask.do.startsWith("chart")) {
      if (window.fails) throw "The sheet is protected in Excel, so its charts can't be changed here.";
      const was = steps[done - 1]?.file ?? window.has ?? "budget.xlsx", file = { chart: "charted.xlsx", chartPut: "charted2.xlsx", chartDelete: "budget.xlsx", chartKind: "lined.xlsx", chartTitle: "titled.xlsx" }[ask.do];
      steps.length = done; steps.push({ at: [ask.sheet, 1, 8], file, was }); done++;
      return { ...said({}, [ask.sheet, 1, 8]), file: window.made[file], chart: ask.do === "chart" ? "c0" : undefined };
    }
    if (ask.do === "note") {
      const was = steps[done - 1]?.file ?? window.has ?? "budget.xlsx", file = ask.text ? "noted2.xlsx" : "noted3.xlsx";
      steps.length = done; steps.push({ at: [ask.sheet, ask.row, ask.column], file, was }); done++;
      return { ...said({}, [ask.sheet, ask.row, ask.column]), file: window.made[file] };
    }
    if (ask.do === "merge" || ask.do === "freeze") {
      const was = steps[done - 1]?.file ?? "budget.xlsx", file = ask.how === "apart" ? "budget.xlsx" : ask.do === "merge" ? "merged.xlsx" : ask.rows ? "frozen.xlsx" : "loose.xlsx";
      steps.length = done; steps.push({ at: [ask.sheet, 2, 2], file, was }); done++;
      return { ...said({}, [ask.sheet, 2, 2]), file: window.made[file], lost: ask.do === "merge" && ask.how !== "apart" ? 3 : undefined };
    }
    if (ask.do === "size") return said({}, [ask.sheet, 0, 0]);
    if (ask.do === "sort") return said({}, [ask.sheet, ask.area[0], 0]);
    if (ask.do === "find") return ask.what === "?" ? { cells: [], more: false } : { cells: [[1, 0], [5, 0], [9, 0], [1_000_000, 0]], more: false };
    if (ask.do === "replace") {
      const to = ask.cells.map(([r, c]) => [[ask.sheet, r, c].join("|"), ask.with]);
      steps.length = done; steps.push({ at: [ask.sheet, ...ask.cells[0]], to, from: to.map(([k]) => [k, get(k)]) }); done++;
      return { ...said(change(to), steps[done - 1].at), replaced: [to.length, 0] };
    }
    if (ask.do === "series") {
      const [t, l, b, r] = ask.area, area = ask.to ?? [t, l, b + 3, r], to = [];
      for (let y = area[0]; y <= area[2]; y++) for (let x = area[1]; x <= area[3]; x++) if (y < t || y > b || x < l || x > r) to.push([[ask.sheet, y, x].join("|"), 777]);
      steps.length = done; steps.push({ at: [ask.sheet, area[0], area[1]], to, from: to.map(([k]) => [k, get(k)]) }); done++;
      return { ...said(change(to), steps[done - 1].at), area };
    }
    if (ask.do === "undo" && steps[done - 1]?.file) { const s = steps[--done]; tabs = s.tabs ?? tabs; return { ...said(change([...cells]), s.at), file: window.made[s.was] }; }
    if (ask.do === "undo") { if (!done) return said({}, null); const s = steps[--done]; return said(change(s.from), s.at); }
    if (ask.do === "redo") { if (done === steps.length) return said({}, null); const s = steps[done++]; return said(change(s.to), s.at); }
    if (ask.do === "save") { kept = done; return { beside: Boolean(window.other) }; }
    return null;
  };
}`;
const failed = [];
let count = 0;
const hold = (ok, what) => { count++; if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const site = await serve(web), b = await browser(chromium);
if (pictures) await mkdir(pictures, { recursive: true });

// Nothing is under way any more: four of the screen's pictures in a row with
// nothing moving or asked for, the view drawn whole, a table's cells there and the same
// layout. (A change is seen by the page in the first, drawn in the second.)
const REST = `(async () => {
  let same = 0, was = "";
  while (same < 4) {
    await new Promise(requestAnimationFrame);
    const e = window.p, now = e ? [innerWidth, innerHeight, ...[e, ...e.querySelectorAll("canvas, .pv, .pv-table")].map((x) => { const r = x.getBoundingClientRect(); return [r.x, r.y, r.width, r.height, x.scrollTop, x.scrollLeft]; })].join() : "";
    const quiet = !window.hiding && (e?.view?.still ?? true) && [...(e?.querySelectorAll(".pv-table .r") ?? [])].every((x) => x.children.length)
      && !document.getAnimations().some((a) => a.playState === "running" && a.effect.getComputedTiming().endTime !== Infinity);
    same = quiet && now === was ? same + 1 : 0;
    was = now;
  }
})()`;
// a file too large to hand to every page goes to those that show it
const LARGE = 100_000;

async function open(at, more = "") {
  const p = await page(b, { ...at, script: SCRIPT + more }), has = new Set();
  await p.open(site.url);
  // as the app gives them: base64
  p.give = async (...names) => {
    const all = names.filter((n) => made[n] && !has.has(n));
    for (const n of all) has.add(n);
    if (all.length) await p.run(`Object.assign(window.made ??= {}, ${JSON.stringify(Object.fromEntries(all.map((n) => [n, made[n].toString("base64")])))}), 0`);
  };
  await p.give(...Object.keys(made).filter((n) => made[n].length < LARGE));
  p.rest = () => p.run(REST);
  p.show = async (...names) => { await p.give(...names); await p.run(`window.show(${names.map((n) => JSON.stringify(n)).join()})`); await p.until("['done', 'plain'].includes(window.p.dataset.state)", names.join()); await p.rest(); };
  p.size = async (w, h) => { await p.resize(w, h); await p.until(`innerWidth === ${w} && innerHeight === ${h}`, `a window of ${w}x${h}`); await p.rest(); };
  p.keep = async (name) => { await p.until("p.view?.still ?? true", "the whole is drawn"); const s = await p.shot(); if (pictures) await writeFile(join(pictures, `${name}.png`), s); return pixels(s); };
  return p;
}
// The parts are looked at side by side, one for each of the machine's
// processors. A page goes on to the next part that wants a window like its
const jobs = [], took = [];
const job = (name, at, does, more = "") => jobs.push({ name, at, does, more, like: JSON.stringify([at, more]) });
async function all() {
  const next = async () => {
    for (let p = null, like = ""; jobs.length;) {
      const same = jobs.findIndex((j) => j.like === like), one = jobs.splice(Math.max(0, same), 1)[0], from = performance.now();
      try {
        if (same < 0) { await p?.close(); p = null; p = await open(one.at, one.more); like = one.like; } else await p.size(one.at.width, one.at.height);
        await one.does(p);
      } catch (e) { hold(false, `${one.name}: ${e.stack ?? e}`); like = ""; }
      took.push([performance.now() - from, one.name]);
    }
  };
  // those with a wait of seconds in the app itself first: the others go by meanwhile
  jobs.sort((a, z) => /^(lost|a late|a drawing that)/.test(z.name) - /^(lost|a late|a drawing that)/.test(a.name));
  await Promise.all(Array.from({ length: availableParallelism() }, next));
}
// how much of the picture is of this kind of colour
const share = ({ step, out }, like) => { let n = 0; for (let i = 0; i < out.length; i += step) if (like(out[i], out[i + 1], out[i + 2])) n++; return (n * step) / out.length; };
const BLUE = (r, g, bl) => bl > r + 60 && bl > g + 25, RED = (r, g) => r > g + 70, GREEN = (r, g) => g > r + 35, YELLOW = (r, g, bl) => r > 200 && g > 160 && bl < 90, GREY = (r, g, bl) => Math.abs(r - bl) < 25 && r > 120 && r < 225;

const copper = (r, g, bl) => r > 150 && g < 90 && bl < 90;
for (const [width, height, coarse] of [[1100, 800, false], [390, 844, true]]) {
  const at = `at ${width}x${height}`, piece = (name, does) => job(`${name} ${at}`, { width, height, coarse }, (p) => does(p, (t) => p.run(`[...document.querySelectorAll("c-preview [role=tab]")].find((b) => b.textContent === ${JSON.stringify(t)}).click()`)));
  piece("solids", async (p, tab) => {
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
  });
  piece("pictures", async (p, tab) => {
  // pictures: seen through where they are clear, both ways of looking at a change
  await p.show("board.png");
  hold(await p.run("p.querySelector('.size').textContent") === "300 × 200", `a picture's size ${at}`);
  const alone = await p.keep(`picture-${width}`);
  hold(share(alone, GREEN) > 0.02 && share(alone, RED) > 0.005, `the picture is drawn ${at}`);
  await p.show("board.png", "board2.png");
  hold(share(await p.keep(`pictures-${width}`), RED) > 0.008, `both pictures are drawn ${at}`);
  await tab("Swipe");
  await p.rest();
  const half = share(await p.keep(`swipe-${width}`), YELLOW);
  await p.run("p.querySelector('.swipe').focus()");
  await p.key("Home", 36);
  await p.run("document.activeElement.blur()"); // the mark of the focus is yellow too
  await p.rest();
  hold(half > 0.002 && share(await p.keep(`swiped-${width}`), YELLOW) > 0.002, `the picture after is right of the divider ${at}`);
  await p.run("p.querySelector('.swipe').focus()");
  await p.key("End", 35);
  await p.run("document.activeElement.blur()"); // the mark of the focus is yellow too
  await p.rest();
  hold(share(await p.keep(`swiped-back-${width}`), YELLOW) < 0.0005, `and the one before left of it ${at}`);
  await tab("Overlay");
  await p.rest();
  await p.keep(`faded-${width}`);
  });
  piece("drawings", async (p) => {
  await p.show("flower.svg", "flower2.svg");
  await p.keep(`drawings-${width}`);
  await p.show("flower.svg");
  await p.run("p.view.closer(6, p.clientWidth / 2, 150)");
  await p.rest();
  await p.keep(`drawing-${width}`);
  await p.show("script.svg");
  hold(share(await p.keep(`script-${width}`), RED) > 0.05 && await p.run("window.ran === undefined && !p.querySelector('svg, script, image') && !performance.getEntriesByType('resource').some((r) => r.name.includes('fetched'))"), `an SVG runs and fetches nothing ${at}`);
  for (const [name, why] of [["bomb.svg", "This drawing is too complex to be shown here."], ["page.svg", "This drawing holds parts that can't be shown safely."], ["bomb.png", "This picture is too large to be shown here."], ["cut.png", "This picture is damaged, or can't be shown safely."], ["empty.csv", "This table is empty."]]) {
    await p.show(name);
    hold(await p.run("p.innerText") === `${why}\nthe text of ${name}`, `${name} says why and shows its text ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  }
  });
  piece("AVIF", async (p) => {
  // an AVIF, written anew, with what is clear in it clear
  await p.show("clear.avif");
  const clear = await p.keep(`clear-${width}`), field = (24 * 16) / (width * height); // each of its four fields
  hold(await p.run("p.dataset.state") === "done" && share(clear, RED) > field * 0.8 && share(clear, (r, g, bl) => bl > 170 && r < 80) > field * 1.6 && share(clear, (r, g, bl) => g > 140 && r < 80 && bl < 110) === 0, `an AVIF is drawn ${at}: ${await p.run("p.innerText")}`);
  // none that can be drawn, nor read as text: the file itself to keep
  await p.show("photo.avif");
  hold(await p.run("p.innerText.replace(/\\s+/g, ' ').trim()") === "This isn't a kind of picture that can be shown here. Download", `what is no AVIF is not shown ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  await p.keep(`avif-${width}`);
  await p.run(`window.saved = null, window.realUrl = URL.createObjectURL, URL.createObjectURL = (b) => { URL.createObjectURL = realUrl; window.blob = b; return URL.createObjectURL(b); }, HTMLAnchorElement.prototype.click = function () { delete HTMLAnchorElement.prototype.click; blob.text().then((t) => { saved = this.download + ": " + t; }); }, (p.querySelector("c-button button") ?? p.querySelector("c-button")).click()`);
  await p.until("saved", "the file is handed over to be saved");
  hold(await p.run("saved") === "photo.avif: not looked at", `it can be saved ${at}: ${await p.run("saved")}`);
  });
  piece("tables", async (p, tab) => {
  // tables
  const rows = () => p.run("JSON.stringify([...p.querySelectorAll('.r:not(.top)')].map((r) => [r.className, ...[...r.children].map((c) => c.textContent)].join('|')))").then(JSON.parse);
  const filled = (what) => p.until("p.querySelectorAll('.r:not(.top)').length && [...p.querySelectorAll('.r')].every((r) => r.children.length)", what);
  await p.show("stock.csv");
  await filled("the table's cells");
  await p.keep(`table-${width}`);
  hold(await p.run("p.querySelector('.size').textContent") === "5,000 rows, 5 columns", `a table's size ${at}`);
  hold((await rows())[1].startsWith('r|2|2|Nut 1/4" hex|74|0.26'), `a table's cells ${at}: ${(await rows())[1]}`);
  await p.run("p.querySelector('.pv-table').scrollTop = 1e9");
  await p.rest();
  await filled("the last rows");
  hold((await rows()).at(-1).startsWith("r|5000|5000|"), `its last row ${at}: ${(await rows()).at(-1)}`);
  hold(await p.run("p.querySelectorAll('.c').length") < 1300, `only the cells in view are on the page ${at}`);
  await p.show("wide.csv");
  await p.run("p.querySelector('.pv-table').scrollLeft = 1e9");
  await p.rest();
  await filled("the last columns");
  hold((await rows())[1].endsWith("|798"), `its last column ${at}: ${(await rows())[1].slice(-40)}`);
  await p.show("alike.csv", "alike2.csv");
  await filled("the one change");
  hold(await p.run("p.querySelector('.size').textContent") === "1 row changed" && (await rows()).some((r) => r.includes("3BU97C06") && r.includes("HZ84R7N4")), `a changed part number is seen ${at}: ${(await rows()).join("  ")}`);
  await p.show("stock.csv", "stock2.csv");
  await filled("the changes");
  await p.keep(`changes-${width}`);
  hold(await p.run("p.querySelector('.size').textContent") === "5 rows changed, 1 added, 2 removed", `what changed ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  const changes = await rows();
  // a phone has no room for the price without a move to the side
  hold((coarse || changes.some((r) => /^r\|7\|.*\|0\.911\.82/.test(r))) && changes.some((r) => r.startsWith("r gone|40|")), `by cell ${at}: ${changes.slice(0, 14).join("  ")}`);
  hold(await p.run("[...p.querySelectorAll('.num')].every((c) => c.scrollWidth <= c.clientWidth)"), `a number is seen whole ${at}: ${await p.run("[...p.querySelectorAll('.num')].filter((c) => c.scrollWidth > c.clientWidth).slice(0, 6).map((c) => [c.textContent, c.scrollWidth, c.clientWidth].join(' ')).join('; ')")}`);
  hold(await p.run("[...p.querySelectorAll('.is')].every((c) => c.scrollWidth <= c.clientWidth)"), `a changed cell is seen whole ${at}`);
  await tab("All rows");
  await p.rest();
  await filled("all rows");
  hold((await rows())[0].startsWith("r|1|1|"), `all rows ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no table is wider than the window ${at}`);
  });
  piece("spreadsheets", async (p, tab) => {
  const cell = (r, c) => p.run(`(() => { const at = (q, up) => [...p.querySelectorAll('.pane' + q + ' > .h')].find((h) => h.textContent === up)?.getBoundingClientRect(), y = at('.side:not(.up)', '${r}') ?? at('.up.side', '${r}'), x = at('.up:not(.side)', '${c}') ?? at('.up.side', '${c}'); return x && y ? [...p.querySelectorAll('.c')].filter((e) => { const b = e.getBoundingClientRect(); return Math.abs(b.left - x.left) < 2 && Math.abs(b.top - y.top) < 2; }).map((e) => e.innerText).find(Boolean) ?? '' : 'not in view'; })()`);
  await p.show("budget.xlsx");
  const seen = await p.keep(`sheet-${width}`);
  hold(await p.run("p.querySelector('.size').textContent") === "61 rows, 7 columns. Not shown: a hidden sheet", `a sheet's size, and what of the file isn't shown ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(await cell(2, "A") === "Rent" && await cell(2, "B") === "1-Jan-26" && await cell(2, "C") === "$1,250.00", `days and dollars as Excel writes them ${at}: ${[await cell(2, "A"), await cell(2, "B"), await cell(2, "C")]}`);
  hold(share(seen, BLUE) > 0.01, `the heads are white on blue ${at}`);
  hold(await p.run("[...p.querySelectorAll('.pv-sheets [role=tab]')].map((t) => t.textContent).join()") === "Budget,Merged", `its sheets are tabs, a hidden one is none ${at}`);
  await p.run("p.querySelector('.over').scrollTop = 1e9, p.querySelector('.over').scrollLeft = 1e9");
  await p.rest();
  hold(await cell(1, "A") === "Item" && await cell(61, "A") === "Savings", `the heads and the first column stand still ${at}: ${[await cell(1, "A"), await cell(61, "A")]}`);
  await p.run("p.querySelector('.over').scrollLeft = 400");
  await p.run("p.querySelector('.over').scrollTop = 0");
  await p.rest();
  hold(await cell(2, "G") === "########".slice(0, (await cell(2, "G")).length) || /^1.*E\+08$|^123456789$/.test(await cell(2, "G")), `a number is whole, shorter or ####, never cut ${at}: ${await cell(2, "G")}`);
  await tab("Merged");
  await p.until("p.view.sheet === 1", "the other sheet");
  await p.rest();
  await p.keep(`merged-${width}`);
  hold(await cell(2, "B") === "Tall and wide" && await cell(3, "A") === "=1+1" && await cell(9, "A") === "#DIV/0!", `cells made one, a text that looks like a formula, an error ${at}`);
  hold(await p.run("(() => { const a = p.querySelector('.c a'), s = a.firstChild; return a.textContent === 'Where it goes' && s.offsetHeight < 24 && s.scrollWidth <= s.clientWidth + 1 && a.offsetWidth >= s.scrollWidth - 1; })()"), `a link's words are on one line, all of them ${at}`);
  await p.run("p.querySelector('.c a').click()");
  await p.until("document.querySelector('.pv-where')", "where a link leads");
  hold(await p.run("document.querySelector('.pv-where span').textContent") === "https://example.org/budget" && await p.run("p.querySelectorAll('a').length") === 1 && await p.run("window.ran === undefined && !location.hash"), `a link says where it leads and goes nowhere; a script's address is none ${at}`);
  await p.key("Escape", 27);
  await p.show("large.xlsx");
  await p.run("p.querySelector('.over').scrollTop = 1e9");
  await p.rest();
  hold(await cell(60001, "A") === "Savings" && await p.run("p.querySelectorAll('.c').length") < 1300, `the last of 60 000 rows, and only those in view are on the page ${at}: ${await cell(60001, "A")}`);
  await p.show("accounts.ods");
  hold(await cell(2, "A") === "12,50 €" && await cell(4, "B") === "50%", `an OpenDocument sheet ${at}`);
  await p.show("budget.xlsx", "budget2.xlsx");
  const after = await cell(2, "C");
  await tab("Before");
  await p.until("p.view.still", "the sheet before");
  await p.rest();
  hold(after === "$1,300.00" && await cell(2, "C") === "$1,250.00", `a sheet before and after ${at}: ${after}, ${await cell(2, "C")}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no sheet is wider than the window ${at}`);
  await p.show("cut.xlsx");
  hold(await p.run("p.innerText") === "This file's package is damaged.\nthe text of cut.xlsx", `a damaged spreadsheet says so ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  });
  // the app ended with changes not saved, in the middle of a cell: both are here again
  piece("changes brought back", async (p) => {
  await p.run(`(${APP})()`);
  await p.run(`window.back = { file: null, sheets: { Budget: [[4, 1, "brought back", 0, 0]] }, at: null, styles: [], undo: true, redo: false, unsaved: true, stale: 0, kept: 0, short: false, moved: false, beside: false, unkept: null, typing: { sheet: "Budget", row: 2, column: 1, text: "half a wo" } }, window.back.file = window.made["budget.xlsx"], 0`);
  await p.show("budget.xlsx");
  await p.until("p.querySelector('.room > textarea') && !p.querySelector('.room > textarea').hidden", "the cell that was being typed in is open");
  await p.rest();
  await p.keep(`cell-back-${width}`);
  hold(await p.run("p.querySelector('.room > textarea').value === 'half a wo' && document.activeElement === p.querySelector('.room > textarea') && p.querySelector('.pv-line .name').textContent") === "B3", `with what was typed ${at}`);
  hold(await p.run("p.querySelector('.pv-line-said').textContent.startsWith('What you did here last time is back, and not saved yet.')") && await p.run("p.querySelector('.over').textContent.includes('brought back')"), `what was done is there, and it is said ${at}`);
  // left it is asked about; with the app at its end nothing is lost
  hold(await p.run("p.holds() && !p.holds(true)"), `it is kept, and not saved ${at}`);
  await p.key("r", 82, "r");
  hold(await p.run("p.holds(true)"), `a letter the app does not have yet is waited for ${at}`);
  await p.run("p.flush()");
  hold(await p.run("!p.holds(true) && JSON.stringify(window.asked.findLast((a) => a.do === 'typing'))") === '{"do":"typing","sheet":"Budget","row":2,"column":1,"text":"half a wor","session":7}', `and goes at once when the app ends ${at}`);
  await p.key("d", 68, "d");
  await p.until("window.asked.findLast((a) => a.do === 'typing').text === 'half a word'", "each goes by itself after a moment");
  // a disk that is full takes nothing back, and it is said
  await p.run("window.full = 'no space left on this device', 0");
  await p.key("s", 83, "s");
  await p.until("p.querySelector('.pv-line-said').textContent.startsWith('If the app closes now, what is not saved is lost: no space left on this device.')", "that it can't be kept");
  hold(await p.run("p.holds(true)"), `then the end of the app is asked about ${at}`);
  await p.run("window.full = null, 0");
  await p.key("Enter", 13);
  await p.until("p.view.still && window.asked.at(-1).do === 'look'", "typed");
  hold(await p.run("JSON.stringify([window.asked.find((a) => a.do === 'set').cells, window.asked.findLast((a) => a.do === 'typing').text])") === '[[[2,1,"half a words"]],null]', `once in the cell it is half typed no more ${at}`);
  hold(await p.run("p.holds() && !p.holds(true)"), `the change itself is kept ${at}`);
  await p.run("p.discard(), p.end()");
  await p.until("window.asked.at(-1).do === 'close'", "left");
  hold(await p.run("window.asked.slice(-2).map((a) => a.do).join()") === "discard,close", `let go of, it is kept no more ${at}`);
  // the version they were done on is out of reach: it is said that they wait, and the file can be changed
  await p.run(`(${APP})()`);
  await p.run("window.back = { waits: true }, 0");
  await p.show("budget2.xlsx");
  await p.until("p.querySelector('.pv-line-said').textContent.startsWith('What you did here last time is kept, but')", "that they wait");
  hold(await p.run("!p.holds() && p.querySelector('.pv-tools c-button').disabled"), `nothing of it is there to be saved ${at}`);
  await p.run("p.querySelector('.over').focus()");
  await p.key("ArrowDown", 40);
  await p.until("p.querySelector('.pv-line .name').textContent !== '' && !p.querySelector('.pv-line textarea').readOnly", "a cell chosen");
  await p.key("z", 90, "z");
  await p.key("Enter", 13);
  await p.until("window.asked.some((a) => a.do === 'set') && p.holds()", "a cell typed meanwhile");
  await p.run("p.discard(), p.end()");
  });
  piece("sheets changed", async (p, tab) => {
  await p.run(`(${APP})()`);
  await p.show("budget.xlsx");
  await p.until("window.asked.length", "what is kept asked for");
  const names = () => p.run("[...p.querySelectorAll('.pv-sheets [role=tab]')].map((t) => (t.ariaSelected === 'true' ? '*' : '') + t.textContent).join()");
  const sheets = "[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Sheets')";
  const pick = async (l) => { await p.until("document.querySelector('.c-menu')", "a menu"); await p.run(`[...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === '${l}').click()`); };
  const press_on = (t) => p.run(`(() => { const b = [...p.querySelectorAll('.pv-sheets [role=tab]')].find((x) => x.textContent === '${t}'), r = b.getBoundingClientRect(); b.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: r.left + 4, clientY: r.top + 4 })); })()`);
  const now = async (want, what) => { await p.until(`p.view.still && [...p.querySelectorAll('.pv-sheets [role=tab]')].map((t) => (t.ariaSelected === 'true' ? '*' : '') + t.textContent).join() === '${want}'`, what); await p.rest(); hold(await names() === want && !(await p.run("p.querySelector('.pv-line-said').textContent")), `${what} ${at}: ${await names()}`); };
  await p.run("p.querySelector('.over').scrollTop = 300, 0");
  await p.run("p.querySelector('[aria-label=\"Add sheet\"]').click()");
  await now("Budget,Merged,*Sheet1", "a sheet put in is last and shown");
  await p.keep(`tabs-${width}`);
  hold(await p.run("p.querySelector('.pv-line .name').textContent") === "A1" && await p.run("!p.querySelector('.over').textContent.includes('Rent')"), `its first cell is chosen ${at}`);
  hold(await p.run("(() => { const a = p.querySelector('[aria-label=\"Add sheet\"]').getBoundingClientRect(); return a.width > 0 && a.right <= innerWidth && a.bottom <= innerHeight; })()"), `there is room for another ${at}`);
  await p.run(`${sheets}.click()`);
  await pick("Rename…");
  await p.until("document.querySelector('.c-popover input')", "its name asked for");
  await p.rest();
  await p.keep(`tab-name-${width}`);
  const named = (t) => p.run(`(() => { const f = document.querySelector('.c-popover input'); f.value = '${t}'; f.dispatchEvent(new Event('input', { bubbles: true })); f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()`);
  hold(await p.run("document.querySelector('.c-popover input').value") === "Sheet1", `the name it has stands there ${at}`);
  await named("Budget");
  await p.until("p.view.still && p.querySelector('.pv-line-said').textContent.includes('of that name already')", "a name there is already is refused");
  hold(await names() === "Budget,Merged,*Sheet1", `nothing is changed then ${at}`);
  await p.run(`${sheets}.click()`);
  await pick("Rename…");
  await p.until("document.querySelector('.c-popover input')", "its name asked for again");
  await named(" Plan ");
  await now("Budget,Merged,*Plan", "it has the name");
  await press_on("Plan");
  await p.until("document.querySelector('.c-menu')", "what a tab offers");
  hold(await p.run("[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent + (b.disabled ? '-' : '')).join()") === "Add sheet,Rename…,Move left,Move right-,Delete sheet", `the last goes no further right ${at}`);
  await pick("Move left");
  await now("Budget,*Plan,Merged", "it is moved");
  await tab("Budget");
  await p.until("p.view.sheet === 0 && p.view.still", "the first");
  hold(await p.run("Math.round(p.querySelector('.over').scrollTop)") === 300, `a sheet is where it was left ${at}`);
  // one that is not looked at
  await press_on("Plan");
  await pick("Delete sheet");
  await now("Budget,*Merged", "it is gone, and the next one shown");
  await p.run("p.querySelector('[aria-label=Undo]').click()");
  await now("Budget,*Plan,Merged", "undo brings it back");
  const asked = await p.run("window.asked.filter((a) => ['add', 'rename', 'move', 'delete'].includes(a.do)).map(({ now, session, ...a }) => (typeof now === 'number' && session === 7 ? JSON.stringify(a) : 'bad')).join(' ')");
  hold(asked === '{"do":"add","sheet":"Merged"} {"do":"rename","sheet":"Sheet1","name":"Budget"} {"do":"rename","sheet":"Sheet1","name":"Plan"} {"do":"move","sheet":"Plan","before":"Merged"} {"do":"delete","sheet":"Plan"}', `each is asked for by its name ${at}: ${asked}`);
  // (what is not saved is kept for the file, and would be there in the next part)
  await p.run("p.discard(), p.end()");
  });
  // a chart over the cells: it says its numbers, goes with the sheet, and is another once a cell is
  piece("a chart on a sheet", async (p) => {
  await p.run(`(${APP})()`);
  await p.show("charted.xlsx");
  await p.until("p.view.still", "the sheet");
  hold(!(await p.run("p.querySelector('.size')?.textContent ?? document.querySelector('.size')?.textContent ?? ''")).includes("chart"), `it is not said to be left out ${at}`);
  await p.run(`p.querySelector('.over').scrollLeft = ${width < 600 ? 540 : 420}`);
  await p.until("p.view.still && p.querySelector('.chart canvas')", `the chart ${at}`);
  await p.rest();
  await p.keep(`sheet-chart-${width}`);
  hold(await p.run("p.querySelector('.chart').getAttribute('aria-label')") === "Chart: Where it goes. Amount", `it has a name ${at}: ${await p.run("p.querySelector('.chart').getAttribute('aria-label')")}`);
  // how many of its dots are the blue of the bars, and where the first one stands
  const blue = () => p.run("(() => { const c = p.querySelector('.chart canvas'), d = c.getContext('2d').getImageData(0, 0, c.width, c.height).data; let n = 0, x = 0, y = 0; for (let i = 0; i < d.length; i += 4) if (d[i] === 68 && d[i + 1] === 114 && d[i + 2] === 196) { if (!n) { x = (i / 4) % c.width; y = Math.floor(i / 4 / c.width); } n++; } const b = c.getBoundingClientRect(); return [n, b.left + (x + 4) * b.width / c.width, b.top + (y + 6) * b.height / c.height]; })()");
  const [had, x, y] = await blue();
  hold(had > 500, `bars are drawn ${at}: ${had}`);
  // (only a picture of WebKit's screen shows this fault; what keeps it away is held here)
  hold(await p.run("p.querySelector('.chart canvas').getContext('2d').getContextAttributes().willReadFrequently"), `a chart is drawn in memory, or WebKitGTK leaves it blank ${at}`);
  if (coarse) await p.tap(x, y); else await p.move(x, y);
  await p.until("!p.querySelector('.chart .say').hidden", `the bar says its number ${at}`);
  hold(await p.run("p.querySelector('.chart .say').textContent") === "Rent, Amount: $1,250.00", `the number as its cell writes it ${at}: ${await p.run("p.querySelector('.chart .say').textContent")}`);
  // C2 is chosen and typed in
  await p.run("(() => { const o = p.querySelector('.over'); o.scrollLeft = 0; o.focus(); })()");
  await p.rest();
  await p.run("(() => { const o = p.querySelector('.over'), c = [...o.querySelectorAll('.c')].find((e) => e.innerText === '$1,250.00').getBoundingClientRect(); o.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, pointerType: 'pen', button: 0, clientX: c.left + 9, clientY: c.top + 9 })); })()");
  await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'C2' && !p.querySelector('.pv-line textarea').readOnly", `C2 chosen ${at}`);
  await p.run("(() => { const t = p.querySelector('.pv-line textarea'); t.focus(); t.value = '4000'; t.dispatchEvent(new Event('input', { bubbles: true })); t.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()");
  await p.until("p.holds() && p.view.still", `it is changed ${at}`);
  await p.run(`p.querySelector('.over').scrollLeft = ${width < 600 ? 540 : 420}`);
  await p.rest();
  await p.until("p.view.still", "drawn");
  const [then] = await blue();
  hold(then < had * 0.75, `the other bars are lower beside one of 4,000 ${at}: ${had}, ${then}`);
  await p.keep(`sheet-chart-changed-${width}`);
  await p.run("p.discard(), p.end()");
  });
  // cells made one and apart again; rows and columns that stand still
  piece("cells merged, rows frozen", async (p) => {
  await p.run(`(${APP})()`);
  await p.show("budget.xlsx");
  const open_ = async (button) => { await p.run(`[...p.querySelectorAll('.pv-looks c-button')].find((b) => b.label === '${button}').querySelector('button').click()`); await p.until("document.querySelector('[role=menuitem]')", `the menu ${at}`); return p.run("[...document.querySelectorAll('[role=menuitem]')].map((e) => e.innerText.trim()).join()"); };
  const pick = (name) => p.run(`[...document.querySelectorAll('[role=menuitem]')].find((e) => e.innerText.trim() === '${name}').click()`);
  const asked = (what) => p.run(`JSON.stringify(window.asked.filter((a) => a.do === '${what}').at(-1) ?? null)`).then(JSON.parse), name = () => p.run("p.querySelector('.pv-line .name').textContent"), says = () => p.run("p.querySelector('.pv-line-said').textContent");
  // to C3, and to D4 from there
  const keys = (more = "") => p.run(`(() => { const o = p.querySelector('.over'), k = (key, more) => o.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more })); o.focus(); k("Home", { ctrlKey: true }); k("ArrowDown"); k("ArrowDown"); k("ArrowRight"); k("ArrowRight"); ${more} })()`);
  await p.run("p.querySelector('.over').focus()");
  await p.key("ArrowDown", 40);
  await p.until("p.querySelector('.pv-line .name').textContent !== ''", `a cell chosen ${at}`);
  await keys();
  hold(await name() === "C3", `C3 is chosen ${at}: ${await name()}`);
  hold(await open_("Merge") === "Choose more than one cell first", `one cell can't be merged ${at}`);
  await p.key("Escape", 27);
  await keys('k("ArrowRight", { shiftKey: true }); k("ArrowDown", { shiftKey: true });');
  hold(await open_("Merge") === "Merge and center,Merge cells,Merge each row", `what several can be ${at}`);
  await pick("Merge and center");
  await p.until("p.view.still && window.asked.some((a) => a.do === 'merge')", `merged ${at}`);
  await p.rest();
  const first = await asked("merge");
  hold(first.area.join() === "2,2,3,3" && first.how === "center" && await name() === "C3" && (await says()).includes("What was in 3 other cells is gone. Undo brings it back."), `they are one, and what is gone is said ${at}: ${JSON.stringify(first)} ${await name()} ${await says()}`);
  const cur = await p.run("(() => { const e = p.querySelector('.cur').getBoundingClientRect(); return e.height; })()");
  hold(cur > 36, `it is as high as both rows ${at}: ${cur}`);
  await p.keep(`sheet-merged-${width}`);
  hold(await open_("Merge") === "Unmerge", `one of them can be taken apart ${at}`);
  await pick("Unmerge");
  await p.until("p.view.still && window.asked.at(-1).how === 'apart' || window.asked.some((a) => a.how === 'apart')", `apart ${at}`);
  await p.rest();
  hold((await asked("merge")).area.join() === "2,2,3,3" && !(await says()).includes("is gone"), `all of it is asked for ${at}: ${JSON.stringify(await asked("merge"))}`);
  // rows above and columns left of a cell
  await keys('k("ArrowDown");');
  hold((await open_("Rows and columns")).endsWith("Freeze first row,Freeze first column,Freeze above and left of C4,Unfreeze"), `what can stand still ${at}`);
  await pick("Freeze above and left of C4");
  await p.until("p.view.still && window.asked.some((a) => a.do === 'freeze')", `frozen ${at}`);
  await p.rest();
  const still = await asked("freeze"), panes = await p.run("[...p.querySelectorAll('.pane.up.side .h')].map((e) => e.textContent).join()");
  // two columns take most of a phone's window: said, as nothing would be left to scroll
  hold(still.rows === 3 && still.columns === 2 && (width > 600 ? panes.includes("A,B") && panes.includes("3") && !(await says()).includes("too small") : (await says()).includes("too small")), `they stand still ${at}: ${JSON.stringify(still)} ${panes} ${await says()}`);
  await p.keep(`sheet-frozen-${width}`);
  await open_("Rows and columns");
  await pick("Unfreeze");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'freeze').length === 2", `loose ${at}`);
  await p.rest();
  const loose = await asked("freeze");
  hold(loose.rows === 0 && loose.columns === 0 && !(await open_("Rows and columns")).includes("Unfreeze"), `none stand still ${at}`);
  await p.key("Escape", 27);
  await p.run("p.discard(), p.end()");
  });
  // one made of the cells chosen, moved, sized, taken out: with the mouse, a finger and the keys
  piece("charts made and moved", async (p) => {
  await p.run(`(${APP})()`);
  await p.show("budget.xlsx");
  const items = () => p.run("[...document.querySelectorAll('[role=menuitem]')].map((e) => e.innerText.trim()).join()");
  const menu = async (name) => { await p.run("[...p.querySelectorAll('.pv-looks c-button')].find((b) => b.label === 'Chart').querySelector('button').click()"); await p.until("document.querySelector('[role=menuitem]')", `the menu ${at}`); const all = await items(); if (name) await p.run(`[...document.querySelectorAll('[role=menuitem]')].find((e) => e.innerText.trim() === '${name}').click()`); return all; };
  const asked = () => p.run("JSON.stringify(window.asked.filter((a) => a.do.startsWith('chart')).at(-1) ?? null)").then(JSON.parse), many = () => p.run("window.asked.filter((a) => a.do.startsWith('chart')).length");
  const still = () => p.until("p.view.still && p.holds() !== null && !p.holds(true)", "drawn"), box = () => p.run("(() => { const b = p.querySelector('.chart').getBoundingClientRect(); return [b.left, b.top, b.width, b.height].map(Math.round); })()");
  const within = () => p.run("p.querySelector('.chart').getBoundingClientRect().top - p.querySelector('.over').getBoundingClientRect().top").then(Math.round); // (a line of words above the sheet pushes both down)
  const on = () => p.run("Boolean(p.querySelector('.chart.on'))"), over = "p.querySelector('.over')";
  hold(await p.run("[...p.querySelectorAll('.pv-looks c-button')].find((b) => b.label === 'Chart').disabled"), `no chart of nothing ${at}`);
  // A1 to C5 chosen
  await p.run(`(() => { const o = ${over}; o.focus(); })()`);
  await p.key("ArrowDown", 40);
  await p.until("p.querySelector('.pv-line .name').textContent !== ''", `a cell chosen ${at}`);
  await p.run(`(() => { const o = ${over}, k = (key, shiftKey) => o.dispatchEvent(new KeyboardEvent("keydown", { key, shiftKey, ctrlKey: key === "Home", bubbles: true, cancelable: true })); k("Home"); for (let i = 0; i < 4; i++) k("ArrowDown", true); k("ArrowRight", true); k("ArrowRight", true); })()`);
  await p.until("p.querySelector('.pv-line .name').textContent === 'A1:C5'", `A1 to C5 ${at}`);
  hold(await menu("Columns") === "Columns,Bars,Lines,Area,Pie,Doughnut,Scatter", `every kind is offered ${at}`);
  await p.until("p.querySelector('.chart.on')", `it is made and chosen ${at}`);
  await still();
  const { place: put, area, kind, sheet } = await asked();
  hold(area.join() === "0,0,4,2" && kind === "columns" && sheet === "Budget" && put.every((n) => n >= 0) && put[0] < put[4] && put[2] < put[6], `it is asked for beside its cells ${at}: ${JSON.stringify([area, kind, put])}`);
  await p.rest();
  await p.keep(`sheet-chart-made-${width}`);
  hold(await p.run("p.querySelector('.pv-line .name').textContent === 'Chart' && p.querySelector('.pv-line textarea').readOnly && !p.querySelector('.cur')"), `no cell is chosen with it ${at}`);
  // dragged by its middle, then by a corner
  await menu("Select next chart");
  await still();
  await p.rest();
  const drag = async (from, by) => {
    const [x, y] = from;
    const to = [1, 2, 3].map((i) => [x + (by[0] * i) / 3, y + (by[1] * i) / 3]);
    if (coarse) {
      await p.send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] });
      for (const [x, y] of to) await p.send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: [{ x, y }] });
      await p.send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
      return;
    }
    const mouse = (type, [x, y], more) => p.send("Input.dispatchMouseEvent", { type, x, y, button: "left", clickCount: type === "mouseMoved" ? 0 : 1, ...more });
    await mouse("mouseMoved", from, { button: "none" });
    await mouse("mousePressed", from);
    for (const t of to) await mouse("mouseMoved", t, { buttons: 1 });
    await mouse("mouseReleased", to[2]);
  };
  const was = await box(), view = await p.run(`(() => { const b = ${over}.getBoundingClientRect(); return [b.left, b.top, b.right, b.bottom]; })()`), mid = [Math.max(was[0] + 20, view[0] + 160), Math.min(was[1] + 60, view[3] - 90)];
  await drag(mid, [-20, 40]);
  await p.until("window.asked.at(-1).do === 'look' || window.asked.some((a) => a.do === 'chartPut')", `it is put elsewhere ${at}`);
  const moved = await asked();
  await still();
  hold(moved.do === "chartPut" && moved.chart === "c0" && moved.place[2] > 2, `where it was let go ${at}: ${JSON.stringify(moved)}`);
  await p.until("p.querySelector('.chart.on')", `it stays chosen ${at}`);
  await p.rest();
  // the keys: moved twice is asked once; Escape takes the third back
  const n = await many(), then = await box();
  await p.run(`${over}.focus({ preventScroll: true })`);
  await p.key("ArrowUp", 38);
  await p.key("ArrowUp", 38);
  await p.run("new Promise((f) => requestAnimationFrame(() => requestAnimationFrame(f)))");
  const up = await box();
  hold(up[1] === then[1] - 20, `the arrows move it at once ${at}: ${then}, ${up}`);
  await p.until(`window.asked.filter((a) => a.do.startsWith('chart')).length === ${n + 1}`, `and it is asked for once they rest ${at}`);
  await still();
  await p.rest();
  await p.run(`(() => { const o = ${over}, k = (key, shiftKey) => o.dispatchEvent(new KeyboardEvent("keydown", { key, shiftKey, bubbles: true, cancelable: true })); k("ArrowRight", true); k("Escape"); })()`);
  await p.rest();
  hold((await box()).join() === then.join() && await many() === n + 1 && await on(), `Escape takes a move back, not the chart ${at}: ${await box()}, ${then}`);
  // one that is refused stands where it stood
  const stood = await within();
  await p.run("window.fails = true");
  await p.key("ArrowDown", 40);
  await p.until("p.querySelector('.pv-line-said').textContent.includes('protected')", `why it can't be ${at}`);
  await p.run("window.fails = false");
  await p.rest();
  hold(await within() === stood, `it is where it was ${at}: ${await within()}, ${stood}`);
  // its kind is ticked, and picking it again asks for nothing; another is asked for
  const kinds = () => p.run("JSON.stringify([...document.querySelectorAll('[role=menuitemradio]')].map((e) => [e.innerText.trim(), e.ariaChecked]))").then(JSON.parse), ticked = async () => { await menu(); return (await kinds()).filter(([, on]) => on === "true").map(([k]) => k).join(); };
  const kind_ = (name) => p.run(`[...document.querySelectorAll('[role=menuitemradio]')].find((e) => e.innerText.trim() === '${name}').click()`), asks = await many();
  hold(await ticked() === "Columns" && (await kinds()).map(([k]) => k).join() === "Columns,Bars,Lines,Area,Pie,Doughnut,Scatter", `what it is drawn as is ticked ${at}`);
  await kind_("Columns");
  await p.rest();
  hold(await many() === asks && await on(), `the kind it is asks for nothing ${at}`);
  await menu();
  await kind_("Lines");
  await p.until(`window.asked.filter((a) => a.do === 'chartKind').length === 1`, `another kind ${at}`);
  await still();
  await p.rest();
  const other = await asked();
  hold(other.chart === "c0" && other.kind === "lines" && await on() && await ticked() === "Lines", `it is drawn so and stays chosen ${at}`);
  // its title: the one it has is there to be changed
  await p.run("[...document.querySelectorAll('[role=menuitem]')].find((e) => e.innerText.trim() === 'Chart title…').click()");
  await p.until("document.querySelector('c-field[label=Title] input, .c-popover input') && document.activeElement.value === 'Where it goes'", `the title it has ${at}`);
  await p.rest();
  await p.keep(`sheet-chart-title-${width}`);
  await p.key("Enter", 13);
  await p.rest();
  hold(await many() === asks + 1 && await on(), `the same title asks for nothing ${at}`);
  await menu("Chart title…");
  await p.until("document.activeElement.value === 'Where it goes'", `once more ${at}`);
  await p.run("(() => { const f = document.activeElement; f.value = ' Rent & food '; f.dispatchEvent(new Event('input', { bubbles: true })); })()");
  await p.key("Enter", 13);
  await p.until("p.view.still && p.querySelector('.chart')?.ariaLabel.includes('Rent & food')", `it is above the chart ${at}`);
  hold((await asked()).text === "Rent & food" && await on(), `as it was typed ${at}`);
  // taken out, and undone
  hold(await menu("Delete chart") === "Select next chart,Chart title…,Delete chart", `with a chart chosen there is no cell to draw ${at}`);
  await p.until("p.view.still && !p.querySelector('.chart')", `it is gone ${at}`);
  hold((await asked()).chart === "c0" && await p.run("p.querySelector('.pv-line .name').textContent") === "", `by its name ${at}`);
  await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("p.view.still && p.querySelector('.chart')", `and back ${at}`);
  // a cell chosen lets go of it; Delete then empties cells, not the chart
  await menu("Select next chart");
  await p.until("p.querySelector('.chart.on')", `chosen from the menu ${at}`);
  await p.rest();
  const deletes = await p.run("window.asked.filter((a) => a.do === 'chartDelete').length");
  await p.run(`(() => { const o = ${over}, k = (key) => o.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true })); k("Escape"); k("Delete"); })()`);
  await p.rest();
  hold(!await on() && await p.run("window.asked.filter((a) => a.do === 'chartDelete').length") === deletes, `let go of, it is not what Delete takes ${at}`);
  await p.run("p.discard(), p.end()");
  });
  piece("notes on cells", async (p) => {
  const words = () => p.run("document.querySelector('.pv-note')?.textContent ?? ''"), over = "p.querySelector('.over')", marks = () => p.run("p.querySelectorAll('.pane > .note').length");
  // only read: the pointer over the cell shows it, or a tap; its corner is marked
  await p.show("noted.xlsx");
  hold(await marks() === 2, `each has its corner ${at}`);
  const spot = (r, c) => p.run(`(() => { const at = (q, up) => [...p.querySelectorAll('.pane' + q + ' > .h')].find((h) => h.textContent === up)?.getBoundingClientRect(), y = at('.side:not(.up)', '${r}') ?? at('.up.side', '${r}'), x = at('.up:not(.side)', '${c}') ?? at('.up.side', '${c}'); return [x.left + Math.min(20, x.width / 2), y.top + y.height / 2]; })()`);
  const point = async (r, c) => { const [x, y] = await spot(r, c); if (coarse) await p.tap(x, y); else await p.send("Input.dispatchMouseEvent", { type: "mouseMoved", x, y, button: "none" }); };
  await point(3, "C");
  await p.until("document.querySelector('.pv-note')?.textContent.includes('Is this right?')", `what it says ${at}`);
  hold((await words()) === "Ann:\nIs this right?" && await p.run("(() => { const b = document.querySelector('.pv-note').getBoundingClientRect(); return b.left >= 0 && b.top >= 0 && b.right <= innerWidth && b.bottom <= innerHeight; })()"), `within the window ${at}`);
  await p.rest();
  await p.keep(`sheet-note-${width}`);
  // a window made narrower meanwhile takes it along
  const inside = "(() => { const b = document.querySelector('.pv-note')?.getBoundingClientRect(); return !b || (b.left >= 0 && b.right <= innerWidth); })()";
  if (!coarse) {
    await p.resize(480, height);
    await p.until("innerWidth === 480", "narrower");
    hold(await p.run(inside), `within a narrower window ${at}`);
    await p.resize(width, height);
    await p.until(`innerWidth === ${width}`, "as it was");
  }
  await point(5, "A");
  await p.until("!document.querySelector('.pv-note')", `it goes with the pointer ${at}`);
  // where cells may be changed: it is shown with the cell chosen, goes as one types, and is written anew
  await p.run(`(${APP})()`);
  await p.run("window.has = 'noted.xlsx'; window.made['mine.xlsx'] = window.made['noted.xlsx']");
  await p.show("mine.xlsx");
  await p.run(`${over}.focus()`);
  const keys = (...all) => p.run(`(() => { const o = ${over}; for (const [key, more] of ${JSON.stringify(all.map((k) => [k].flat()))}) o.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true, cancelable: true, ...more })); })()`);
  await keys("ArrowDown", ["Home", { ctrlKey: true }], "ArrowDown", "ArrowDown", "ArrowRight", "ArrowRight");
  await p.until("p.querySelector('.pv-line .name').textContent === 'C3' && document.querySelector('.pv-note')", `shown with its cell ${at}`);
  await keys("Escape");
  hold(await words() === "" && await p.run("p.querySelector('.pv-line .name').textContent") === "C3", `Escape takes it away, not the choice ${at}`);
  await keys("ArrowDown", "ArrowUp");
  hold((await words()).includes("right?"), `back with its cell ${at}`);
  await keys("ArrowDown");
  hold(await words() === "", `gone with it ${at}`);
  await keys("ArrowUp", ["F2", { shiftKey: true }]);
  await p.until("document.querySelector('.pv-notes textarea') === document.activeElement", `Shift+F2 writes it ${at}`);
  hold(await p.run("document.activeElement.value") === "Ann:\nIs this right?" && await words() === "", `from what it says ${at}`);
  await p.rest();
  await p.keep(`sheet-note-written-${width}`);
  await p.run("(() => { const f = document.activeElement; f.value = 'It is\\n'; f.dispatchEvent(new Event('input', { bubbles: true })); [...document.querySelectorAll('.pv-notes button')].find((b) => b.innerText.trim() === 'Apply').click(); })()");
  await p.until("p.view.still && document.querySelector('.pv-note')?.textContent.includes('It is')", `the new words, its cell still chosen ${at}`);
  const { row, column, text } = await p.run("JSON.stringify(window.asked.filter((a) => a.do === 'note').at(-1))").then(JSON.parse);
  hold(row === 2 && column === 2 && text === "It is\n", `of that cell ${at}`);
  // unchanged asks for nothing; the menu takes it off, and undo brings it back
  const menu = async (name) => { await p.run("[...p.querySelectorAll('.pv-looks c-button')].find((b) => b.label === 'Note').querySelector('button').click()"); await p.until("document.querySelector('[role=menuitem]')", `the menu ${at}`); const all = await p.run("[...document.querySelectorAll('[role=menuitem] .words')].map((e) => e.innerText.trim()).join()"); await p.run(`[...document.querySelectorAll('[role=menuitem]')].find((e) => e.innerText.includes('${name}')).click()`); return all; };
  await menu("Edit note…");
  await p.until("document.querySelector('.pv-notes textarea') === document.activeElement", `once more ${at}`);
  await p.run("document.activeElement.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', ctrlKey: true, bubbles: true, cancelable: true }))");
  await p.until("!document.querySelector('.pv-notes')", `Ctrl+Enter is done ${at}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'note').length") === 1, `the same words ask for nothing ${at}`);
  hold(await menu("Delete note") === "Edit note…,Delete note", `what can be done with one ${at}`);
  await p.until("p.view.still && p.querySelectorAll('.pane > .note').length === 1", `it is gone ${at}`);
  hold(await words() === "" && await p.run("window.asked.filter((a) => a.do === 'note').at(-1).text") === "", `nothing is shown of it ${at}`);
  await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("p.view.still && p.querySelectorAll('.pane > .note').length === 2", `and back ${at}`);
  hold(await menu("Edit note…") === "Edit note…,Delete note", `it can be changed again ${at}`);
  await p.until("document.querySelector('.pv-notes textarea')", `written ${at}`);
  await p.key("Escape", 27);
  await p.run("p.discard(), p.end()");
  await p.rest();
  hold(await p.run("!document.querySelector('.pv-note')"), `nothing of it stays behind ${at}`);
  });
  piece("cells changed", async (p, tab) => {
  await p.run(`(${APP})()`);
  await p.show("budget.xlsx");
  const spot = (r, c) => p.run(`(() => { const at = (q, up) => [...p.querySelectorAll('.pane' + q + ' > .h')].find((h) => h.textContent === up)?.getBoundingClientRect(), y = at('.side:not(.up)', '${r}') ?? at('.up.side', '${r}'), x = at('.up:not(.side)', '${c}') ?? at('.up.side', '${c}'); return [x.left + Math.min(20, x.width / 2), y.top + y.height / 2, x.left, y.top]; })()`);
  const cell = async (r, c) => { const [, , x, y] = await spot(r, c); return p.run(`[...p.querySelectorAll('.c')].filter((e) => { const b = e.getBoundingClientRect(); return Math.abs(b.left - ${x}) < 2 && Math.abs(b.top - ${y}) < 2; }).map((e) => e.innerText).find(Boolean) ?? ''`); };
  const press = async (r, c) => { const [x, y] = await spot(r, c); await (coarse ? p.tap(x, y) : p.click(x, y)); await p.until(`p.querySelector('.pv-line .name').textContent === '${c}${r}'`, `${c}${r} chosen ${at}`); };
  const known = () => p.until("p.view.still && !p.querySelector('.pv-line textarea').readOnly", `what stands in the cell ${at}`);
  const type = async (text) => { for (const l of text) await p.key(l, /\w/.test(l) ? l.toUpperCase().charCodeAt(0) : 0, l); }; // (40 is an arrow, not a bracket)
  const line = () => p.run("p.querySelector('.pv-line textarea').value"), save = "p.querySelector('.pv-tools c-button button')";
  const asked = (what) => p.run(`JSON.stringify(window.asked.filter((a) => a.do === '${what}').map(({ do: _, order, now, session, ...a }) => a))`);
  await p.until("window.asked.length", "what is kept asked for");
  hold(await p.run(`window.asked.map((a) => a.do).join() === 'kept' && ${save}.disabled && !p.holds()`), `nothing is asked of the app before a cell is chosen ${at}`);
  // where what stays in sight ends too: the corner makes no pane wider than it is
  if (!coarse) for (const [r, c] of [[1, "B"], [3, "A"], [1, "A"]]) {
    await press(r, c);
    await p.until("p.view.still && p.querySelector('.pane > .grip')", "its corner drawn");
    hold(await p.run("(() => { const g = p.querySelector('.pane > .grip'), a = g.getBoundingClientRect(), b = g.parentElement.getBoundingClientRect(); return a.width > 0 && a.right <= b.right + 0.5 && a.bottom <= b.bottom + 0.5; })()"), `the corner of ${c}${r} is inside its pane ${at}`);
  }
  await press(3, "B");
  await known();
  hold(await line() === "as it was" && await p.run("window.asked[1].do === 'open' && window.asked[1].sum") === await p.run(`(async () => { const b = Uint8Array.from(atob(window.made["budget.xlsx"]), (c) => c.charCodeAt(0)); let c = -1; for (const x of b) { c ^= x; for (let k = 0; k < 8; k++) c = c & 1 ? (c >>> 1) ^ 0xedb88320 : c >>> 1; } return ~c >>> 0; })()`), `the app is told which bytes are shown ${at}`);
  if (coarse) { await p.run("p.querySelector('.pv-line textarea').focus()"); await p.run("p.querySelector('.pv-line textarea').select()"); await type("77"); hold(await p.run("p.holds()") && !(await p.run(`${save}.disabled`)), `what is typed can be saved ${at}`); await p.key("Enter", 13); } else { await type("77"); hold(await p.run("!p.querySelector('.room > textarea').hidden && p.holds()") && await line() === "77", `a letter typed on a cell goes into it ${at}`); await p.keep("typing"); await p.key("Enter", 13); }
  await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'B4'", `Enter goes down ${at}`);
  await p.until("p.querySelector('.pv-line-said').textContent", "how many are not worked out");
  await p.rest();
  hold(await cell(3, "B") === "77" && await cell(3, "C") === "?" && (await p.run("p.querySelector('.pv-line-said').textContent")).startsWith("1 result is not worked out here"), `it stands there, and what is out of date is not shown ${at}: ${await cell(3, "B")}, ${await cell(3, "C")}`);
  hold(await asked("set") === '[{"sheet":"Budget","cells":[[2,1,"77"]]}]', `one cell is changed ${at}: ${await asked("set")}`);
  await p.keep(`cells-${width}`);
  await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("!p.holds() && p.view.still", "taken back");
  await p.rest();
  hold(await p.run("p.querySelector('.pv-line .name').textContent") === "B3" && await p.run("p.querySelector('.pv-line-said').textContent") === "", `undo goes back to the cell ${at}`);
  await p.run("p.querySelector('[aria-label=Redo]').click()");
  await p.until("p.holds() && p.view.still", "done again");
  await p.run(`${save}.click()`);
  await p.until("!p.holds()", "saved");
  hold(await asked("save") === "[{}]" && await p.run(`${save}.disabled`), `Save saves ${at}`);
  // how it looks: bold, a colour behind it, a side; what it has is down
  await press(3, "B"); await known();
  const tool = (l) => `p.querySelector('.pv-looks [aria-label^="${l}"]')`, look = (k) => p.run(`(() => { const e = [...p.querySelectorAll('.c')].find((e) => e.innerText === '77'); return getComputedStyle(${k === "font-weight" || k === "text-align" ? "e.querySelector('span') ?? e" : "e"}).getPropertyValue('${k}'); })()`);
  await p.until(`!${tool("Bold")}.disabled && p.view.still`, "the tools for looks");
  await p.run(`${tool("Bold")}.click()`);
  await p.until(`p.holds() && ${tool("Bold")}.ariaPressed === 'true' && p.view.still`, `bold ${at}`);
  await p.run(`${tool("Fill color")}.click()`);
  await p.until("document.querySelectorAll('.pv-colours button').length === 18", "the colours");
  await p.rest();
  await p.keep(`cell-colours-${width}`);
  await p.run("document.querySelector('.pv-colours [aria-label=\"Light yellow\"]').click()");
  await p.until("p.view.still && !document.querySelector('.pv-colours') && window.asked.filter((a) => a.do === 'dress').length === 2", "a colour picked");
  await p.rest();
  hold(await look("background-color") === "rgb(255, 242, 179)" && Number(await look("font-weight")) >= 700, `the cell is bold on yellow ${at}: ${await look("background-color")} ${await look("font-weight")}`);
  await p.run(`${tool("Align")}.click()`);
  await p.until("document.querySelectorAll('.c-menu button').length === 3", "the sides");
  await p.run("document.querySelectorAll('.c-menu button')[1].click()");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'dress').length === 3", "a side picked");
  await p.run("[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Format').click()");
  await p.until("document.querySelectorAll('.c-menu button').length === 11", "the formats");
  await p.rest();
  await p.keep(`cell-formats-${width}`);
  await p.key("Escape", 27);
  hold(await asked("dress") === '[{"sheet":"Budget","area":[2,1,2,1],"look":{"bold":true}},{"sheet":"Budget","area":[2,1,2,1],"look":{"ground":"#fff2b3"}},{"sheet":"Budget","area":[2,1,2,1],"look":{"across":"center"}}]', `looks are asked for ${at}: ${await asked("dress")}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'dress').every((a) => Object.keys(a).sort().join() === 'area,do,look,now,session,sheet')"), `with nothing the app does not take ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `the tools fit the window ${at}`);
  for (let i = 0; i < 3; i++) await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("!p.holds() && p.view.still", "looks taken back");
  await p.rest();
  hold(await cell(3, "B") === "77" && Number(await look("font-weight")) < 700, `without them it says the same ${at}`);
  // a line under it, and larger words
  const named = (l) => `[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === '${l}')`, choice = (l) => p.run(`[...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === '${l}').click()`);
  await p.run(`${named("Borders")}.click()`);
  await p.until("document.querySelectorAll('.c-menu button').length === 8", "the borders");
  await p.rest();
  await p.keep(`cell-borders-${width}`);
  await choice("Bottom border");
  await p.until("p.holds() && p.view.still && window.asked.filter((a) => a.do === 'dress').length === 4", "a border picked");
  await p.rest();
  hold(await look("border-bottom-width") === "2px" && await look("border-top-width") === "0px", `the line is under it ${at}: ${await look("border-bottom-width")} ${await look("border-top-width")}`);
  await p.run(`${named("Text size")}.click()`);
  await p.until("document.querySelectorAll('.c-menu button').length === 15", "the sizes of words");
  hold(await p.run("[...document.querySelectorAll('.c-menu [aria-checked=true]')].map((b) => b.textContent).join()") === "11", `the size it has is ticked ${at}`);
  await p.rest();
  await p.keep(`cell-letters-${width}`);
  await choice("Other size…");
  await p.until("document.querySelector('c-field input[type=number]')", "a size of one's own");
  const own = (v) => p.run(`(() => { const f = document.querySelector('c-field input[type=number]'); f.value = '${v}'; f.dispatchEvent(new Event('input', { bubbles: true })); f.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true, cancelable: true })); })()`);
  await own("410");
  await p.rest();
  hold(await p.run("document.body.innerText.includes('A number from 1 to 409.') && window.asked.filter((a) => a.do === 'dress').length === 4"), `no size there is none of ${at}`);
  await own("20");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'dress').length === 5 && !document.querySelector('c-field input[type=number]')", "a size typed");
  await p.rest();
  const large = await p.run("parseFloat(getComputedStyle([...p.querySelectorAll('.c')].find((e) => e.innerText === '77').querySelector('span')).fontSize) / parseFloat(getComputedStyle([...p.querySelectorAll('.c')].find((e) => e.innerText === 'Item' || e.innerText === '$1,300.00')).fontSize)");
  hold(Math.abs(large - 20 / 11) < 0.02 && (await asked("dress")).endsWith('"look":{"borders":"bottom"}},{"sheet":"Budget","area":[2,1,2,1],"look":{"size":20}}]'), `the words are larger ${at}: ${large} ${await asked("dress")}`);
  for (let i = 0; i < 2; i++) await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("!p.holds() && p.view.still", "the line and the size taken back");
  await p.rest();
  // a row put in: the file is read anew, and what is there now is drawn
  const lines = "[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Rows and columns')", items = () => p.run("[...document.querySelectorAll('.c-menu button')].map((b) => b.textContent).join()"), name = () => p.run("p.querySelector('.pv-line .name').textContent");
  const pick = (l) => p.run(`[...document.querySelectorAll('.c-menu button')].find((b) => b.textContent === '${l}').click()`);
  await press(3, "B"); await known();
  await p.run(`${lines}.click()`);
  await p.until("document.querySelector('.c-menu')", "what rows and columns offer");
  await p.rest();
  await p.keep(`cell-lines-${width}`);
  hold(await items() === "Insert row above,Insert row below,Delete row,Insert column left,Insert column right,Delete column,Freeze first row,Freeze first column,Freeze above and left of B3,Unfreeze", `rows and columns come and go ${at}: ${await items()}`);
  await pick("Insert row below");
  await p.until("p.holds() && p.view.still && p.querySelector('.pv-line .name').textContent === 'B4'", `the row put in is chosen ${at}`);
  await p.rest();
  hold(await cell(2, "C") === "$1,300.00" && await asked("lines") === '[{"sheet":"Budget","columns":false,"at":3,"count":1,"gone":false}]', `the file is shown as it is now ${at}: ${await cell(2, "C")} ${await asked("lines")}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'lines').every((a) => Object.keys(a).sort().join() === 'at,columns,count,do,gone,now,session,sheet')"), `with nothing the app does not take ${at}`);
  await known();
  // typed before the rows are back: it could go into another cell, and is not taken
  const sets = JSON.parse(await asked("set")).length;
  await p.run("(() => { p.querySelector('[aria-label=Undo]').click(); const o = p.querySelector('.over'); o.focus(); o.dispatchEvent(new KeyboardEvent('keydown', { key: '5', bubbles: true, cancelable: true })); window.early = !p.querySelector('.room > textarea').hidden; o.dispatchEvent(new KeyboardEvent('keydown', { key: 'Delete', bubbles: true, cancelable: true })); })()");
  await p.until("!p.holds() && p.view.still && p.querySelector('.pv-line .name').textContent === 'A4'", `the row is taken out again ${at}`);
  await p.rest();
  hold(await cell(3, "B") === "77" && !(await p.run("window.early")) && JSON.parse(await asked("set")).length === sets, `undo brings back the file before, with what was typed in it ${at}: ${await cell(3, "B")}`);
  // sorted by the column of the cell chosen, which stays chosen
  await press(3, "B"); await known();
  await p.run("[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Sort').click()");
  await p.until("document.querySelector('.c-menu')", "what sorting offers");
  await p.rest();
  await p.keep(`cell-sort-${width}`);
  hold(await items() === "A to Z, smallest first,Z to A, largest first", `both ways are offered ${at}: ${await items()}`);
  await pick("Z to A, largest first");
  await p.until("p.view.still && window.asked.some((a) => a.do === 'sort')", "sorting is asked for");
  await p.rest();
  hold(await asked("sort") === '[{"sheet":"Budget","area":[2,1,2,1],"column":1,"down":true}]' && await name() === "B3", `sorting is asked for ${at}: ${await asked("sort")}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'sort').every((a) => Object.keys(a).sort().join() === 'area,column,do,down,now,session,sheet')"), `with nothing the app does not take ${at}`);
  // filtered by one of the values of the column, picked from the list of them
  await press(3, "A"); await known();
  const filters = "[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Filter')", ticks = () => p.run("[...document.querySelectorAll('.pv-filter .all label')].map((l) => l.textContent + (l.querySelector('input').checked ? '+' : '')).join()");
  await p.run(`${filters}.click()`);
  await p.until("document.querySelector('.pv-filter .all label')", "the values of a column");
  await p.rest();
  hold(await ticks() === "Food+,Rent+,Savings+,Travel+", `each value once, all ticked ${at}: ${await ticks()}`);
  await p.run("document.querySelector('.pv-filter > c-check input').click()");
  hold(await ticks() === "Food,Rent,Savings,Travel" && await p.run("[...document.querySelectorAll('.pv-filter button')].find((b) => b.textContent === 'Apply').disabled"), `none ticked is no filter ${at}: ${await ticks()}`);
  await p.run("[...document.querySelectorAll('.pv-filter .all label')].find((l) => l.textContent === 'Rent').click()");
  await p.rest();
  await p.keep(`cell-filter-${width}`);
  hold(await p.run("(() => { const b = document.querySelector('.pv-filter').getBoundingClientRect(); return b.left >= 0 && b.right <= innerWidth && b.bottom <= innerHeight; })()"), `the list fits the window ${at}`);
  await p.run("[...document.querySelectorAll('.pv-filter button')].find((b) => b.textContent === 'Apply').click()");
  await p.until("p.view.still && p.querySelector('.size').textContent.includes('Filtered by A')", "the rows filtered");
  await p.rest();
  const asks = JSON.parse(await asked("filter"))[0];
  hold(JSON.stringify(asks.keep) === '{"texts":["Rent"],"blank":false,"days":[]}' && asks.column === 0 && JSON.stringify(asks.hidden.slice(0, 2)) === "[[2,4],[6,8]]" && asks.area.join() === "0,0,60,4", `what is wanted, and which rows are hidden ${at}: ${JSON.stringify(asks)}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'filter' || a.do === 'filtering').every((a) => Object.keys(a).sort().join() === (a.do === 'filter' ? 'area,column,do,hidden,keep,now,session,sheet' : 'area,column,do,session,sheet'))"), `with nothing the app does not take ${at}`);
  const seen = await p.run("[...p.querySelectorAll('.pane.side > .h')].map((h) => h.textContent).filter((t) => Number(t)).slice(0, 4).join()");
  hold(seen === "1,2,6,10", `only its rows are shown ${at}: ${seen}`);
  await p.run(`${filters}.click()`);
  await p.until("document.querySelector('.pv-filter .all label')", "the values again");
  hold(await ticks() === "Food,Rent+,Savings,Travel", `what is on is ticked ${at}: ${await ticks()}`);
  await p.run("[...document.querySelectorAll('.pv-filter button')].find((b) => b.textContent === 'Show all rows').click()");
  await p.until("JSON.parse(JSON.stringify(window.asked.filter((a) => a.do === 'filter'))).length === 2", "all rows asked for");
  hold(await p.run("(() => { const a = window.asked.findLast((a) => a.do === 'filter'); return a.column === null && a.keep === null && a.hidden.length === 0; })()"), `all rows are shown again ${at}`);
  await p.until("p.view.still", "the file as it is now");
  await p.rest();
  await p.run("p.querySelector('[aria-label=Undo]').click()"); await p.until("p.view.still", "one back"); await p.rest();
  await p.run("p.querySelector('[aria-label=Undo]').click()");
  await p.until("p.view.still && !p.querySelector('.size').textContent.includes('Filtered')", "as it was");
  await p.rest();
  await press(3, "B"); await known();
  // words found: in what cells hold and in what they show, one after the other, and others in their place
  const tally = () => p.run("p.querySelector('.pv-find [role=status]').textContent"), into = (label, text) => p.run(`(() => { const f = p.querySelector('.pv-find input[aria-label="${label}"]'); f.focus(); f.value = ${JSON.stringify(text)}; f.dispatchEvent(new Event('input', { bubbles: true })); })()`);
  await p.run("p.querySelector('[aria-label=\"Find and replace\"]').click()");
  await into("Find", "rent");
  await p.until("p.querySelector('.pv-find [role=status]').textContent.includes('found')", "words found");
  await p.rest();
  await p.keep(`cell-find-${width}`);
  // (the last is none of the sheet's; the others that show it are found by the page)
  const many = Number((await tally()).split(" ")[0]);
  hold(many > 3 && many < 40, `how many ${at}: ${await tally()}`);
  await p.key("Enter", 13);
  hold(await name() === "A6" && await tally() === `2 of ${many}`, `the first from the cell chosen on ${at}: ${await name()} ${await tally()}`);
  await p.run("p.querySelector('.pv-find [aria-label=\"Previous match\"]').click()");
  await p.run("p.querySelector('.pv-find [aria-label=\"Previous match\"]').click()");
  hold(await tally() === `${many} of ${many}`, `and round again ${at}: ${await tally()}`);
  await p.run("p.querySelector('.pv-find [aria-label=\"Next match\"]').click()");
  await known(); await p.rest();
  await into("Replace with", "Home");
  await p.run("[...p.querySelectorAll('.pv-find button')].find((b) => b.textContent === 'Replace').click()");
  await p.until("p.view.still && window.asked.some((a) => a.do === 'replace')", "one replaced");
  await p.until("p.querySelector('.pv-line .name').textContent === 'A6'", "on to the next");
  hold(await cell(2, "A") === "Home", `it stands there ${at}`);
  await p.rest();
  await p.run("[...p.querySelectorAll('.pv-find button')].find((b) => b.textContent === 'Replace all').click()");
  await p.until("p.view.still && p.querySelector('.pv-line-said').textContent.includes('Replaced in 3 cells')", "all replaced, and how many");
  hold(await p.run("window.asked.filter((a) => a.do === 'replace').map((a) => a.cells.length).join()") === "1,3", `no cell that is not there ${at}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'find' || a.do === 'replace').every((a) => Object.keys(a).sort().join() === (a.do === 'find' ? 'case,do,now,order,session,sheet,what,whole' : 'case,cells,do,now,order,session,sheet,what,whole,with'))"), `with nothing the app does not take ${at}`);
  await p.rest();
  await p.run("p.querySelector('.pv-find input[aria-label=Find]').focus()"); await p.key("Escape", 27);
  hold(await p.run("p.querySelector('.pv-find').hidden && document.activeElement === p.querySelector('.over')"), `Escape closes it, and the sheet has the keys ${at}`);
  for (let i = 0; i < 2; i++) { await p.run("p.querySelector('[aria-label=Undo]').click()"); await p.until("p.view.still", "one back"); await p.rest(); }
  await press(3, "B"); await known();
  // a width typed as Excel counts it, one as wide as what is in it, and one hidden
  const wants = async () => JSON.parse(await asked("size")), sizes = "[...p.querySelectorAll('.pv-looks button')].find((b) => b.textContent === 'Width and height')";
  const offered = async () => { await p.run(`${sizes}.click()`); await p.until("document.querySelector('.c-menu')", "what widths and heights offer"); await p.rest(); };
  await offered();
  await p.keep(`cell-size-${width}`);
  hold(await items() === "Column width…,Fit column to its contents,Hide column,Row height…,Fit row to its contents,Hide row", `widths and heights ${at}: ${await items()}`);
  await pick("Column width…");
  await p.until("document.querySelector('.c-popover c-field input')", "a width to type");
  await p.rest();
  await p.keep(`cell-width-${width}`);
  const was = Number(await p.run("document.querySelector('.c-popover c-field input').value"));
  await p.run("document.querySelector('.c-popover c-field').value = '300'"); await p.run("[...document.querySelectorAll('.c-popover button')].find((b) => b.textContent === 'Apply').click()");
  hold(was > 5 && was < 30 && (await wants()).length === 0 && (await p.run("document.querySelector('.c-popover .wrong').textContent")).includes("255"), `one too wide is not taken ${at}: ${was}`);
  await p.run("document.querySelector('.c-popover c-field').value = '20'"); await p.run("[...document.querySelectorAll('.c-popover button')].find((b) => b.textContent === 'Apply').click()");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 1", "a width asked for");
  await offered(); await pick("Fit column to its contents");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 2", "a width that fits asked for");
  await offered(); await pick("Hide row");
  await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 3", "a row hidden");
  const [typed, fits, gone] = await wants();
  hold(JSON.stringify(typed) === '{"sheet":"Budget","columns":true,"sizes":[[1,1,145]],"hidden":null}', `a width typed ${at}: ${JSON.stringify(typed)}`);
  hold(fits.columns && fits.sizes.length === 1 && fits.sizes[0][0] === 1 && fits.sizes[0][2] > 45 && fits.sizes[0][2] < 110 && fits.hidden === null, `one that fits ${at}: ${JSON.stringify(fits)}`);
  hold(JSON.stringify(gone) === '{"sheet":"Budget","columns":false,"sizes":[[2,2,null]],"hidden":true}', `a row hidden ${at}: ${JSON.stringify(gone)}`);
  hold(await p.run("window.asked.filter((a) => a.do === 'size').every((a) => Object.keys(a).sort().join() === 'columns,do,hidden,now,session,sheet,sizes')"), `with nothing the app does not take ${at}`);
  await p.rest();
  await press(3, "B"); await known();
  if (!coarse) {
    // the side of a column pulled, as wide as it is let go; the bottom of a row; pressed twice, as wide as what is in it
    await p.run("Element.prototype.setPointerCapture = () => {}");
    const side = (t, column) => p.run(`(() => { const b = [...p.querySelectorAll('.pane .h')].find((h) => h.textContent === '${t}').getBoundingClientRect(); return ${column} ? [b.right - 1, b.top + b.height / 2, b.width] : [b.left + b.width / 2, b.bottom - 1, b.height]; })()`);
    const at_side = (kind, x, y) => p.run(`(() => { const o = { clientX: ${x}, clientY: ${y}, button: 0, buttons: 1, pointerId: 1, pointerType: 'mouse', bubbles: true, cancelable: true }; p.querySelector('.over').dispatchEvent('${kind}' === 'dblclick' ? new MouseEvent('dblclick', o) : new PointerEvent('pointer${kind}', o)); })()`);
    const [cx, cy, wide] = await side("C", true);
    await at_side("move", cx, cy);
    hold(await p.run("p.querySelector('.over').classList.contains('wider')"), "the pointer says that a side can be pulled");
    await at_side("down", cx, cy); await at_side("move", cx + 40, cy);
    await p.keep("cell-pull");
    hold(await p.run(`!p.querySelector('.guide').hidden && Math.abs(p.querySelector('.guide').getBoundingClientRect().left - ${cx + 40}) < 2.5`), "a line shows where it goes");
    await at_side("up", cx + 40, cy);
    await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 4", "the width asked for");
    const [rx, ry, high] = await side("5", false);
    await at_side("down", rx, ry); await at_side("move", rx, ry + 15); await at_side("up", rx, ry + 15);
    await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 5", "the height asked for");
    await at_side("down", cx, cy); await at_side("up", cx, cy); await at_side("dblclick", cx, cy);
    await p.until("p.view.still && window.asked.filter((a) => a.do === 'size').length === 6", "a width that fits asked for");
    const [w, h, f] = (await wants()).slice(3), kept = w.sizes[0][2] * wide / (wide + 40);
    hold(w.columns && w.sizes[0][0] === 2 && w.hidden === null && kept > 60 && kept <= wide, `a width pulled: ${JSON.stringify(w)} from ${wide}`);
    hold(!h.columns && h.sizes[0][0] === 4 && Math.abs(h.sizes[0][2] - high - 15) < 1.1, `a height pulled: ${JSON.stringify(h)} ${high}`);
    hold(f.columns && f.sizes[0][0] === 2 && f.sizes[0][2] > 50, `pressed twice it fits: ${JSON.stringify(f)}`);
    hold(await p.run("p.querySelector('.guide').hidden") && await name() === "B3", "what is chosen stays");
    // the corner of a cell pulled down, then to the right, given up, and pressed twice
    const corner = () => p.run("(() => { const b = p.querySelector('.pane > .grip').getBoundingClientRect(); return [b.left + 3, b.top + 3]; })()"), drew = async () => JSON.parse(await asked("series"));
    await press(3, "H"); await known(); await p.rest();
    let [gx, gy] = await corner();
    await at_side("move", gx, gy);
    hold(await p.run("p.querySelector('.over').classList.contains('draws')"), "the pointer says that the corner can be pulled");
    await at_side("down", gx, gy); await at_side("move", gx + 5, gy + 50); await p.rest();
    await p.keep("cell-series");
    hold(await p.run("p.querySelectorAll('.pane > .point').length === 1") && await name() === "H3", "what would be filled is shown");
    await p.key("Escape", 27); await at_side("up", gx + 5, gy + 50); await p.rest();
    hold((await drew()).length === 0 && await p.run("!p.querySelector('.pane > .point')"), "Escape gives it up");
    await at_side("down", gx, gy); await at_side("up", gx, gy);
    hold((await drew()).length === 0, "pressed once it does nothing");
    await at_side("down", gx, gy); await at_side("move", gx + 5, gy + 50); await at_side("up", gx + 5, gy + 50);
    await p.until("p.view.still && p.querySelector('.pv-line .name').textContent.startsWith('H3:H')", "what was filled is chosen");
    const [one] = await drew();
    hold(one.area.join() === "2,7,2,7" && one.to[0] === 2 && one.to[1] === 7 && one.to[2] > 3 && one.to[3] === 7 && one.other === false, `pulled down: ${JSON.stringify(one)}`);
    hold(await p.run("[...p.querySelectorAll('.c')].some((e) => e.textContent.includes('777'))"), "and stands there");
    await p.rest();
    [gx, gy] = await corner();
    await at_side("down", gx, gy); await at_side("move", gx + 90, gy + 8); await at_side("up", gx + 90, gy + 8);
    await p.until("p.view.still && window.asked.filter((a) => a.do === 'series').length === 2", "pulled to the right");
    const two = (await drew())[1];
    hold(two.area.join() === one.to.join() && two.to[2] === one.to[2] && two.to[3] > 7, `several, to the right: ${JSON.stringify(two)}`);
    await p.rest();
    await press(3, "H"); await known(); await p.rest();
    [gx, gy] = await corner();
    await at_side("dblclick", gx, gy);
    await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'H3:H6'", "pressed twice, as far as the app says");
    hold((await drew())[2].to === null, "how far it is left to the app");
    hold(await p.run("window.asked.filter((a) => a.do === 'series').every((a) => Object.keys(a).sort().join() === 'area,do,now,other,session,sheet,to')"), "with nothing the app does not take");
    for (let i = 0; i < 3; i++) { await p.run("p.querySelector('[aria-label=Undo]').click()"); await p.until("p.view.still", "one back"); await p.rest(); }
    await press(3, "B"); await known();
    // by its number a row is chosen whole, by its letter a column
    const head = (t, side) => p.run(`(() => { const b = [...p.querySelectorAll('.pane${side} > .h')].find((h) => h.textContent === '${t}').getBoundingClientRect(); return [b.left + b.width / 2, b.top + b.height / 2]; })()`);
    await p.click(...await head("8", ".side"));
    await p.until("p.querySelector('.pv-line .name').textContent.startsWith('A8:')", "a row chosen whole");
    await p.run(`${lines}.click()`);
    await p.until("document.querySelector('.c-menu')", "what a row offers");
    hold(await items() === "Insert row above,Insert row below,Delete row,Freeze first row,Freeze first column,Freeze above row 8,Unfreeze", `a whole row is about rows: ${await items()}`);
    await p.key("Escape", 27);
    await p.click(...await head("D", ".up"));
    await p.until("p.querySelector('.pv-line .name').textContent.startsWith('D1:')", "a column chosen whole");
    const [x, y] = await head("D", ".up");
    await p.run(`document.elementFromPoint(${x}, ${y}).dispatchEvent(new MouseEvent('contextmenu', { clientX: ${x}, clientY: ${y}, button: 2, bubbles: true, cancelable: true }))`);
    await p.until("document.querySelector('.c-menu')", "the menu under the pointer");
    hold(await items() === "Insert column left,Insert column right,Delete column,Column width…,Fit column to its contents,Hide column" && (await name()).startsWith("D1:"), `a right click offers the same: ${await items()}`);
    await p.key("Escape", 27);
  }
  await press(1, "A");
  await p.until("p.querySelector('.pv-line textarea').title", "why it can't be changed");
  if (!coarse) { await type("q"); hold((await p.run("p.querySelector('.pv-line-said').textContent")).includes("headings of a table") && JSON.parse(await asked("set")).length === 1, `a cell that can't be changed says why ${at}`); }
  // far down and beside, where nothing is yet: the sheet goes on
  await p.run("p.querySelector('.over').scrollTop = 1e9");
  await p.rest();
  await press(111, "A");
  await known();
  await p.run("p.querySelector('.pv-line textarea').focus()"); await p.run("p.querySelector('.pv-line textarea').select()"); await type("end"); await p.key("Enter", 13);
  await p.until("[...p.querySelectorAll('.h')].some((h) => h.textContent === '112') && p.view.still", `there is more room after what was typed ${at}`);
  await p.rest();
  hold(await cell(111, "A") === "end" && (await p.run("p.querySelector('.size').textContent")).startsWith("111 rows"), `what was typed below all else is there ${at}: ${await cell(111, "A")}`);
  if (!coarse) {
    await p.run("p.querySelector('.over').scrollTop = 0");
    await p.rest();
    // refused: said, and nothing else is changed
    await press(5, "B"); await known(); await type("x"); await p.key("Enter", 13);
    await p.until("p.querySelector('.pv-line-said').textContent.includes(\"can't be typed\")", "a refusal");
    hold(await cell(5, "B") !== "x", "what is refused does not stand there");
    // Escape leaves it as it was, and does not leave the file
    await p.run("window.gone = 0, addEventListener('keydown', (e) => { if (e.key === 'Escape') window.gone++; })");
    await press(6, "B"); await known(); const before = await cell(6, "B"); await type("9");
    await p.until("p.view.still", "the box to type in");
    hold(before && await cell(6, "B") === "", `nothing old stands under what is typed: ${before}`);
    await p.key("Escape", 27);
    await p.until("p.view.still", "the box gone");
    hold(await cell(6, "B") === before, "and it is back when that is given up");
    hold(await p.run("window.gone === 0 && p.querySelector('.room > textarea').hidden") && await line() === "as it was", "Escape gives up what was typed");
    // many put in from another program, and taken out again
    const clip = (kind, text) => p.run(`(() => { const d = new DataTransfer(); ${text === undefined ? "" : `d.setData('text/plain', ${JSON.stringify(text)});`} p.querySelector('.over').dispatchEvent(new ClipboardEvent('${kind}', { clipboardData: d, bubbles: true, cancelable: true })); return d.getData('text/plain'); })()`);
    await clip("paste", 'a\t1\r\n"two\nlines"\t"say ""hi"""\r\n');
    await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'B6:C7'", "put in");
    hold(JSON.stringify(JSON.parse(await asked("set")).at(-1).cells) === JSON.stringify([[5, 1, "a"], [5, 2, "1"], [6, 1, "two\nlines"], [6, 2, 'say "hi"']]), `cells of another program go into cells: ${await asked("set")}`);
    await press(8, "C");
    const [x, y] = await spot(9, "D");
    await p.run(`p.querySelector('.over').dispatchEvent(new PointerEvent('pointerdown', { clientX: ${x}, clientY: ${y}, shiftKey: true, bubbles: true, pointerType: 'pen' }))`);
    await p.until("p.querySelector('.pv-line .name').textContent === 'C8:D9'", "several chosen");
    await p.rest();
    await p.keep("chosen");
    const had = [await cell(8, "C"), await cell(8, "D"), await cell(9, "C"), await cell(9, "D")];
    hold(await clip("copy") === `${had[0]}\t${had[1]}\n${had[2]}\t${had[3]}`, `they are copied as they are seen: ${had}`);
    // put back in the same file: the cells themselves, not their words
    await press(12, "B"); await known();
    await clip("paste", `${had[0]}\t${had[1]}\r\n${had[2]}\t${had[3]}\r\n`);
    await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'B12:C13'", "put in again");
    hold(await asked("copy") === '[{"sheet":"Budget","area":[7,2,8,3],"cut":false}]' && await asked("paste") === '[{"sheet":"Budget","area":[11,1,11,1]}]', `cells copied here go on as they are: ${await asked("copy")} ${await asked("paste")}`);
    hold(await cell(12, "C") === "41.5" && (await p.run("p.querySelector('.pv-line-said').textContent")).includes("in gray as last saved") && await p.run("[...p.querySelectorAll('.c')].some((e) => e.innerText === '41.5' && getComputedStyle(e).color === 'rgb(107, 114, 128)' && e.title.startsWith('As last saved'))"), `a result kept from before shows, and that it is: ${await cell(12, "C")} ${await p.run("p.querySelector('.pv-line-said').textContent")}`);
    await p.run(`p.querySelector('.over').dispatchEvent(new KeyboardEvent('keydown', { key: 'd', ctrlKey: true, bubbles: true, cancelable: true }))`);
    await p.until("window.asked.some((a) => a.do === 'fill')", "filled down");
    hold(await asked("fill") === '[{"sheet":"Budget","area":[11,1,12,2],"across":false}]', `Ctrl+D fills down: ${await asked("fill")}`);
    // cells pressed while a formula is typed go into it, dragged over they are an area, and other ones take their place
    const at_cell = async (kind, r, c, more = "") => { const [x, y] = await spot(r, c); await p.run(`(() => { const e = document.elementFromPoint(${x}, ${y}), o = { clientX: ${x}, clientY: ${y}, button: 0, buttons: 1, pointerId: 1, pointerType: 'mouse', bubbles: true, cancelable: true ${more} }; e.dispatchEvent(new PointerEvent('pointer${kind}', o)); if ('${kind}' === 'down') window.stays = !e.dispatchEvent(new MouseEvent('mousedown', o)); })()`); };
    await p.run("Element.prototype.setPointerCapture = () => {}");
    await press(15, "B"); await known(); await type("=sum(");
    await at_cell("down", 3, "C"); await at_cell("up", 3, "C");
    hold(await line() === "=sum(C3" && await p.run("window.stays"), `a cell pressed goes into the formula: ${await line()}`);
    await at_cell("down", 4, "C"); await at_cell("move", 6, "D"); await at_cell("up", 6, "D");
    await p.rest();
    await p.keep("cell-point");
    hold(await line() === "=sum(C4:D6" && await p.run("Boolean(p.querySelector('.point'))"), `an area takes its place: ${await line()}`);
    await p.key("F4", 115);
    hold(await line() === "=sum($C$4:$D$6", `F4 fixes them: ${await line()}`);
    await type(",");
    await p.key("ArrowUp", 38); await p.key("ArrowUp", 38); await p.key("ArrowRight", 39);
    hold(await line() === "=sum($C$4:$D$6,C13", `the arrows go to a cell too: ${await line()}`);
    await type("*2");
    const all = JSON.parse(await asked("set")).length;
    await p.key("Enter", 13);
    await p.until(`window.asked.filter((a) => a.do === 'set').length > ${all}`, "the formula asked for");
    hold(JSON.stringify(JSON.parse(await asked("set")).at(-1).cells) === '[[14,1,"=sum($C$4:$D$6,C13*2)"]]', `its bracket is closed: ${await asked("set")}`);
    await p.until("p.view.still", "the formula in");
    // once a formula could end, a press ends it
    await press(15, "B"); await known(); await type("=1");
    await at_cell("down", 8, "C"); await at_cell("up", 8, "C");
    await p.until("p.view.still && p.querySelector('.pv-line .name').textContent === 'C8' && p.querySelector('.room > textarea').hidden", "another cell chosen");
    // a formula that is refused stays in its cell, to be put right
    await press(15, "B"); await known(); await type("=1+"); await p.key("Enter", 13);
    await p.until("p.view.still && !p.querySelector('.room > textarea').hidden && p.querySelector('.pv-line-said').textContent.includes(\"can't be read\")", "a formula refused");
    hold(await line() === "=1+" && await p.run("p.querySelector('.pv-line .name').textContent") === "B15", "what was typed is still there");
    // the same with a row asked for meanwhile: it stays where it is, and no row is put in under it
    const rows = JSON.parse(await asked("lines")).length;
    await p.run(`${lines}.click()`); await p.until("document.querySelector('.c-menu')", "the menu"); await pick("Insert row above");
    await p.until("p.view.still && !p.querySelector('.room > textarea').hidden && p.querySelector('.pv-line-said').textContent.includes(\"can't be read\")", "the formula refused again");
    hold(await line() === "=1+" && JSON.parse(await asked("lines")).length === rows, "no row is put in under a formula that was refused");
    await p.key("Escape", 27);
    await press(8, "C");
    await p.run(`p.querySelector('.over').dispatchEvent(new PointerEvent('pointerdown', { clientX: ${x}, clientY: ${y}, shiftKey: true, bubbles: true, pointerType: 'pen' }))`);
    await p.key("Delete", 46);
    await p.until("p.view.still && p.holds()", "emptied");
    hold(JSON.parse(await asked("set")).at(-1).cells.map((c) => c.join()).join(" ") === "7,2, 7,3, 8,2, 8,3,", "Delete empties what is chosen, and no more");
    // the arrows, over cells made one
    await tab("Merged");
    await p.until("p.view.sheet === 1 && p.view.still", "the other sheet");
    hold(await p.run("p.querySelector('.pv-line .name').textContent") === "", "nothing is chosen on another sheet");
    await press(1, "B");
    await p.key("ArrowDown", 40);
    await p.key("ArrowDown", 40);
    await p.until("p.querySelector('.pv-line .name').textContent === 'B7'", "the arrows go over cells made one");
    // changed on a sheet, taken back from another
    await p.run("p.querySelector('.over').focus()");
    await p.key("ArrowUp", 38);
    await p.run("p.querySelector('[aria-label=Undo]').click()");
    await p.until("p.view.sheet === 0 && p.view.still && p.querySelector('.pv-line .name').textContent === 'C8'", "undo goes to the sheet that was changed");
    await p.run("window.other = true");
    await p.run(`${save}.click()`);
    await p.until("p.querySelector('.pv-line-said').textContent.includes('Both versions are kept')", "another device's version is told of");
  }
  await p.run("p.end()");
  hold(await p.run("window.asked.at(-1).do") === "close", `the app lets go of it ${at}`);
  });
  piece("documents", async (p, tab) => {
  await p.show("report.docx");
  await p.keep(`document-${width}`);
  hold(await p.run("p.querySelector('.size').textContent") === "3 pages. Not shown: text deleted in tracked changes", `a document's pages, and what isn't shown ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(await p.run("[...p.querySelectorAll('.sheet :is(h1, h2)')].map((h) => h.localName + h.textContent).join()") === "h1Annual report,h2Figures", `its headings are headings ${at}`);
  hold(await p.run("[...p.querySelectorAll('.sheet .foot')].map((f) => f.textContent).join()") === "Page 1,Page 2,Page 3", `each page has its number ${at}`);
  hold(await p.run("[...p.querySelectorAll('.sheet .mark')].map((m) => m.textContent).join(' ')") === "1. 2. 2.a) 3. •", `its lists are counted ${at}`);
  await p.run("[...p.querySelectorAll('.sheet a')].find((a) => a.textContent === 'A link').click()");
  await p.until("document.querySelector('.pv-where')", "where a link leads");
  hold(await p.run("document.querySelector('.pv-where span').textContent") === "https://example.org/a?b=1&c=2" && await p.run("window.ran === undefined && ![...p.querySelectorAll('.sheet a')].some((a) => a.textContent === 'no link' || a.href)"), `a link says where it leads and goes nowhere ${at}`);
  await p.key("Escape", 27);
  await p.run("p.querySelector('.sheet canvas').scrollIntoView({ block: 'center' })");
  await p.until("p.querySelector('.sheet canvas.drawn')", "the picture of a page");
  await p.rest();
  hold(share(await p.keep(`document-picture-${width}`), BLUE) > 0.02, `its picture is drawn ${at}`);
  await p.run("[...p.querySelectorAll('.sheet a')].find((a) => a.textContent === 'To the end').click()");
  await p.rest();
  hold(await p.run("(() => { const e = [...p.querySelectorAll('.sheet p')].find((x) => x.textContent === 'The end.').getBoundingClientRect(), b = p.querySelector('.pv-paper').getBoundingClientRect(); return e.top >= b.top - 1 && e.bottom <= b.bottom + 1; })()"), `a link inside it goes there ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no document is wider than the window ${at}`);
  await p.show("letter.odt");
  await p.keep(`letter-${width}`);
  hold(await p.run("p.querySelector('.sheet h1')?.textContent === 'A letter' && p.querySelectorAll('.sheet td').length === 3"), `an OpenDocument text ${at}`);
  await p.show("report.docx", "report2.docx");
  const after = await p.run("[...p.querySelectorAll('.side:not([hidden]) h1')].map((h) => h.textContent).join()");
  await tab("Before");
  hold(after === "Another title" && await p.run("[...p.querySelectorAll('.side:not([hidden]) h1')].map((h) => h.textContent).join()") === "Annual report", `a document before and after ${at}: ${after}`);
  await p.show("cut.docx");
  hold(await p.run("p.innerText") === "This file's package is damaged.\nthe text of cut.docx", `a damaged document says so ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  });
  piece("code", async (p) => {
  // code
  await p.show("clamp.fg");
  await p.keep(`code-${width}`);
  hold(await p.run("p.querySelector('.size').textContent") === "Assembly, 5 parameters", `what a .fg file is ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(await p.run("[...p.querySelectorAll('.line')].map((l) => l.lastChild.textContent).join('\\n')") === part.trimEnd(), `its text is whole ${at}`);
  hold(await p.run("[...p.querySelectorAll('.code a')].map((a) => a.getAttribute('href')).join()") === "#blob/parts/arm.fg", `a file it names is a link, one outside is none ${at}`);
  hold(await p.run("!p.querySelector('img') && window.ran === undefined"), `its markup is text ${at}`);
  await p.show("long.fg");
  await p.until("p.querySelectorAll('.line').length === 6400", "every line");
  await p.run("[...p.querySelectorAll('.pv-params button')].at(-1).click()");
  await p.rest();
  hold(await p.run("(() => { const r = p.querySelector('.line.at').getBoundingClientRect(); return r.top >= 0 && r.bottom <= innerHeight; })()"), `a parameter goes to its line ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no line is wider than the window ${at}`);
  });
  piece("KiCad", async (p, tab) => {
  // KiCad's
  const wire = (r, g, bl) => g > r + 60 && g > bl + 60, paper = (r, g, bl) => r > 235 && g > 235 && bl > 225, body = (r, g, bl) => r > 240 && g > 240 && bl > 170 && bl < 215;
  await p.show("lamp.kicad_sch");
  const sheet = await p.keep(`schematic-${width}`);
  hold(share(sheet, paper) > 0.2 && share(sheet, body) > 0.002 && share(sheet, wire) > 0.00005, `a schematic is drawn ${at}: ${[paper, body, wire].map((c) => share(sheet, c))}`);
  if (coarse) await p.run("p.querySelector('c-iconbutton[label=Sheets] button, c-iconbutton:last-child button').click()");
  hold(await p.run("[...p.querySelectorAll('.pv-list a')].map((a) => a.textContent + a.getAttribute('href')).join()") === "power#blob/sub/power.kicad_sch", `its sheets are links ${at}: ${await p.run("p.querySelector('.pv-list').innerHTML")}`);
  // closer, the letters are drawn sharp and not only stretched
  await p.run("p.view.to([85, 80, 120, 115], 0)");
  const near = await p.keep(`schematic-near-${width}`);
  hold(share(near, body) > 0.05, `closer by ${at}`);
  await p.show("lamp.kicad_pcb");
  hold(await p.run("p.querySelector('.size').textContent") === "40 × 30 mm", `a board's size ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(share(await p.keep(`board-${width}`), copper) > 0.001, `a board is drawn ${at}`);
  if (coarse) await p.run("p.querySelector('c-iconbutton:last-child button').click()");
  await p.run("[...p.querySelectorAll('.pv-list button')].find((x) => x.textContent === 'F.Cu').click()");
  await p.until("p.view.still", "the layer gone");
  hold(share(await p.keep(`board-without-${width}`), copper) < 0.0003, `a layer is hidden ${at}`);
  await p.show("lamp.kicad_mod");
  await p.keep(`footprint-${width}`);
  await p.show("lamp.kicad_sym");
  hold(await p.run("p.querySelector('.size').textContent") === "30 symbols" && await p.run("p.querySelectorAll('.pv-list button').length") === 30, `a library's symbols ${at}`);
  hold(share(await p.keep(`symbols-${width}`), body) > 0.02, `a library opens at its first symbol ${at}`);
  for (const kind of ["sch", "pcb"]) {
    await p.show(`lamp.kicad_${kind}`, `lamp2.kicad_${kind}`);
    await p.keep(`${kind}-beside-${width}`);
    await tab("Overlay");
    await p.rest();
    const o = await p.keep(`${kind}-over-${width}`);
    hold(share(o, GREEN) > 0.0003 && (kind === "sch" || share(o, RED) > 0.0003), `what came and went of a ${kind} ${at}`);
  }
  });
  piece("layers", async (p, tab) => {
  // a layer as it goes to be made, its holes, and a drawing with its layers
  await p.show("copper.gbr");
  hold(await p.run("p.querySelector('.size').textContent") === "58 × 28 mm", `a Gerber layer's size ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(share(await p.keep(`gerber-${width}`), copper) > 0.02, `copper is drawn ${at}`);
  await p.show("copper2.gbr", "copper.gbr");
  await tab("Overlay");
  await p.rest();
  hold(share(await p.keep(`gerber-over-${width}`), GREEN) > 0.0003, `a pad that came ${at}`);
  await p.show("holes.drl");
  hold(await p.run("[...p.querySelectorAll('.pv-list button')].map((b) => b.textContent).join('; ')") === "0.6 mm, 2; 1 mm, 1; 3.2 mm, 2", `holes by their tools ${at}`);
  await p.keep(`holes-${width}`);
  await p.show("plate.dxf");
  hold(await p.run("[...p.querySelectorAll('.pv-list button')].filter((b) => b.ariaPressed === 'false').map((b) => b.textContent).join()") === "HIDDEN", `a layer that is off in the file is off ${at}`);
  const yellow = (r, g, bl) => r > 150 && g > 150 && bl < 90;
  const noted = share(await p.keep(`dxf-${width}`), yellow);
  hold(noted > 0.0003, `what is written on a drawing ${at}`);
  if (coarse) await p.run("p.querySelector('c-iconbutton:last-child button').click()");
  await p.run("[...p.querySelectorAll('.pv-list button')].find((x) => x.textContent === 'NOTES').click()");
  await p.until("p.view.still", "the notes gone");
  hold(share(await p.keep(`dxf-without-${width}`), yellow) < noted / 5, `a drawing's layer is hidden ${at}`);
  await p.show("plate.dxf", "plate2.dxf");
  await tab("Overlay");
  await p.rest();
  hold(share(await p.keep(`dxf-over-${width}`), GREEN) > 0.0003, `a circle that came ${at}`);
  await p.show("cut.dxf");
  hold(await p.run("p.dataset.state === 'plain' && p.innerText.endsWith('the text of cut.dxf')"), `a damaged drawing gives way ${at}`);
  await p.show("cut.kicad_sch");
  hold(await p.run("p.dataset.state === 'plain' && p.innerText.endsWith('the text of cut.kicad_sch')"), `a damaged one gives way ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `no drawing is wider than the window ${at}`);
  // notes before a table are none of its rows, and tell when they change
  await p.show("noted.csv");
  hold(await p.run("p.querySelector('.pv-notes').innerText") === "# rings, for bores\n# units: mm" && await p.run("p.querySelector('.size').textContent") === "1 row, 2 columns" && await p.run("p.querySelector('.top .c').textContent") === "size", `a table's notes ${at}: ${await p.run("p.innerText")}`);
  await p.show("noted.csv", "noted2.csv");
  hold(await p.run("p.querySelector('.size').textContent") === "The same cells, notes changed" && await p.run("p.querySelector('.pv-notes .new').textContent") === "# units: inch", `changed notes ${at}: ${await p.run("p.innerText")}`);
  await p.keep(`notes-${width}`);
  await p.show("empty.gbr");
  hold(await p.run("p.innerText") === "There is nothing drawn in this file.\nthe text of empty.gbr", `an empty layer says so ${at}: ${await p.run("p.innerText")}`);
  });
  piece("DWG and OBJ", async (p, tab) => {
  // a DWG drawing, as the app drew it, its text there meanwhile
  await p.show("plan.dwg");
  hold(await p.run("p.innerText").then((t) => t.includes("5000 × 4000 mm") && (width < 640 || t.includes("Doors")) && t.includes("1 item not shown")), `a DWG drawing's size and layers ${at}: ${await p.run("p.innerText")}`);
  hold(share(await p.keep(`dwg-${width}`), (r, g, bl) => r > 150 && g < 110 && bl < 110) > 0.0001, `a DWG drawing in its colours ${at}`);
  await p.show("plan.dwg", "plan2.dwg");
  await tab("Overlay");
  await p.keep(`dwg-over-${width}`);
  // an OBJ model in the colours of the materials file beside it
  await p.show("cad/nut.obj");
  hold(await p.run("p.querySelector('.size').textContent") === "60 × 40 × 16" && await p.run("[...p.querySelectorAll('.pv-list .pv-eye')].map((b) => b.textContent).join()") === "plate,nut", `an OBJ model's size and parts ${at}: ${await p.run("p.innerText")}`);
  const inColour = await p.keep(`obj-${width}`);
  hold(share(inColour, (r, g, bl) => bl > 90 && bl > r * 1.8) > 0.01 && share(inColour, (r, g, bl) => r > 110 && r > bl * 2) > 0.004, `an OBJ model in its colours ${at}`);
  await p.show("cad/nut.obj", "cad/nut2.obj");
  await p.keep(`obj-change-${width}`);
  await p.show("odd.obj");
  hold(await p.run("p.innerText") === "This is not an OBJ model.\nthe text of odd.obj", `another kind of .obj gives way ${at}: ${await p.run("p.innerText")}`);
  });
  piece("robots", async (p) => {
  // a robot, of meshes beside it
  await p.show("urdf/arm.urdf");
  hold(await p.run("[...p.querySelectorAll('.pv-list .pv-eye')].map((b) => b.textContent).join()") === "foot,upper,lower,hand", `a robot's links ${at}`);
  hold(await p.run("p.querySelector('.size').textContent") === "330 × 200 × 290 mm", `a robot's size ${at}: ${await p.run("p.querySelector('.size').textContent")}`);
  hold(share(await p.keep(`robot-${width}`), (r, g, bl) => r > 120 && g > 40 && g < 160 && bl < 90) > 0.008, `a robot in its colours ${at}`);
  await p.show("urdf/arm.urdf", "urdf/arm2.urdf");
  await p.rest();
  await p.keep(`robot-change-${width}`);
  await p.show("gone.urdf");
  hold(await p.run("p.dataset.state === 'plain' && p.innerText.includes(\"aren't in this repository\") && p.innerText.endsWith('the text of gone.urdf')"), `a robot without its meshes gives way ${at}`);
  });
  piece("assemblies", async (p, tab) => {
  // an assembly: its parts, shown and hidden
  await p.show("stand.step");
  if (coarse) { hold(await p.run("p.querySelector('.pv-list').hidden"), `the parts are closed at first ${at}`); await p.run("[...p.querySelectorAll('c-iconbutton')].at(-1).click()"); }
  const whole_ = await p.keep(`stand-${width}`), named = () => p.run("[...p.querySelectorAll('.pv-eye')].map((r) => r.textContent + ' ' + r.ariaPressed).join()"), press = async (n) => { await p.run(`[...p.querySelectorAll('.pv-eye')].find((r) => r.textContent === ${JSON.stringify(n)}).click()`); await p.until("p.view.still", n); await p.rest(); };
  hold(await named() === "Stand true,Plate true,Left post true,Right post true" && await p.run("p.querySelector('.size').textContent") === "60 × 40 × 24 mm", `an assembly and its parts ${at}: ${await named()}`);
  hold(share(whole_, RED) > 0.03 && share(whole_, BLUE) > 0.002, `a face has its own colour ${at}`);
  await press("Plate");
  hold(await named() === "Stand mixed,Plate false,Left post true,Right post true", `one is hidden ${at}: ${await named()}`);
  await p.until("p.view.still", "without it");
  const some = await p.keep(`stand-hidden-${width}`);
  hold(share(some, RED) < 0.001 && share(some, GREY) > 0.005, `and not drawn, the others are ${at}: ${share(some, RED)}`);
  await press("Stand"); // all again
  hold(share(await p.keep(`stand-again-${width}`), RED) > 0.03, `all of it is back ${at}`);
  await press("Stand"); // none
  hold(await named() === "Stand false,Plate false,Left post false,Right post false" && share(await p.keep(`stand-none-${width}`), RED) < 0.001, `nothing is a picture too ${at}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `nor is an assembly wider than the window ${at}`);
  // the other kinds the same program reads
  for (const n of ["stand.IGS", "stand.x_t"]) { await p.show(n); hold(await p.run("p.querySelector('.size').textContent") === "60 × 40 × 24 mm", `${n} is drawn ${at}: ${await p.run("p.innerText")}`); }
  await p.show("stand.step", "stand2.step");
  await tab("Overlay");
  await p.rest();
  hold(share(await p.keep(`stand-over-${width}`), GREEN) > 0.004, `what came to an assembly ${at}`);
  });
  piece("what is said", async (p, tab) => {
  // what is said of a change is what was looked at, and no more
  const said = async (...names) => { await p.show(...names); await p.until("p.querySelector('.pv-keys > span:last-child').textContent", "what is said"); return p.run("[...p.querySelectorAll('.pv-keys:not([hidden]) > span:not([hidden])')].map((s) => s.textContent).join()"); };
  const words = [await said("stand.step", "stand3.step"), await said("block.stl", "block2.stl"), await said("block.stl", "block.stl"), await said("stand.step", "stand.step")];
  hold(words.join("; ") === "Colours changed, names changed, no difference above 0.006 mm; No difference above 0.01 mm; The same file; Nothing drawn has changed", `what is said of a change ${at}: ${words.join("; ")}`);
  await p.show("stand.step", "stand3.step");
  await tab("Overlay");
  await p.rest();
  const painted = await p.keep(`stand-painted-${width}`);
  hold(share(painted, GREEN) > 0.002 && share(painted, RED) < 0.001, `the parts of another colour have it, the rest none ${at}: ${share(painted, GREEN)} ${share(painted, RED)}`);
  hold(await p.run("document.documentElement.scrollWidth <= innerWidth"), `nor are its words wider than the window ${at}`);
  const cut = await p.run("(() => { const w = p.getBoundingClientRect(); return [...p.querySelectorAll('.pv-head *')].filter((e) => e.checkVisibility()).filter((e) => { const r = e.getBoundingClientRect(); return r.right > w.right + 1 || r.left < w.left - 1; }).map((e) => e.localName).join(); })()");
  hold(cut === "", `its words and tools are all in sight ${at}: ${cut}`);
  await p.run("wrong.length = 0");
  await p.show("none.step");
  hold(await p.run("wrong.join()") === "", `a file with no shapes is no fault of the page ${at}: ${await p.run("wrong.join()")}`);
  hold(await p.run("p.innerText") === "This model needs more memory than a preview may use.\nthe text of none.step", `one with no shapes says why, and its text is there ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  });
  piece("ForgeCAD", async (p, tab) => {
  // a ForgeCAD document: its solid, with its code there from the start
  await p.run("window.gate = new Promise((r) => { window.drawnNow = r; }), 0");
  await p.run('window.show("post.fg")');
  await p.until("p.querySelector('.pv-ways button')", "its ways, while it is drawn");
  await tab("Code");
  await p.until("p.querySelectorAll('.line').length === 2", "its code, while it is drawn");
  await p.keep(`forge-code-${width}`);
  hold(await p.run("p.innerText.includes('a post') && [...p.querySelectorAll('.pv-head')].filter((e) => e.checkVisibility()).length === 1"), `its code is there meanwhile, under one bar ${at}`);
  await p.run("drawnNow()");
  await p.until("p.dataset.state === 'done'", "it is drawn");
  hold(await p.run("p.querySelector('.line').checkVisibility()"), `who reads the code goes on reading ${at}`);
  await tab("3D");
  await p.rest();
  hold(share(await p.keep(`forge-${width}`), RED) > 0.03, `then its solid is drawn ${at}`);
  hold(await p.run("!p.querySelector('.line')?.checkVisibility()"), `and the code put away ${at}`);
  await p.show("post.fg", "post2.fg");
  hold(share(await p.keep(`forge-beside-${width}`), RED) > 0.02, `both solids of a change ${at}`);
  await tab("Code");
  hold(await p.run("p.innerText.includes('the text of post.fg')"), `and the change of its code ${at}`);
  await p.show("broken.fg");
  await p.until("p.querySelectorAll('.line').length === 2", "the code of one that isn't built");
  hold(await p.run("p.querySelector('.pv-said').innerText") === "Line 2: no c here", `one that isn't built says why, over its code ${at}`);
  await p.keep(`forge-broken-${width}`);
  await p.show("broken.fg", "post.fg");
  hold(await p.run("p.innerText") === "Before the change: Line 2: no c here\nthe text of broken.fg", `which of the two isn't built ${at}: ${JSON.stringify(await p.run("p.innerText"))}`);
  await p.run("asked.length = 0, window.show('sheet.fg')");
  await p.until("p.querySelectorAll('.line').length === 2", "a drawing's code");
  hold(await p.run("asked.length === 0 && p.querySelector('.size').textContent === 'Drawing'"), `a drawing has no solid to ask for ${at}`);
  });
  piece("lost", async (p) => {
  // lost, and back
  await p.show("large.stl");
  await p.run("window.lost = p.view.lose(), lost.loseContext()");
  await p.until("card === 'lost'", "the page is told that its picture is lost");
  await p.run("lost.restoreContext()");
  await p.until("card === 'restored'", "and that it is given back");
  await p.rest();
  hold(share(await p.keep(`back-${width}`), GREY) > 0.05, `a picture lost and given back is drawn again ${at}`);
  await p.run("lost.loseContext()");
  await p.until("p.dataset.state === 'plain'", `a picture lost for good leaves the text ${at}`);
  });
}
{
  // What is held of a file, by its reader, its picture and its element: none
  // of it is there after a lock, nor after the file is left
  const more = `window.readers = new Set(); window.pictures = new Set(); window.addresses = new Set(); window.bitmaps = [];
    { const real = Worker.prototype, on = Object.getOwnPropertyDescriptor(real, "onmessage"); Object.defineProperty(real, "onmessage", { set(f) { on.set.call(this, (m) => { for (const one of [m.data?.old, m.data?.now]) for (const b of [one?.whole, one?.small]) if (b) bitmaps.push(b); for (const b of [m.data?.picture, m.data?.bitmap]) if (b?.width) bitmaps.push(b); return f(m); }); } }); }
    { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); readers.add(this); } terminate() { readers.delete(this); super.terminate(); } }; }
    { const made = URL.createObjectURL, gone = URL.revokeObjectURL; URL.createObjectURL = (b) => { const u = made.call(URL, b); addresses.add(u); return u; }; URL.revokeObjectURL = (u) => { addresses.delete(u); gone.call(URL, u); }; }
    HTMLCanvasElement.prototype.getContext = ((real) => function (kind, ...a) { const c = real.call(this, kind, ...a); if (c && kind.startsWith("webgl")) pictures.add(c); return c; })(HTMLCanvasElement.prototype.getContext);`;
  const holds = (p) => () => p.run("JSON.stringify([readers.size, [...pictures].filter((c) => !c.isContextLost()).length, addresses.size, bitmaps.filter((x) => x.width).length, p.childNodes.length, p.of ?? null, p.view ?? null, p.leave ?? null].map((v) => (v === null ? 0 : typeof v === 'number' ? v : 1)))");
  const NONE = "[0,0,0,0,0,0,0,0]", lock = "window.dispatchEvent(new CustomEvent('commonty-locked'))";
  for (const names of [["parts.3mf"], ["plate.stl", "plate2.stl"], ["board.png", "board2.png"], ["flower.svg"], ["stock.csv"], ["stock.csv", "stock2.csv"], ["clamp.fg"], ["lamp.kicad_sch"], ["lamp.kicad_pcb", "lamp2.kicad_pcb"], ["stand.step"], ["budget.xlsx"], ["report.docx"], ["report.docx", "report2.docx"]]) job(`${names} locked and left`, { width: 1000, height: 700 }, async (p) => {
    const held = holds(p);
    await p.show(...names);
    hold(await held() !== NONE, `${names} is held while it is shown`);
    await p.run(lock);
    hold(await held() === NONE, `nothing of ${names} is held after a lock: ${await held()}`);
    await p.show(...names);
    hold(await p.run("p.dataset.state") === "done", `${names} opens again after an unlock`);
    await p.run("p.remove()");
    await p.until("p.over", `${names} is let go of once it is left`);
    hold(await held() === NONE, `nothing of ${names} is held once it is left: ${await held()}`);
  }, more);
  job("locked while it is read", { width: 1000, height: 700 }, async (p) => {
  const held = holds(p);
  await p.give("large.stl");
  await p.run('window.show("large.stl").then(() => 0)');
  await p.until("readers.size", "a file is being read");
  await p.run(lock);
  hold(await held() === NONE, `nothing is held of a file locked while it is read: ${await held()}`);
  // the same file read from its start to its end meanwhile: all that could
  // still come of the first has come
  await p.run("window.first = p, 0");
  await p.show("large.stl");
  hold(await p.run("p !== first && p.dataset.state === 'done' && first.over && !first.childNodes.length && !first.of && !first.view && !first.leave"), "nor is any of it on the page after the lock");
  await p.run(lock);
  hold(await held() === NONE, `nor does any of it come after the lock: ${await held()}`);
  }, more);
}
{
  // made anew, an SVG looks as the file does: both drawn by the browser
  job("an SVG as the file is", { width: 1000, height: 700 }, async (p) => {
  await p.give("long.svg");
  for (const name of ["rich.svg", "flower.svg", "long.svg"]) {
    const off = await p.run(`(async () => {
      const { svg, address } = await import("/shared/preview/read/svg.js"), file = made[${JSON.stringify(name)}], b = Uint8Array.from(atob(file), (c) => c.charCodeAt(0)), { w, h, slices } = svg(b), k = 4;
      const drawn = async (list) => { const c = Object.assign(document.createElement("canvas"), { width: w * k, height: h * k }), q = c.getContext("2d"); for (const src of list) { const i = new Image(); i.src = src; await i.decode(); q.drawImage(i, 0, 0, w * k, h * k); } return q.getImageData(0, 0, w * k, h * k).data; };
      const text = new TextDecoder().decode(b).replace("<svg ", '<svg width="' + w + '" height="' + h + '" '), a = await drawn([address(text)]), z = await drawn(slices.map(address));
      let off = 0, ink = 0; for (let i = 0; i < a.length; i += 4) { if (a[i + 3]) ink++; if (Math.max(...[0, 1, 2, 3].map((c) => Math.abs(a[i + c] - z[i + c]))) > 24) off++; }
      return JSON.stringify({ slices: slices.length, ink: ink / (a.length / 4), off: off / (a.length / 4) });
    })()`).then(JSON.parse);
    hold(off.ink > 0.1 && off.off < 0.001 && (name !== "long.svg" || off.slices > 3), `${name} is drawn as the file is: ${JSON.stringify(off)}`);
  }
  await p.show("rich.svg");
  await p.keep("rich");
  });
}
{
  // one that takes for ever is stopped, and its text shown
  job("a drawing that takes for ever", { width: 1000, height: 700 }, async (p) => {
  await p.show("long.svg");
  hold(await p.run("p.innerText") === "This drawing takes too long to be shown here.\nthe text of long.svg", `a drawing that takes too long gives way: ${JSON.stringify(await p.run("p.innerText"))}`);
  }, "CanvasRenderingContext2D.prototype.getImageData = ((real) => function (...a) { const t = performance.now(); while (performance.now() - t < 1500); return real.apply(this, a); })(CanvasRenderingContext2D.prototype.getImageData);");
}
{
  // a worker that lives on after the picture has a time to answer in as well
  job("a reader that answers no more", { width: 1000, height: 700 }, async (p) => {
  await p.show("stock.csv");
  await p.until("p.querySelectorAll('.r:not(.top) .c').length", "the first cells");
  await p.until("due.size === 0", "each answer ends its wait");
  hold(await p.run("p.dataset.state === 'done' && readers.size === 1"), "a table that answers stays, and so does its reader");
  await p.run("mute = true, p.querySelector('.pv-table').scrollTop = 90000");
  await p.until("p.dataset.state === 'plain'", "a table that answers no more gives way");
  hold(await p.run("p.innerText") === "This table takes too long to be shown.\nthe text of stock.csv" && await p.run("readers.size") === 0, `it says so, and its reader is ended: ${JSON.stringify(await p.run("p.innerText"))}`);
  await p.run("mute = false, 0");
  for (const [name, why, from] of [["large.xlsx", "This spreadsheet takes too long to be shown.", ".over"], ["report.docx", "This document takes too long to be shown.", ".pv-paper"]]) {
    await p.show(name);
    await p.until("due.size === 0", "each answer ends its wait");
    await p.run(`mute = true, p.querySelector('${from}').scrollTop = 1e6`);
    if (name === "report.docx") await p.run("mute = true, p.querySelector('.sheet canvas').scrollIntoView()");
    await p.until("p.dataset.state === 'plain'", `${name} that answers no more gives way`);
    hold(await p.run("p.innerText") === `${why}\nthe text of ${name}` && await p.run("readers.size") === 0, `it says so, and its reader is ended: ${JSON.stringify(await p.run("p.innerText"))}`);
    await p.run("mute = false, 0");
  }
  await p.show("lamp.kicad_pcb");
  await p.until("p.view.still", "the board is drawn");
  await p.until("due.size === 0", "each picture ends its wait");
  hold(await p.run("p.dataset.state === 'done' && readers.size === 1"), "a drawing that answers stays, and so does its reader");
  await p.run("mute = true, p.view.closer(9, 200, 200)");
  await p.until("p.dataset.state === 'plain'", "a drawing that answers no more gives way");
  hold(await p.run("p.innerText") === "This file takes too long to draw.\nthe text of lamp.kicad_pcb" && await p.run("readers.size") === 0, `it says so, and its reader is ended: ${JSON.stringify(await p.run("p.innerText"))}`);
  }, `window.mute = false; window.due = new Set();
    { const real = window.setTimeout, end = window.clearTimeout; window.setTimeout = (f, ms, ...a) => { const n = real(() => { due.delete(n); f(...a); }, mute && ms === 20000 ? 300 : ms); if (ms === 20000) due.add(n); return n; }; window.clearTimeout = (n) => { due.delete(n); end(n); }; }
    window.readers = new Set();
    { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); readers.add(this); } postMessage(...a) { if (!mute) super.postMessage(...a); } terminate() { readers.delete(this); super.terminate(); } }; }`);
}
{
  // an assembly's reader too
  job("an assembly's reader", { width: 1000, height: 700 }, async (p) => {
  await p.show("stand.step");
  hold(await p.run("readers.size") === 1, "an assembly's reader stays for its parts");
  await p.show("plate.stl");
  await p.until("readers.size === 0", "one without parts needs none, and the last is let go of");
  }, `window.readers = new Set(); { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); readers.add(this); } terminate() { readers.delete(this); super.terminate(); } }; }`);
}
{
  // a reader's answer that comes once the text stands in its place
  job("a late answer", { width: 1000, height: 700 }, async (p) => {
  await p.show("plate.stl");
  await p.run("p.view.lose().loseContext()");
  await p.until("p.dataset.state === 'plain'", "the text stands in the picture's place");
  const shown = await p.run("p.innerHTML");
  await p.run("window.first = p, told[0][0].dispatchEvent(new MessageEvent('message', { data: told[0][1] })), told[0][0].dispatchEvent(new ErrorEvent('error', { message: 'late' }))");
  // (a picture of it, begun after the answer, is drawn by then)
  await p.run(`import("/shared/preview/preview.js").then(({ preview }) => { window.p = preview({ id: "again", name: "plate.stl", size: 1, bytes: async () => made["plate.stl"], plain: () => null }); document.body.append(window.p); })`);
  await p.until("p !== first && p.dataset.state === 'done'", "another is drawn");
  await p.rest();
  hold(shown.includes("the text of plate.stl") && await p.run("first.innerHTML") === shown && await p.run("first.dataset.state") === "plain", "a late answer draws nothing over the text");
  // an ending that is a word of the language is no kind of file
  hold(await p.run(`import("/shared/preview/preview.js").then(({ preview, changed }) => ["a.constructor", "a.__proto__", "a.toString", "stl", "a.stl.txt"].every((name) => [preview, changed].every((f) => f({ id: name, name, bytes: 1, now: 1, plain: () => null }) === null)))`), "a file of no known kind has no viewer");
  }, `window.told = [];
    { const real = Worker; window.Worker = class extends real { constructor(...a) { super(...a); this.addEventListener("message", ({ data }) => { if (data.is === "done") told.push([this, data]); }); } }; }`);
}
{
  job("without WebGL", { width: 1000, height: 700 }, async (p) => {
  await p.show("plate.stl");
  hold(await p.run("p.innerText") === "This device can't draw 3D here.\nthe text of plate.stl", "without WebGL the text is shown");
  }, "HTMLCanvasElement.prototype.getContext = ((real) => function (kind, ...a) { return kind.startsWith('webgl') ? null : real.call(this, kind, ...a); })(HTMLCanvasElement.prototype.getContext);");
}
{
  // a window made narrow and wide again under each: nothing goes wrong in the
  // page, a notice that a size was changed while sizes were told among it
  for (const names of [["parts.3mf"], ["plate.stl", "plate2.stl"], ["board.png", "board2.png"], ["flower.svg"], ["stock.csv"], ["stock.csv", "stock2.csv"], ["clamp.fg"], ["stand.step"], ["lamp.kicad_sch"], ["lamp.kicad_pcb"], ["lamp.kicad_pcb", "lamp2.kicad_pcb"], ["lamp.kicad_sym"], ["budget.xlsx"], ["report.docx"]]) job(`${names.join(" and ")} in other windows`, { width: 1100, height: 800 }, async (p) => {
    await p.show(...names);
    for (const [w, h] of [[390, 844], [1100, 800], [641, 500], [640, 500], [1100, 300]]) await p.size(w, h);
    const wrong = await p.run("wrong.splice(0).join('; ')");
    hold(wrong === "", `${names.join(" and ")} in a window of another size: ${wrong}`);
  });
}
// a change is as high as its window: brought to the top, all of it is seen
for (const [width, height, coarse] of [[1280, 800, false], [1024, 600, false], [390, 844, true]]) {
  const more = "window.placed = false;", placed = (p) => p.run(`(async () => { if (placed) return; placed = true; const { el } = await import("/kit/dom.js"); document.body.style.margin = 0;
    const show = window.show; window.show = async (...a) => { await show(...a); const view = el("div"); view.style.cssText = "height: 100vh; overflow: auto"; const gap = (px) => { const g = el("div"); g.style.height = px + "px"; return g; };
      document.body.replaceChildren(view); view.append(gap(420), window.p, gap(40)); }; })()`);
  // (a table is as high as its rows, at most this)
  const whole = "(() => { const { top, bottom } = p.querySelector('.pv').getBoundingClientRect(), pic = p.querySelector('.pv-3d, .pv-pic, .pv-table, .pv-sheet, .pv-paper').getBoundingClientRect(); return Math.round(top) === 12 && bottom <= innerHeight && bottom > innerHeight - 30 && pic.height > innerHeight * 0.45 && pic.bottom <= bottom ? '' : [top, bottom, pic.height, pic.bottom, innerHeight].map(Math.round).join(); })()";
  for (const names of [["plate.stl", "plate2.stl"], ["lamp.kicad_pcb", "lamp2.kicad_pcb"], ["stand.step", "stand2.step"], ["board.png", "board2.png"], ["stock.csv", "stock2.csv"], ["budget.xlsx", "budget2.xlsx"], ["report.docx", "report2.docx"]]) job(`${names.join(" and ")} as high as ${width}x${height}`, { width, height, coarse }, async (p) => {
    await placed(p);
    await p.show(...names);
    await p.run("p.querySelector('.pv-path').click()");
    await p.rest();
    const off = await p.run(whole);
    hold(off === "" || (names[0] === "stock.csv" && +off.split(",")[1] <= height), `${names.join(" and ")} fill a window of ${width}x${height}: ${off}`);
    await p.keep(`fit-${names[0].split(".").pop()}-${width}`);
    if (names[0] === "stock.csv") return;
    // both fill their half, where their names are, in a window of another size too
    await p.size(700, 900);
    const then = await p.run(whole);
    hold(then === "", `${names.join(" and ")} stay whole in a window made 700x900: ${then}`);
    await p.keep(`fit-${names[0].split(".").pop()}-${width}-then`);
  }, more);
}
await all();
await b.close();
site.close();
took.sort((a, z) => z[0] - a[0]);
console.log(`${count} checks in ${took.length} parts; the longest: ${took.slice(0, 5).map(([ms, name]) => `${name} ${(ms / 1000).toFixed(1)} s`).join(", ")}`);
if (failed.length) { console.error(`${failed.length} of the viewers' checks failed`); process.exit(1); }
console.log("the viewers draw, compare and give way to the text");
