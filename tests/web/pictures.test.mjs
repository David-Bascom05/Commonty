// The readers of pictures, drawings and tables (app/web/shared/preview/read),
// on files made up here, damaged ones and hostile ones (docs/design/previews.md).
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { pictureOf } from "../../app/web/shared/preview/read/image.js";
import { svg } from "../../app/web/shared/preview/read/svg.js";
import { Sheet, compared, same, shape } from "../../app/web/shared/preview/read/csv.js";
import { png, svgOf, wrapped } from "./preview/pictures.mjs";

function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; }; }
const refused = (f, why) => assert.throws(f, (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; });
const bytes = (...a) => Uint8Array.from(a.flat());
const chars = (s) => [...Buffer.from(s, "latin1")];

test("a picture's size is read from its own first bytes", () => {
  const cases = [
    [png(7, 5, () => [0, 0, 0, 255]), "image/png", 7, 5],
    [bytes(chars("GIF89a"), 0x40, 1, 0xf0, 0, 0, 0, 0), "image/gif", 320, 240],
    // a JPEG with a thumbnail's marker inside its first part: the part is passed over whole
    [bytes(0xff, 0xd8, 0xff, 0xe1, 0, 12, 0xff, 0xc0, 0, 9, 8, 0, 1, 0, 1, 3, 0xff, 0xc2, 0, 17, 8, 0, 200, 1, 44, 3, 0, 0), "image/jpeg", 300, 200],
    [bytes(chars("RIFF"), 0, 0, 0, 0, chars("WEBPVP8X"), 10, 0, 0, 0, 0, 0, 0, 0, 99, 0, 0, 49, 0, 0), "image/webp", 100, 50],
    [bytes(chars("BM"), Array(12).fill(0), 40, 0, 0, 0, 16, 0, 0, 0, 0xf8, 0xff, 0xff, 0xff), "image/bmp", 16, 8],
    [bytes(0, 0, 0, 24, chars("ftypavif"), Array(12).fill(0), 0, 0, 0, 20, chars("ispe"), 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1, 0), "image/avif", 512, 256],
    [bytes(0, 0, 1, 0, 1, 0, 32, 32, Array(14).fill(0)), "image/x-icon", 32, 32],
  ];
  for (const [b, type, w, h] of cases) assert.deepEqual(pictureOf(b), { type, w, h });
  // a small icon that holds a huge picture says so
  const inside = wrapped(60000, 60000, Buffer.alloc(0));
  assert.equal(pictureOf(bytes(0, 0, 1, 0, 1, 0, 16, 16, 0, 0, 0, 0, 0, 0, inside.length, 0, 0, 0, 22, 0, 0, 0, [...inside])).w, 60000);
  refused(() => pictureOf(Buffer.from("not a picture at all")), /kind of picture/);
  refused(() => pictureOf(wrapped(0, 5, Buffer.alloc(0))), /damaged/);
});

test("an SVG gets the size it says, or its drawing's", () => {
  const size = (attrs) => { const r = svg(svgOf("<rect width='9' height='9'/>", attrs)), s = Buffer.from(r.svg).toString(); assert.equal(s.match(/<svg[^>]*\swidth="/g).length, 1); assert.equal(s.match(/<svg[^>]*\sheight="/g).length, 1); assert.match(s, /<rect width='9' height='9'\/><\/svg>$/); return [r.w, r.h].map((v) => Math.round(v * 100) / 100); };
  assert.deepEqual(size('viewBox="0 0 200 100"'), [200, 100]);
  assert.deepEqual(size('width="25.4mm" height="1in" viewBox="0 0 9 9"'), [96, 96]);
  assert.deepEqual(size("height='50px' viewBox='0,0,200,100'"), [100, 50]);
  assert.deepEqual(size('width="100%" height="100%"'), [300, 150]);
  assert.deepEqual(size('width="100%" height="100%" viewBox="0 0 40 20"'), [40, 20]);
  assert.equal(svg(Buffer.from('<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg width="3" height="4"/>')).h, 4);
});

