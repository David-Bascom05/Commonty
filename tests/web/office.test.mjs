// Word, Excel and OpenDocument files (app/web/shared/preview/read): what is
// made of files made up here, and of damaged and hostile ones.
// docs/design/previews.md names the threats these hold.
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { areas, now, sheetsOf } from "../../app/web/shared/preview/read/chart.js";
import { docx } from "../../app/web/shared/preview/read/docx.js";
import { format, general } from "../../app/web/shared/preview/read/format.js";
import { ods } from "../../app/web/shared/preview/read/ods.js";
import { odt } from "../../app/web/shared/preview/read/odt.js";
import { plot, pointed, ticks } from "../../app/web/shared/preview/read/plot.js";
import { filtered, values } from "../../app/web/shared/preview/read/filter.js";
import { closed, fixes, takes } from "../../app/web/shared/preview/read/typed.js";
import { xlsx } from "../../app/web/shared/preview/read/xlsx.js";
import * as made from "./preview/office.mjs";
import { png, wrapped } from "./preview/pictures.mjs";
import { packed } from "./preview/shapes.mjs";
import { worked } from "./preview/soon.mjs";

const blue = png(24, 12, () => [30, 90, 160, 255]), DAY = "dd/mm/yyyy";
const refused = (f, why) => assert.rejects(async () => f(), (e) => { assert.ok(e instanceof Bad, e.stack); assert.match(e.message, why); return true; });
function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; }; }
const cellsOf = (s, rows = s.shown, columns = s.lefts.length - 1) => { const out = {}; for (const c of s.grid.block(0, Math.min(rows, 64), 0, columns)) out[`${c.r},${c.c}`] = c; return out; };
const one = async (inside, more = {}) => { const b = await xlsx(made.xlsx({ styles: made.LOOKS, sheets: [["One", inside, more.names]], ...more }), DAY); return b.sheet(0); };
const wordsOf = (blocks) => blocks.map((b) => (b.is === "table" ? b.rows.map((r) => r.cells.map((c) => wordsOf(c.blocks).join("/")).join("|")) : (b.mark ? `[${b.mark.text}]` : "") + b.runs.map((r) => (r.box ? `{${wordsOf(r.box)}}` : r.text ?? (r.br ? "\n" : r.tab ? "\t" : r.picture !== undefined ? "(picture)" : r.field ? `<${r.field}>` : "?"))).join(""))).flat();
const soon = async (f, what, ms = 5000) => { const took = worked(); await f(); assert.ok(took() < ms, `${what}: ${took()} ms`); };

test("numbers are written as Excel writes them", () => {
  for (const [code, value, want] of [["0.00", 1.005, "1.01"], ["#,##0", 1234567.5, "1,234,568"], ["#,##0.00", -1234.5, "-1,234.50"], ["0%", 0.256, "26%"], ["0.0%", -0.0004, "0.0%"], ["#,##0;(#,##0)", -5, "(5)"],
    ["0.00E+00", 12345, "1.23E+04"], ["##0.0E+0", 12345, "12.3E+3"], ["# ?/?", 1.5, "1 1/2"], ["#.##", 0.5, ".5"], ["#", 0, ""], ['"$"#,##0.00_);[Red]("$"#,##0.00)', -3.5, "($3.50)"], ["[$€-407] #,##0.00", 12, "€ 12.00"],
    ['0.0,,"M"', 12345678, "12.3M"], ["(000) 000-0000", 5551234567, "(555) 123-4567"], ['[>=100]"big";[<0]"neg";0', 150, "big"], ["@", "x", "x"], ["0;-0;;@", 0, ""], ["0;-0;;@", "a", "a"], ["0.00", -0.001, "0.00"], ["00000", 42, "00042"], ['General" kg"', -5, "-5 kg"], ["0", 2.5, "3"]]) assert.equal(format(code)(value).text, want, `${code} of ${value}`);
  assert.equal(format('"$"0;[Red]-0')(-2).colour, "#ff0000");
  for (const [v, want] of [[0.1 + 0.2, "0.3"], [123456789012, "1.23457E+11"], [-1.5, "-1.5"], [1 / 3, "0.333333333"]]) assert.equal(general(v), want);
});

test("days and hours are written as Excel writes them", () => {
  // its 29 February 1900 too, a day there never was
  for (const [code, value, want, from1904] of [["d mmm yyyy", 45000, "15 Mar 2023"], ["yyyy-mm-dd", 59, "1900-02-28"], ["yyyy-mm-dd", 60, "1900-02-29"], ["yyyy-mm-dd", 61, "1900-03-01"], ["dddd", 45000, "Wednesday"], ["yyyy-mm-dd", 0, "1904-01-01", true], ["h:mm AM/PM", 0.75, "6:00 PM"], ["[h]:mm:ss", 1.5, "36:00:00"], ["hh:mm:ss", 0.5 + 1 / 86400, "12:00:01"], ["d/m/yy h:mm", 45000.5, "15/3/23 12:00"]]) assert.equal(format(code, from1904)(value).text, want, `${code} of ${value}`);
  assert.equal(format("yyyy")(-1).text, "\0#"); // Excel's ####
});

test("a sheet: money, days, percent, widths, what stands still, and no hidden sheet", async () => {
  const book = await xlsx(made.budget(), DAY), s = await book.sheet(0), at = cellsOf(s);
  assert.deepEqual(book.names, ["Budget", "Merged"]);
  assert.deepEqual(book.left, ["a hidden sheet"]);
  assert.deepEqual([s.rows, s.columns, s.frozen], [61, 7, [1, 1]]);
  assert.deepEqual(["0,0", "1,1", "1,2", "3,2", "1,3"].map((k) => at[k].text), ["Item", "1-Jan-26", "$1,250.00", "($120.25)", "42.00%"]);
  assert.equal(at["3,2"].colour, "#ff0000");
  assert.deepEqual([book.looks[4].bold, book.looks[4].ground, book.looks[4].colour], [true, "#1d4470", "#ffffff"]);
  assert.deepEqual([s.lefts[1], s.lefts[2] - s.lefts[1], s.lefts[5] - s.lefts[4]], [126, 91, 64]);
  assert.equal(at["1,4"].room, 1); // a text runs over what is empty, up to the next cell
  const two = await book.sheet(1), of = cellsOf(two);
  assert.deepEqual(of["1,1"].over, [5, 3]);
  assert.equal(of["0,0"].link, "https://example.org/budget");
  assert.equal(of["2,0"].link, undefined); // javascript: is no link
  assert.deepEqual([of["2,0"].text, of["8,0"].text, of["8,1"].text], ["=1+1", "#DIV/0!", "TRUE"]);
  assert.deepEqual(two.left, ["charts"]);
});

test("a sheet: texts used by many cells, in parts, and without how they are read aloud", async () => {
  const s = await one('<sheetData><row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c><c r="C1" t="s"><v>7</v></c><c r="D1" t="str"><f>A1</f><v>a &amp;amp; b</v></c></row></sheetData>', { texts: ["<r><t>two </t></r><r><rPr><b/></rPr><t>parts</t></r>", "<t>東京</t><rPh sb=\"0\" eb=\"2\"><t>トウキョウ</t></rPh>"] });
  assert.deepEqual(["0,0", "0,1", "0,2", "0,3"].map((k) => cellsOf(s)[k].text), ["two parts", "東京", "", "a &amp; b"]);
});

test("what a sheet holds that isn't shown is said", async () => {
  const s = await one('<sheetData><row r="1"><c r="A1"><f>1+1</f></c></row></sheetData><conditionalFormatting/><legacyDrawing/>', { names: [["c", "comments", "../comments1.xml"]] });
  assert.deepEqual(s.left.sort(), ["colours that depend on values", "comments", "formulas saved without their result"]);
  const book = await xlsx(made.xlsx({ names: [["v", "vbaProject", "vbaProject.bin"]] }), DAY);
  assert.deepEqual(book.left, ["macros"]);
});

test("notes on cells: their words, those of a conversation with who said them, and the sheet reaches to them", async () => {
  const names = [["c", "comments", "../comments1.xml"], ["t", "threadedComment", "../threadedComments/threadedComment1.xml"]];
  const talk = '<ThreadedComments><threadedComment ref="B2" personId="{1}" id="{a}"><text>is it?</text></threadedComment><threadedComment ref="B2" personId="{2}" id="{b}" parentId="{a}"><text>yes &amp; no</text></threadedComment></ThreadedComments>';
  const list = made.noteFile([["C9", "so it is_x000D_\n<b>"].map((t) => t.replace("<b>", "&lt;b&gt;")), ["B2", "[Threaded comment]"], ["A1", " "]]).replace("</text>", "<rPh sb=\"0\" eb=\"1\"><t>aloud</t></rPh></text>");
  const of = { sheets: [["One", "<sheetData/>", names]], names: [["p", "person", "persons/person.xml"]], more: [["xl/comments1.xml", list], ["xl/threadedComments/threadedComment1.xml", talk], ["xl/persons/person.xml", '<personList><person displayName="Ann" id="{1}"/><person displayName="Bo" id="{2}"/></personList>']] };
  const s = await (await xlsx(made.xlsx(of), DAY)).sheet(0);
  assert.deepEqual(s.notes, [[0, 0, "Ann:", false], [1, 1, "Ann: is it?\nBo: yes & no", true], [8, 2, "Ann:\nso it is\n<b>", false]]);
  assert.ok(s.shown > 8 && s.lefts.length > 3 && !s.left.includes("comments"));
  // more than are taken is said
  const many = await (await xlsx(made.xlsx({ sheets: [["One", "<sheetData/>", [names[0]]]], more: [["xl/comments1.xml", made.noteFile(Array.from({ length: 10_001 }, (_, i) => [`A${i + 1}`, "x"]))]] }), DAY)).sheet(0);
  assert.ok(many.notes.length === 10_000 && many.left.includes("some notes"));
});

test("a block of a large sheet is the same however it is asked for", async () => {
  const all = Array.from({ length: 3000 }, (_, r) => [r, `Name ${r}`, null, r * 1.5]), s = await one(`<sheetData>${made.rows(all)}</sheetData>`);
  assert.equal(s.rows, 3000);
  const at = (r, c) => s.grid.block(Math.floor(r / 64) * 64, Math.floor(r / 64) * 64 + 64, 0, 26).find((x) => x.r === r && x.c === c)?.text;
  for (const r of [0, 63, 64, 1999, 2999]) assert.deepEqual([at(r, 0), at(r, 1), at(r, 2), at(r, 3)], [String(r), `Name ${r}`, undefined, String(r * 1.5)]);
});

test("OpenDocument: a sheet says what its program showed", async () => {
  const book = await ods(made.accounts()), s = await book.sheet(0), at = cellsOf(s);
  assert.deepEqual(book.names, ["Accounts", "More"]);
  assert.deepEqual([s.rows, s.columns, at["0,0"].text, at["0,0"].over, at["0,0"].link], [4, 2, "Year 2026", [1, 2], "https://example.org/"]);
  assert.deepEqual([at["1,0"].text, at["3,0"].text, at["3,1"].text, s.lefts[1]], ["12,50 €", "12,50 €", "50%", 192]);
  assert.equal(book.looks[at["3,1"].look].ground, "#ffff00");
  assert.equal(cellsOf(await book.sheet(1))["0,0"].text, "second");
});