test("a drawing that repeats itself into billions is refused, one that only uses parts is not", () => {
  const twice = (n, use) => `<defs><g id="a0"><path d="M0 0h1"/></g>${Array.from({ length: n }, (_, i) => `<g id="a${i + 1}">${use(i)}${use(i)}</g>`).join("")}</defs>`;
  const hostile = [
    twice(40, (i) => `<use href="#a${i}"/>`) + '<use href="#a40"/>',
    twice(40, (i) => `<use xlink:href="&#35;a${i}"/>`) + '<use xlink:href="#a40"/>',
    // by what paints it, in an attribute, a style and a rule
    twice(40, (i) => `<rect fill="url(#a${i})"/>`),
    twice(40, (i) => `<rect style="fill:u\\72l( '#a${i}' )"/>`),
    `<style><![CDATA[ rect { filter: url("#f") } ]]></style><filter id="f">${"<feGaussianBlur stdDeviation='90'/>".repeat(20)}</filter>${"<rect/>".repeat(200)}`,
    // by an animation that puts it there
    twice(40, (i) => `<use><set attributeName="href" to="#a${i}"/></use>`),
    twice(40, (i) => `<use><animate attributeName="href" values="#x; #a${i}"/></use>`),
    // a long line drawn again and again
    `<path id="p" d="${"M0 0h9".repeat(20000)}"/>${'<use href="#p"/>'.repeat(400)}`,
    // a drawing in a drawing
    `<image href="data:image/svg+xml;base64,${svgOf(twice(40, (i) => `<use href="#a${i}"/>`)).toString("base64")}"/>`,
    `<image href="data:image/svg+xml,${encodeURIComponent(svgOf(twice(40, (i) => `<use href="#a${i}"/>`)).toString())}"/>`,
    "<g>".repeat(5000) + "</g>".repeat(5000),
    "<rect/>".repeat(400_000),
  ];
  for (const s of hostile) { const at = performance.now(); refused(() => svg(svgOf(s)), /too complex/); assert.ok(performance.now() - at < 5000); }
  // a picture inside that unpacks to more than there is, once or together
  const huge = `<image href="data:image/png;base64,${wrapped(60000, 60000, Buffer.alloc(0)).toString("base64")}"/>`, large = `<image href="data:image/png;base64,${wrapped(6000, 6000, Buffer.alloc(0)).toString("base64")}"/>`;
  refused(() => svg(svgOf(huge)), /too large/);
  refused(() => svg(svgOf(large + large)), /too large/);
  // styles that would not be counted, entities that grow
  refused(() => svg(Buffer.from('<?xml-stylesheet href="data:text/css,rect{}"?><svg/>')));
  refused(() => svg(svgOf('<style>@import "data:text/css,rect{}"</style>')));
  refused(() => svg(Buffer.from('<!DOCTYPE svg [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><svg>&b;</svg>')));
  refused(() => svg(svgOf(`<rect ${Array.from({ length: 80 }, (_, i) => `a${i}="1"`).join(" ")} fill="url(#a)"/>`)));
  // what real drawings do
  svg(svgOf(`<style>.a{fill:url(#g)} .b{clip-path:url(#c)}</style><linearGradient id="g"><stop offset="0"/><stop offset="1"/></linearGradient><clipPath id="c"><rect/></clipPath><symbol id="s"><path d="M0 0h5"/></symbol>${'<g class="a"><path d="M1 2l3 4"/><use href="#s"/></g>'.repeat(5000)}`));
  svg(svgOf('<g id="r"><use href="#r"/></g><pattern id="q"><rect fill="url(#q)"/></pattern>')); // itself in itself: the browser draws it once
});