test("a Word document: its pages, lists, tables, picture, links and notes", async () => {
  const p = await docx(made.report({ picture: blue })), [first, second, third] = p.pages;
  assert.equal(p.pages.length, 3);
  assert.deepEqual(wordsOf(first.blocks).slice(0, 7), ["Annual report", "Plain, bold, italic and marked1. A link no link To the end", "[1.]First", "[2.]Second", "[2.a)]Inside", "[3.]Third", "[•]A point"]);
  assert.deepEqual(wordsOf(second.blocks), ["Figures", "Item|Amount", "Rent|1,250|a", "480|b", "(picture)"]);
  assert.deepEqual(wordsOf(third.blocks), ["The end."]);
  // a list's numbers are in the letters of its words
  for (const b of first.blocks.filter((x) => x.mark)) assert.equal(p.looks[b.mark.look].face, p.looks[b.runs[0].look].face);
  assert.deepEqual([first.blocks[0].level, second.blocks[0].level], [1, 2]);
  const runs = first.blocks[1].runs, look = (t) => p.looks[runs.find((r) => r.text === t).look];
  assert.ok(look("bold").bold && look("italic").italic && look("marked").mark === "#ffff00" && !look("Plain, ").bold);
  assert.deepEqual(runs.filter((r) => r.to).map((r) => [r.text, r.to]), [["A link", { address: "https://example.org/a?b=1&c=2" }], ["To the end", { name: "end" }]]);
  assert.deepEqual(third.blocks[0].names, ["end"]);
  assert.deepEqual(wordsOf(first.notes[0].blocks), ["What the note says"]);
  const t = second.blocks[1];
  assert.deepEqual([t.rows[0].cells[1].columns, t.rows[1].cells[0].rows, t.rows[2].cells.length], [2, 2, 2]);
  assert.deepEqual([wordsOf(first.head), wordsOf(first.foot)], [["Commonty"], ["Page <page>"]]);
  assert.deepEqual([Math.round(first.wide), Math.round(first.high), first.margins], [794, 1123, [96, 96, 96, 96]]);
  assert.deepEqual([...p.left], ["text deleted in tracked changes"]);
  const pic = await p.bytes(0);
  assert.deepEqual([pic.type, pic.w, pic.h], ["image/png", 24, 12]);
  assert.equal(second.blocks[2].runs[0].alt, "A blue block");
});

test("a Word document: one thing said in two ways is there once, and a second list begins again", async () => {
  const box = '<w:pict><v:shape style="width:100pt;height:20pt"><v:textbox><w:txbxContent><w:p><w:r><w:t>old</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict>', now = `<w:drawing><wp:inline><wp:extent cx="952500" cy="95250"/><a:graphic><wps:wsp><wps:txbx><w:txbxContent>${made.para("new")}</w:txbxContent></wps:txbx></wps:wsp></a:graphic></wp:inline></w:drawing>`;
  const p = await docx(made.docx({ styles: made.STYLES, lists: made.LISTS, body: `${made.para(`<w:r><mc:AlternateContent><mc:Choice Requires="wps">${now}</mc:Choice><mc:Fallback>${box}</mc:Fallback></mc:AlternateContent></w:r>`)}${made.item("a", 1)}${made.item("b", 1)}${made.item("c", 3)}<w:ins>${made.para("put in")}</w:ins>${made.para("<m:oMath><m:r><m:t>x</m:t></m:r></m:oMath>")}` }));
  assert.deepEqual(wordsOf(p.pages[0].blocks), ["{new}", "[1.]a", "[2.]b", "[1.]c", "put in", "[formula]"]);
  assert.deepEqual([...p.left], ["formulas"]);
});

test("OpenDocument: a text", async () => {
  const p = await odt(made.letter(blue));
  assert.equal(p.pages.length, 2);
  assert.deepEqual(wordsOf(p.pages[0].blocks), ["A letter", "Bold  and italic\nnext a link", "[1.]One", "[2.]Two", "[•]In it", "Wide", "a|b"]);
  assert.deepEqual(wordsOf(p.pages[1].blocks), ["On the next page (picture)"]);
  assert.equal(p.pages[0].blocks[1].runs.at(-1).to.address, "https://example.org/");
  assert.equal(p.pages[0].blocks[0].level, 1);
});

test("a file with a password, of before 2007, or of another kind is refused in words", async () => {
  const old = Buffer.concat([Buffer.from("d0cf11e0a1b11ae1", "hex"), Buffer.alloc(600)]), locked = Buffer.concat([old, Buffer.from("EncryptedPackage", "utf16le")]);
  for (const read of [docx, xlsx, odt, ods]) {
    await refused(() => read(old), /format from before 2007/);
    await refused(() => read(locked), /locked with a password/);
    await refused(() => read(Buffer.from("not a package at all, but words")), /damaged/);
  }
  await refused(() => docx(made.budget()), /not a Word document|damaged/);
  await refused(() => xlsx(made.docx()), /not a spreadsheet|no sheet/);
  await refused(() => odt(made.odf("text", "", { locked: true })), /locked with a password/);
  await refused(() => ods(made.odf("spreadsheet", "", { locked: true })), /locked with a password/);
  await refused(() => odt(made.accounts()), /not a text document/);
});

test("a sheet that says two things of one place is refused, never shown wrong", async () => {
  for (const inside of ['<row r="2"><c r="A2"/></row><row r="1"><c r="A1"/></row>', '<row r="1"><c r="B1"><v>1</v></c><c r="A1"><v>2</v></c></row>', '<row r="1"><c r="A1"><v>1</v></c><c r="A1"><v>2</v></c></row>', '<row r="1"><c r="A2"><v>1</v></c></row>', '<row r="1"><c r="A1"><v>12x</v></c></row>', '<row r="1"><c r="XFE1"><v>1</v></c></row>', '<row r="1048577"/>', '<row r="1"><c r="A1"><c r="B1"/></c></row>']) await refused(() => one(`<sheetData>${inside}</sheetData>`), /damaged/);
  const over = await one(`<sheetData><row r="1"><c r="A1"><v>1</v></c></row></sheetData><mergeCells>${Array.from({ length: 3000 }, (_, i) => `<mergeCell ref="A1:Z${i + 2}"/>`).join("")}</mergeCells>`);
  await refused(() => over.grid.block(0, 64, 0, 32), /damaged/);
});

test("nothing is read from outside the package", async () => {
  const name = "../../../../etc/passwd", p = await docx(made.docx({ names: [["a", "image", "https://example.org/a.png", true], ["b", "image", name], ["c", "image", "file:///etc/passwd", true]], body: made.para(["a", "b", "c"].map((id) => made.drawn(id, 9, 9)).join("")) }));
  assert.deepEqual([p.pictures, [...p.left]], [[], ["pictures kept elsewhere"]]);
  const q = await odt(made.odf("text", '<text:p><draw:frame svg:width="1in" svg:height="1in"><draw:image xlink:href="https://example.org/a.png"/></draw:frame></text:p>'));
  assert.deepEqual([q.pictures, [...q.left]], [[], ["pictures kept elsewhere"]]);
  await refused(() => docx(packed(made.docxFiles({ body: made.para("a") }).map(([n, t]) => [n, n === "word/document.xml" ? t.replace("?>", '?><!DOCTYPE a [<!ENTITY b SYSTEM "file:///etc/passwd">]>') : t]))), /damaged/);
});