test("spoiled drawings and pictures are read or refused, nothing else", () => {
  const roll = dice(4), good = svgOf('<style>.a{fill:url(#g)}</style><g id="g"><path class="a" d="M0 0h5"/><use href="#g"/></g><image href="data:image/png;base64,iVBORw0KGgo="/>');
  for (const [from, read, n] of [[good, svg, 4000], [png(9, 9, (x, y) => [x, y, 0, 255]), pictureOf, 2000]]) {
    for (let i = 0; i < n; i++) {
      let b = Buffer.from(from);
      for (let k = 0; k < 1 + roll() * 5; k++) b[Math.floor(roll() * b.length)] = roll() * 256;
      if (roll() < 0.3) b = b.subarray(0, roll() * b.length);
      try { read(new Uint8Array(b)); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
    }
  }
});

const sheet = (s, kind = "csv") => new Sheet(new Uint8Array(Buffer.from(s)), kind);
const all = (t) => Array.from({ length: t.rows }, (_, r) => Array.from({ length: t.row[r + 1] - t.row[r] }, (_, c) => t.cell(r, c)));

test("CSV: quotes, line ends, what parts the cells", () => {
  assert.deepEqual(all(sheet('a,b,c\r\n1,"x, ""y""\nz",3\n\n4,,\n')), [["a", "b", "c"], ["1", 'x, "y"\nz', "3"], ["4", "", ""]]);
  assert.deepEqual(all(sheet("\ufeffa;b\n1,5;2\n")), [["a", "b"], ["1,5", "2"]]);
  assert.deepEqual(all(sheet("a|b\n1|2")), [["a", "b"], ["1", "2"]]);
  assert.deepEqual(all(sheet("a\tb,c\n", "tsv")), [["a", "b,c"]]);
  assert.deepEqual(all(sheet("only\nwords, here\n")).length, 2);
  assert.deepEqual(all(sheet('"never closed,1\n2')), [["never closed,1\n2"]]);
  assert.deepEqual(all(new Sheet(new Uint8Array(Buffer.from("\ufeffä,b\n1,2", "utf16le")), "csv"))[0], ["ä", "b"]);
  refused(() => sheet("\n\n"), /empty/);
  const { number } = shape([{ sheet: sheet("name,price,share\na,$1.50,3%\nb,2,4%\n") }], 3);
  assert.deepEqual(number, [false, true, true]);
});

test("CSV: any table written is read back", () => {
  const roll = dice(9), letters = ["a", "7", ",", '"', "\n", "\r\n", " ", "é", ";"];
  for (let i = 0; i < 500; i++) {
    const w = 2 + Math.floor(roll() * 5), t = Array.from({ length: 1 + Math.floor(roll() * 8) }, () => Array.from({ length: w }, () => Array.from({ length: roll() * 6 }, () => letters[Math.floor(roll() * letters.length)]).join("")));
    const s = t.map((r) => r.map((c) => `"${c.replaceAll('"', '""')}"`).join(",")).join("\n");
    assert.deepEqual(all(sheet(s)), t);
  }
});

test("CSV: limits, and spoiled files", () => {
  refused(() => sheet(",".repeat(9_000_000)), /more/);
  refused(() => sheet(`${",".repeat(2500)}\n`), /columns/);
  refused(() => sheet(",,,,,,,,,\n".repeat(900_000)), /more cells/);
  const roll = dice(3);
  for (let i = 0; i < 1000; i++) { const b = Uint8Array.from({ length: roll() * 300 }, () => [34, 44, 10, 13, 59, 255, 65][Math.floor(roll() * 7)]); try { const t = new Sheet(b, "csv"); all(t); compared(t, new Sheet(Buffer.from("a,b\n1,2"), "csv")); } catch (e) { assert.ok(e instanceof Bad, e.stack); } }
});

test("CSV: a change is found by cell", () => {
  const a = sheet("id,name,price\n1,bolt,3\n2,nut,1\n3,washer,1\n4,gear,20\n"), b = sheet("id,name,stock,price\n1,bolt,9,3\n2,nut,8,2\n4,gear,1,20\n5,belt,4,7\n");
  const { columns, rows, said } = compared(a, b);
  assert.deepEqual(columns, [[0, 0], [1, 1], [-1, 2], [2, 3]]);
  assert.deepEqual(rows, [[0, 0], [1, 1], [2, 2], [3, -1], [4, 3], [-1, 4]]);
  assert.deepEqual(rows.map(said), ["", "", "changed", "gone", "", "new"]);
  // quotes and the marks between cells are no change
  const q = compared(a, sheet('id;"name";price\n"1";bolt;3\n2;nut;"1"\n3;washer;1\n4;gear;20'));
  assert.ok(q.rows.every((r) => !q.said(r)));
});

test("two lists side by side: pairs hold the same, in order, and a large one is quick", () => {
  const roll = dice(8);
  for (let i = 0; i < 300; i++) {
    const make = () => Array.from({ length: roll() * 40 }, () => Math.floor(roll() * 6)), a = make(), b = make(), p = same(a, b);
    p.forEach(([x, y], k) => { assert.equal(a[x], b[y]); if (k) assert.ok(x > p[k - 1][0] && y > p[k - 1][1]); });
  }
  const a = Array.from({ length: 400_000 }, (_, i) => i), b = a.filter((i) => i % 1000).map((i) => (i % 777 ? i : -i - 1)), at = performance.now(), p = same(a, b);
  assert.equal(p.length, a.filter((i) => i % 1000 && i % 777).length);
  assert.ok(performance.now() - at < 5000);
  // nothing alike, and all alike
  same(a, a.map((i) => -i - 1));
  same(new Array(400_000).fill(1), new Array(399_000).fill(1));
});