test("a picture in a document is looked through before it is decoded", async () => {
  const p = await docx(made.report({ picture: wrapped(60000, 60000, Buffer.alloc(0)) }));
  await refused(() => p.bytes(0), /./);
  await refused(() => p.bytes(9), /can't be read/);
});

test("a small file that asks for too much ends soon", async () => {
  const deep = (n, open, close) => open.repeat(n) + close.repeat(n);
  await soon(() => refused(() => docx(made.docx({ body: deep(50_000, "<w:ins>", "</w:ins>") })), /nested too deeply/), "changes in changes");
  await soon(() => refused(() => docx(made.docx({ body: deep(60, "<w:tbl><w:tr><w:tc>", "</w:tc></w:tr></w:tbl>") })), /nested too deeply/), "tables in tables");
  await soon(() => refused(() => docx(made.docx({ body: `<w:p>${deep(50_000, "<w:smartTag>", "</w:smartTag>")}</w:p>` })), /nested too deeply/), "tags in tags");
  await soon(() => refused(() => odt(made.odf("text", deep(50_000, "<text:section>", "</text:section>"))), /nested too deeply/), "sections in sections");
  await soon(() => refused(() => odt(made.odf("text", `<text:p>${deep(50_000, "<text:span>", "</text:span>")}</text:p>`)), /nested too deeply/), "words in words");
  // a style after itself, a note with itself in it
  const round = await docx(made.docx({ styles: '<w:style w:type="paragraph" w:styleId="A"><w:basedOn w:val="B"/></w:style><w:style w:type="paragraph" w:styleId="B"><w:basedOn w:val="A"/></w:style>', body: made.para('<w:r><w:footnoteReference w:id="2"/></w:r>', '<w:pStyle w:val="A"/>'), notes: `<w:footnote w:id="2">${made.para(`${made.run("note")}<w:r><w:footnoteReference w:id="2"/></w:r>`)}</w:footnote>` }));
  assert.deepEqual(wordsOf(round.pages[0].notes[0].blocks), ["note"]);
  // one long note called for again and again counts each time
  await soon(() => refused(() => docx(made.docx({ body: made.para('<w:r><w:footnoteReference w:id="2"/></w:r>'.repeat(9000)), notes: `<w:footnote w:id="2">${made.para("x".repeat(9000))}</w:footnote>` })), /too long/), "a note without end");
  // one row that stands for a million, of thousands of cells
  const row = (rows, columns) => `<table:table table:name="a"><table:table-row table:number-rows-repeated="${rows}"><table:table-cell table:number-columns-repeated="${columns}" office:value-type="float" office:value="1"/></table:table-row></table:table>`;
  await soon(async () => { const b = await ods(made.odf("spreadsheet", row(1_000_000, 16_000))); await refused(() => b.sheet(0), /more cells/); }, "cells without end");
  await soon(async () => { const s = await one('<sheetData><row r="1048576"><c r="XFD1048576"><v>1</v></c></row></sheetData><mergeCells><mergeCell ref="A1:XFD1048576"/></mergeCells>'); assert.ok(s.grid.block(0, 64, 0, 32).length <= 1); }, "the last cell there is");
  await refused(() => xlsx(packed(made.xlsxFiles(), (f) => ({ ...f, size: 0xf0000000 })), DAY), /unpacks to more/);
});

// Any bytes at all: shown or refused, soon, and never another error
test("spoiled files are shown or refused, never worse", async () => {
  const roll = dice(11);
  const spoiled = (b) => {
    const out = Buffer.from(b), at = Math.floor(roll() * out.length);
    switch (Math.floor(roll() * 4)) {
      case 0: return out.subarray(0, at);
      case 1: return Buffer.concat([out.subarray(0, at), out.subarray(at + Math.floor(roll() * 40))]);
      case 2: { const from = Math.floor(roll() * out.length); return Buffer.concat([out.subarray(0, at), out.subarray(from, from + 200), out.subarray(at)]); }
      default: for (let k = 0; k <= roll() * 12; k++) out[Math.floor(roll() * out.length)] = Math.floor(roll() * 256); return out;
    }
  };
  const { inflated } = await import("./preview/office-open.mjs");
  const reads = [["docx", docx, made.report({ picture: blue })], ["odt", odt, made.letter(blue)], ["xlsx", (b) => xlsx(b, DAY), made.budget({ many: 8 })], ["xlsx with a chart", (b) => xlsx(b, DAY), made.budget({ many: 8, chart: true })], ["ods", ods, made.accounts()]];
  let shown = 0, not = 0;
  for (const [name, read, whole] of reads) {
    const files = inflated(whole);
    for (let i = 0; i < 700; i++) {
      // as a package, or one of its files, where the package's own checks don't meet it first
      const n = Math.floor(roll() * files.length), b = i % 4 ? packed(files.map(([f, t], k) => [f, k === n ? spoiled(t) : t])) : spoiled(whole), took = worked();
      try {
        const p = await read(b);
        if (p.sheet) for (let s = 0; s < p.names.length; s++) { const g = await p.sheet(s); for (const c of g.charts ?? []) plot(now(c, () => ({ grid: g.grid, code: () => null })), 400, 300, measured); for (const c of g.grid.block(0, 64, 0, 32)) assert.equal(typeof c.text, "string"); } else assert.ok(p.pages.length && wordsOf(p.pages.flatMap((x) => x.blocks)).every((x) => typeof x === "string"));
        shown++;
      } catch (e) { assert.ok(e instanceof Bad, `${name} ${i}: ${e.stack}`); not++; }
      assert.ok(took() < 3000, `${name} ${i}: too long`);
    }
  }
  assert.ok(shown > 200 && not > 200, `${shown} shown, ${not} refused`);
});

test("cells changed since a sheet was read stand among the others, and are copied whole", async () => {
  const book = await xlsx(made.budget({ many: 8 }), DAY), { grid } = await book.sheet(0), was = grid.block(0, 64, 0, 32);
  // one there is, a new one between two, new rows between and below, one emptied, one out of date
  grid.put([[1, 2, 1300.5, 1, 0], [1, 8, "late", 0, 0], [40, 3, true, 0, 0], [20, 0, { error: "#N/A" }, 0, 0], [2, 0, null, 0, 0], [3, 2, 5, 1, 1], [40, 0, 0.1234567890123, 0, 0]]);
  const now = grid.block(0, 64, 0, 32), at = (cells, r, c) => cells.find((x) => x.r === r && x.c === c)?.text;
  assert.deepEqual([[1, 2], [1, 8], [40, 3], [20, 0], [3, 2], [40, 0]].map(([r, c]) => at(now, r, c)), ["$1,300.50", "late", "TRUE", "#N/A", "?", "0.123456789"]);
  assert.ok(!at(now, 2, 0));
  const changed = new Set(["1 2", "1 8", "40 3", "20 0", "2 0", "3 2", "40 0"]);
  for (const c of was) if (!changed.has(`${c.r} ${c.c}`)) assert.equal(at(now, c.r, c.c), c.text, `${c.r} ${c.c}`);
  assert.deepEqual([...now].sort((a, b) => a.r - b.r || a.c - b.c), now, "in order");
  assert.equal(grid.words(1, 0, 1, 2), "Rent\t1-Jan-26\t$1,300.50");
  // a number without a format goes over with all its digits; lines and quotes in quotes
  grid.put([[41, 0, 'say "hi"\nnow', 0, 0]]);
  assert.equal(grid.words(40, 0, 41, 1), '0.1234567890123\t\n"say ""hi""\nnow"\t');
  // what was last saved, though it is out of date: its value, and that it is
  grid.put([[3, 2, 7, 1, 2]]);
  const kept = grid.block(0, 64, 0, 32).find((x) => x.r === 3 && x.c === 2);
  assert.deepEqual([kept.text, kept.kept, kept.stale], ["$7.00", true, undefined]);
  grid.put([[3, 2, 8, 1, 0]]);
  assert.equal(grid.block(0, 64, 0, 32).find((x) => x.r === 3 && x.c === 2).kept, undefined);
  // a style made since
  book.style(99, 0, { format: 9 });
  // and one with a format of the file's own: money
  book.style(98, 0, { format: [...book.looks.codes].find(([, c]) => c.includes("$"))[0] });
  grid.put([[43, 0, 2.5, 98, 0]]);
  assert.equal(at(grid.block(0, 64, 0, 32), 43, 0), "$2.50");
  grid.put([[42, 0, 0.5, 99, 0]]);
  assert.equal(at(grid.block(0, 64, 0, 32), 42, 0), "50%");
  // like another but for what is said; null takes it off, and the numbers stay as they were
  book.style(97, 98, { bold: true, ground: "#fff2b3", across: "right" });
  book.style(96, 97, { ground: null, across: null, format: 170, code: '"€"#,##0.0' });
  const { bold, ground, across, seen } = book.looks[97];
  assert.deepEqual([bold, ground, across, seen, book.looks[96].bold, book.looks[96].ground, book.looks[96].across, book.looks[96].seen], [true, "#fff2b3", "right", true, true, undefined, undefined, false]);
  grid.put([[44, 0, 2.5, 97, 0], [45, 0, 2.5, 96, 0]]);
  assert.deepEqual([at(grid.block(0, 64, 0, 32), 44, 0), at(grid.block(0, 64, 0, 32), 45, 0)], ["$2.50", "€2.5"]);
});

test("a filter wants what cells read as, days by the day, and goes with those of other columns", async () => {
  const text = (at, t) => `<c r="${at}" t="inlineStr"><is><t>${t}</t></is></c>`;
  const inside = `<sheetData><row r="1">${text("A1", "Who")}${text("B1", "When")}</row><row r="2">${text("A2", "Ann")}<c r="B2" s="2"><v>46023.5</v></c></row><row r="3">${text("A3", "ann ")}<c r="B3" s="2"><v>46030</v></c></row>`
    + `<row r="4"><c r="B4"><v>12</v></c></row><row r="5" hidden="1">${text("A5", "Bob")}<c r="B5" s="2"><v>46023</v></c></row></sheetData>`;
  const by = (columns) => `${inside}<autoFilter ref="A1:B5">${columns}</autoFilter><customSheetViews><customSheetView><autoFilter ref="A1:B2"/></customSheetView></customSheetViews>`;
  const area = [0, 0, 4, 1], seen = (l) => l.map((v) => `${v.text}*${v.n}${v.on ? "+" : ""}`).join();
  let { grid } = await one(by('<filterColumn colId="0"><filters blank="1"><filter val="ANN"/></filters></filterColumn>'));
  assert.equal(grid.filters.length, 1);
  assert.equal(seen(values(grid, area, 0, false)), "Ann*2+,Bob*1,*1+");
  // the other column offers what the first lets through
  const days = values(grid, area, 1, false);
  assert.equal(days.map((v) => [v.n, v.on, v.days.join("/")].join(" ")).join(), "1 true ,1 true 2026,1,1,1 true 2026,1,8");
  const ask = filtered(grid, area, 1, [days[1]], false);
  assert.deepEqual(ask, { area, column: 1, keep: { texts: [], blank: false, days: [[2026, 1, 1]] }, hidden: [[2, 4]] });
  assert.deepEqual(filtered(grid, area, 0, null, false).hidden, []);
  assert.deepEqual(filtered(grid, area, null, null, false), { area, column: null, keep: null, hidden: [] });
  // a year as Excel groups days, and what is not known
  ({ grid } = await one(by('<filterColumn colId="1"><filters><dateGroupItem year="2026" month="1" dateTimeGrouping="month"/></filters></filterColumn>')));
  assert.equal(seen(values(grid, area, 0, false)), "Ann*2+,Bob*1+");
  ({ grid } = await one(by('<filterColumn colId="1"><top10 val="2"/></filterColumn>')));
  assert.throws(() => values(grid, area, 0, false), /Show all rows first/);
  assert.deepEqual(filtered(grid, area, null, null, false).hidden, []);
  grid.edit = true;
  grid.put([[1, 0, null, 0, 1]]);
  assert.throws(() => filtered(grid, area, 0, [], false), /not worked out|kind/);
});

test("cells go into a formula where they can stand, brackets left open are closed, F4 fixes what is at the caret", () => {
  const at = (t) => takes(t.replace("|", ""), t.indexOf("|"));
  for (const yes of ["=|", "=SUM(|", "=A1+ |", "=IF(A1>|", "=A1:|", "=1*|2", "+|", '="a"&|']) assert.equal(at(yes), true, yes);
  for (const no of ["=A1|", "=|SUM(".replace("=|", "|="), "a+|", '="a+|"', "=SUM(A1)|", "|"]) assert.equal(at(no), false, no);
  assert.deepEqual(["=SUM(A1:A3", "=IF(A1,(2+3", '=LEN("(")', "='a(b'!A1+(1", "=1)", "sum(", '="a('].map(closed), ["=SUM(A1:A3)", "=IF(A1,(2+3))", '=LEN("(")', "='a(b'!A1+(1)", "=1)", "sum(", '="a(']);
  const f4 = (t) => { const i = t.indexOf("|"), s = t.replace("|", ""), f = fixes(s, i); return f && s.slice(0, f[0]) + f[2] + s.slice(f[1]); };
  assert.equal(f4("=A1|+B2"), "=$A$1+B2");
  assert.deepEqual(["$A$1|", "A$1|", "$A1|"].map((t) => f4(`=${t}`)), ["=A$1", "=$A1", "=A1"]);
  assert.equal(f4("=SUM(b2:c|9)"), "=SUM($b$2:$c$9)");
  assert.equal(f4("=S!A1|"), "=S!$A$1");
  for (const no of ['="A1|"', "=LOG10|(2)", "=1|"]) assert.equal(f4(no), null, no);
});

test("how wide a column must be is told by the longest it says in each look, but for joined cells and those that go on to the next line", async () => {
  const book = await xlsx(made.budget(), DAY), { grid } = await book.sheet(0), all = new Map(grid.longest(0, 3));
  assert.ok(all.get(0).some(([t]) => t === "Savings") && all.get(2).some(([t]) => t.startsWith("$1,250")), JSON.stringify([...all]));
  assert.ok(![...all.keys()].some((c) => c > 3));
  const joined = await one('<sheetData><row r="1"><c r="A1" t="inlineStr"><is><t>a title over them all</t></is></c></row><row r="2"><c r="A2"><v>5</v></c></row></sheetData><mergeCells count="1"><mergeCell ref="A1:C1"/></mergeCells>');
  assert.deepEqual(joined.grid.longest(0, 5), [[0, [["5", 0]]]]);
});

test("cells made one have the lines of those at their ends", async () => {
  const styles = '<fonts><font/></fonts><fills><fill/></fills><borders><border/><border><left style="thin"/><top style="thin"/></border><border><right style="medium"/></border><border><bottom style="thin"/></border></borders><cellXfs><xf/><xf borderId="1"/><xf borderId="2"/><xf borderId="3"/></cellXfs>';
  const joined = await one('<sheetData><row r="1"><c r="A1" s="1"><v>5</v></c><c r="B1" s="2"/></row><row r="2"><c r="A2" s="3"/></row></sheetData><mergeCells><mergeCell ref="A1:B2"/></mergeCells>', { styles });
  const [cell] = joined.grid.block(0, 10, 0, 10);
  assert.deepEqual([cell.look, cell.rim, cell.over], [1, [2, 3], [2, 2]]);
});

test("a row is as high as its largest letters, those yet to be typed too, unless it has a height", async () => {
  const styles = '<fonts><font/><font><sz val="36"/></font></fonts><fills><fill/></fills><borders><border/></borders><cellXfs><xf/><xf fontId="1"/></cellXfs>';
  const s = await one('<sheetData><row r="1"><c r="A1"><v>5</v></c></row><row r="2"><c r="A2" s="1"><v>5</v></c></row><row r="3"><c r="A3" s="1"/></row><row r="4" ht="15" customHeight="1"><c r="A4" s="1"/></row></sheetData>', { styles });
  const high = [0, 1, 2, 3].map((r) => s.tops[r + 1] - s.tops[r]);
  assert.deepEqual([high[1], high[2], high[3]], [62, 62, 20], String(high));
  assert.ok(high[0] < 25);
});

const charted = async (sheets, all, more = {}) => {
  const b = await xlsx(made.xlsx({ styles: made.LOOKS, sheets: sheets.map(([n, cells, state], i) => [n, `${cells}${i ? "" : '<drawing r:id="d"/>'}`, i ? null : [["d", "drawing", "../drawings/drawing7.xml"]], state]), more: made.drawing(7, all), ...more }), DAY);
  return { b, sheet: await b.sheet(0) };
};
const NUMBERS = `<sheetData>${made.rows([["Month", "In", "Out"], ["Jan", 10, 4], ["Feb", 30, -6], ["Mar", 20, null]])}</sheetData>`;
const bars = (more = "", how = '<c:grouping val="clustered"/>') => made.chartFile(`<c:barChart><c:barDir val="col"/>${how}${made.series(0, "One!$B$1", "One!$B$2:$B$4", { cats: "One!$A$2:$A$4", last: [1, 2, 3] })}${made.series(1, "One!$C$1", "One!$C$2:$C$4", { last: [4, 5, 6] })}${made.ON}</c:barChart>${made.AXES}`, { more });
const measured = { wide: (t, px) => t.length * px * 0.5, written: (code) => { const f = format(code); return (v) => f(v)?.text; } };

test("a chart draws what is in its cells now, and what was last drawn where they can't be found", async () => {
  const { sheet } = await charted([["One", NUMBERS]], [[[4, 1], [10, 60], bars()]]);
  const [one] = sheet.charts, of = (n) => (n === "One" ? { grid: sheet.grid, code: () => null } : null);
  assert.deepEqual([one.from, one.to, sheet.left], [[4, 0, 1, 0], [10, 0, 60, 0], []]);
  assert.ok(sheet.shown > 60 && sheet.rows === 4, "there is room for all of it");
  let is = now(one, of).groups[0].series;
  assert.deepEqual(is.map((s) => [s.name, s.vals]), [["In", [10, 30, 20]], ["Out", [4, -6, null]]]);
  assert.deepEqual(is[0].cats, ["Jan", "Feb", "Mar"]);
  sheet.grid.put([[2, 1, 99, 0, 0], [3, 2, null, 0, 1], [1, 0, "Winter", 0, 0]]);
  is = now(one, of).groups[0].series;
  assert.deepEqual([is[0].vals, is[1].vals, is[0].cats[0]], [[10, 99, 20], [4, -6, null], "Winter"]);
  assert.deepEqual(now(one, () => null).groups[0].series.map((s) => s.vals), [[1, 2, 3], [4, 5, 6]]);
  // rows hidden are left out, unless the chart says otherwise
  const hidden = await charted([["One", NUMBERS.replace('<row r="3"', '<row r="3" hidden="1"')]], [[[4, 1], [10, 9], bars()], [[4, 11], [10, 19], bars('<c:plotVisOnly val="0"/>')]]);
  assert.deepEqual(hidden.sheet.charts.map((c) => now(c, () => ({ grid: hidden.sheet.grid, code: () => null })).groups[0].series[0].vals), [[10, 20], [10, 30, 20]]);
});

test("a hidden sheet's numbers are found for a chart of another", async () => {
  const { b, sheet } = await charted([["Shown", "<sheetData/>"], ["Kept away", NUMBERS, "hidden"]], [[[0, 0], [6, 9], bars().replaceAll("One!", "'Kept away'!")]]);
  assert.deepEqual([...sheetsOf(sheet.charts[0])], ["Kept away"]);
  const away = await b.aside("Kept away");
  assert.deepEqual(now(sheet.charts[0], () => ({ grid: away.grid, code: () => null })).groups[0].series[0].vals, [10, 30, 20]);
  assert.equal(await b.aside("None"), null);
});

test("areas are read as formulas name them, and nothing else is one", () => {
  assert.deepEqual(areas("One!$B$2:$C$4"), [["One", 1, 1, 3, 2]]);
  assert.deepEqual(areas("('It''s'!$A$1,Two!B:B)"), [["It's", 0, 0, 0, 0], ["Two", 0, 1, 1_048_575, 1]]);
  for (const no of ["", null, "[0]!names", "One!", "One!$A$1:", "SUM(One!A1)", "One!A0", "One!B2:A1", "One!A1x"]) assert.equal(areas(no), null, String(no));
});

test("bars stand on nothing, as high as their numbers, and the axis is written in round ones", async () => {
  const { sheet } = await charted([["One", NUMBERS]], [[[4, 1], [10, 20], bars()], [[4, 21], [10, 40], bars("", '<c:grouping val="percentStacked"/>')]]);
  const of = () => ({ grid: sheet.grid, code: () => null }), { out, hits } = plot(now(sheet.charts[0], of), 480, 300, measured);
  const own = out.filter((m) => m.is === "box" && m.h > 9 && m.w < 400), blue = own.filter((m) => m.fill === "#4472c4"), says = out.filter((m) => m.is === "text").map((m) => m.text);
  assert.ok(Math.abs(blue[1].h / blue[0].h - 3) < 0.01 && Math.abs(blue[2].h / blue[0].h - 2) < 0.01, JSON.stringify(blue));
  const orange = own.filter((m) => m.fill === "#ed7d31");
  assert.ok(orange[1].y >= blue[1].y + blue[1].h - 1, "one below nothing hangs from it");
  for (const t of ["-10", "0", "30", "35", "Jan", "Mar", "In", "Out"]) assert.ok(says.includes(t), `${t} of ${says}`);
  assert.deepEqual(hits.map((x) => x.say).slice(0, 2), ["Jan, In: 10", "Feb, In: 30"]);
  assert.equal(pointed(hits, blue[1].x + 1, blue[1].y + 5).say, "Feb, In: 30");
  assert.equal(pointed(hits, 479, 1), null);
  assert.ok(plot(now(sheet.charts[1], of), 480, 300, measured).out.some((m) => m.text === "100%"));
});

test("ticks are round, and hold every number between them", () => {
  assert.deepEqual(ticks(0, 97, 300, 40), [0, 20, 40, 60, 80, 100, 120]);
  assert.deepEqual(ticks(1000, 1010, 200, 40).map((n) => n >= 990), Array(ticks(1000, 1010, 200, 40).length).fill(true));
  assert.deepEqual(ticks(5, 900, 200, 40, { log: true }), [1, 10, 100, 1000]);
  for (const [a, b] of [[0, 0], [Infinity, -Infinity], [-3, -1], [1e300, 1.5e300], [-1e-9, 1e-9], [5, 5]]) { const all = ticks(a, b, 200, 30); assert.ok(all.length > 1 && all.length < 400 && all.every(Number.isFinite), `${a} ${b}: ${all}`); if (a <= b) assert.ok(all[0] <= a && all.at(-1) >= b, `${a} ${b}: ${all}`); }
  assert.ok(ticks(0, 1e9, 200, 30, { step: 1e-6 }).length < 400);
});

test("a chart that is damaged, or of a kind not drawn, is named and the cells are shown", async () => {
  const deep = `${"<c:title>".repeat(5000)}`, plain = bars();
  for (const [what, file] of [["none", ""], ["cut", plain.slice(0, 900)], ["deep", plain.replace("<c:chart>", `<c:chart>${deep}`)], ["radar", plain.replaceAll("barChart", "radarChart")], ["no plot", "<c:chartSpace/>"], ["a type of its own", "<!DOCTYPE x><c:chartSpace/>"]]) {
    const { sheet } = await charted([["One", NUMBERS]], [[[4, 1], [10, 20], file]]);
    assert.deepEqual([sheet.charts.length, sheet.left, sheet.rows], [0, ["charts"], 4], what);
  }
  // odd ones are drawn, or not, without end or error
  for (const odd of [plain.replaceAll("$4", "$1048576"), plain.replaceAll("One!$B$2:$B$4", "One!$A:$XFD"), plain.replace('<c:ptCount val="3"/>', '<c:ptCount val="4000000000"/>'), plain.replaceAll(/<c:axId[^>]*>/g, ""), plain.replace("<c:grouping", '<c:gapWidth val="-9"/><c:overlap val="1e9"/><c:grouping'), plain.replaceAll("barChart", "scatterChart"), plain.replaceAll("barChart", "pieChart"), plain.replaceAll("barChart", "areaChart"), plain.replace("<c:axPos val=\"l\"/>", '<c:scaling><c:logBase val="10"/><c:min val="-5"/><c:max val="-9"/><c:orientation val="maxMin"/></c:scaling><c:majorUnit val="1e-9"/>')]) {
    const { sheet } = await charted([["One", NUMBERS]], [[[4, 1], [10, 20], odd]]);
    for (const c of sheet.charts) for (const [w, h] of [[480, 300], [20, 20], [1, 3000]]) await soon(async () => { const { out } = plot(now(c, () => ({ grid: sheet.grid, code: () => null })), w, h, measured); assert.ok(out.length < 200_000 && !/null|NaN/.test(JSON.stringify(out.map((m) => [m.x ?? 0, m.y ?? 0, m.w ?? 0, m.h ?? 0, m.points ?? 0]))), odd.slice(300, 700)); });
  }
});
