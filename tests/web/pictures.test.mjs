// The readers of pictures, drawings and tables (app/web/shared/preview/read),
// on files made up here, damaged ones and hostile ones (docs/design/previews.md).
import test from "node:test";
import assert from "node:assert/strict";
import { Bad } from "../../app/web/shared/preview/read/bytes.js";
import { pictureOf } from "../../app/web/shared/preview/read/image.js";
import { svg } from "../../app/web/shared/preview/read/svg.js";
import { Sheet, compared, same, shape } from "../../app/web/shared/preview/read/csv.js";
import { fg, named, solid, words } from "../../app/web/shared/preview/read/fg.js";
import * as avif from "./preview/avif.mjs";
import { png, rich, svgOf, wrapped } from "./preview/pictures.mjs";
import { worked } from "./preview/soon.mjs";

function dice(seed) { let s = seed; return () => { s = (s + 0x6d2b79f5) | 0; let t = Math.imul(s ^ (s >>> 15), 1 | s); t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t; return ((t ^ (t >>> 14)) >>> 0) / 2 ** 32; }; }
const refused = (f, why, what) => assert.throws(f, (e) => { assert.ok(e instanceof Bad, e.stack); if (why) assert.match(e.message, why); return true; }, what);
const bytes = (...a) => Uint8Array.from(a.flat());
const chars = (s) => [...Buffer.from(s, "latin1")];

const seg = (m, ...b) => [0xff, m, (b.length + 2) >> 8, (b.length + 2) & 255, ...b], sof = (w, h, m = 0xc0) => seg(m, 8, h >> 8, h & 255, w >> 8, w & 255, 1, 1, 17, 0);
const scan = [...seg(0xda, 1, 1, 0, 0, 63, 0), 1, 0xff, 0, 0xff, 0xd0, 2];
const jpeg = (...parts) => bytes(0xff, 0xd8, ...parts, scan, 0xff, 0xd9);
const gif = (w, h, fw, fh) => bytes(chars("GIF89a"), w & 255, w >> 8, h & 255, h >> 8, 0x80, 0, 0, Array(6).fill(9), 0x21, 0xf9, 4, 0, 0, 0, 0, 0, 0x2c, 0, 0, 0, 0, fw & 255, fw >> 8, fh & 255, fh >> 8, 0, 2, 2, 0x4c, 1, 0, 0x2c, 9, 9);
const webp = (w, h, iw, ih) => { const u24 = (v) => [v & 255, (v >> 8) & 255, v >> 16], v = ((iw - 1) | ((ih - 1) << 14)) >>> 0, l = bytes(0x2f, v & 255, (v >> 8) & 255, (v >> 16) & 255, v >>> 24, 0), x = [chars("VP8X"), 10, 0, 0, 0, 0, 0, 0, 0, u24(w - 1), u24(h - 1)].flat(); const body = [chars("WEBP"), x, chars("VP8L"), l.length, 0, 0, 0, ...l].flat(); return bytes(chars("RIFF"), body.length & 255, body.length >> 8, 0, 0, body); };
const bmp = (w, h, size) => { const b = Buffer.alloc(size); b.write("BM"); b.writeUInt32LE(54, 10); b.writeUInt32LE(40, 14); b.writeInt32LE(w, 18); b.writeInt32LE(h, 22); b.writeUInt16LE(24, 28); return new Uint8Array(b); };
const icon = (w, h, inner) => bytes(0, 0, 1, 0, 1, 0, w, h, 0, 0, 1, 0, 32, 0, inner.length & 255, inner.length >> 8, 0, 0, 22, 0, 0, 0, [...inner]);

test("a picture is walked whole: its size, and what of it is decoded", () => {
  const cases = [
    [png(7, 5, () => [0, 0, 0, 255]), "image/png", 7, 5],
    [jpeg(seg(0xe1, 0xff, 0xc0, 0, 9, 8, 0, 1, 0, 1), [0xff], sof(300, 200, 0xc2)), "image/jpeg", 300, 200], // a thumbnail's marker inside another part
    [gif(320, 240, 320, 240), "image/gif", 320, 240],
    [webp(100, 50, 100, 50), "image/webp", 100, 50],
    [bmp(16, -8, 54 + 48 * 8), "image/bmp", 16, 8],
    [icon(16, 16, png(16, 16, () => [1, 2, 3, 255])), "image/png", 16, 16],
  ];
  for (const [b, type, w, h] of cases) { const p = pictureOf(b); assert.deepEqual([p.type, p.w, p.h], [type, w, h]); assert.ok(p.bytes.length <= b.length + 1); }
  // what comes after the picture, or beside it, is not handed on
  const good = png(7, 5, () => [0, 0, 0, 255]), extra = Buffer.concat([good.subarray(0, 33), Buffer.from([0, 0, 0, 3]), Buffer.from("iCCPabc1234"), good.subarray(33), Buffer.from("more")]);
  assert.deepEqual(Buffer.from(pictureOf(extra).bytes), good);
  assert.equal(pictureOf(bytes([...jpeg(sof(8, 8))], [...jpeg(sof(9000, 9000))])).bytes.length, jpeg(sof(8, 8)).length);
  assert.equal(pictureOf(gif(9, 9, 9, 9)).bytes.at(-1), 0x3b);
});

test("a picture that could be read in two ways is refused", () => {
  const inside = wrapped(30000, 30000, Buffer.from("x"));
  for (const [what, b] of Object.entries({
    "bytes between two parts": jpeg(seg(0xe0, 1), [0xff, 0], sof(8, 8)), "bytes that are no marker": jpeg([0, 0], sof(8, 8)),
    "two sizes": jpeg(sof(8, 8), sof(30000, 30000)), "a size after the first scan": jpeg(sof(8, 8), scan, sof(30000, 30000)), "a height said later": jpeg(sof(8, 8), scan, seg(0xdc, 99, 99)),
    "scans without end": jpeg(sof(9000, 9000), ...Array(60).fill(scan)), "no end": jpeg(sof(8, 8)).subarray(0, -2), "no size": jpeg(),
    "two heads": Buffer.concat([wrapped(8, 8, Buffer.from("x")).subarray(0, 33), inside.subarray(8)]), "no data": wrapped(8, 8, Buffer.alloc(0)).subarray(0, 33), "cut": png(9, 9, () => [0, 0, 0, 0]).subarray(0, 60),
    "a first picture larger than the whole": gif(8, 8, 30000, 30000), "a canvas and a picture that differ": webp(8, 8, 9000, 9000), "points that are not there": bmp(20000, 20000, 400),
    "an icon with another inside": icon(16, 16, bmp(9000, 9000, 400).subarray(14)),
  })) refused(() => pictureOf(b), /damaged|safely/, what);
  // a small icon that holds a huge picture says so, and one past every screen is refused
  assert.equal(pictureOf(icon(16, 16, inside)).w, 30000);
  refused(() => pictureOf(wrapped(60000, 60000, Buffer.from("x"))), /too large/);
  refused(() => pictureOf(Buffer.from("not a picture at all")), /kind of picture/);
});

// its size is said twice, and what decodes it believes the one in the stream
test("an AVIF is one still picture of one size, and is written anew", () => {
  const find = (b, s) => { const at = Buffer.from(b).indexOf(s, 0, "latin1"); assert.ok(at > 0, s); return at; };
  const but = (b, at, v) => { const c = new Uint8Array(b); c[at] = v; return c; };
  const all = [avif.plain(), avif.clear(), avif.turned()].map((b) => new Uint8Array(b));
  for (const b of all) {
    const p = pictureOf(b);
    assert.deepEqual([p.type, p.w, p.h], ["image/avif", 48, 32]);
    // nothing of the file but what was read, and read again it is the same
    const more = Buffer.concat([b, Buffer.from([0, 0, 0, 12]), Buffer.from("freeSECR")]);
    assert.deepEqual(pictureOf(more).bytes, p.bytes);
    assert.deepEqual(pictureOf(p.bytes).bytes, p.bytes);
  }
  assert.ok(Buffer.from(pictureOf(all[1]).bytes).includes("alpha") && Buffer.from(pictureOf(all[2]).bytes).includes("irot"));
  const b = all[0], size = find(b, "ispe") + 8, data = find(b, "mdat") + 4;
  // the box file says 49, or the stream does: its width is six bits after a few
  refused(() => pictureOf(but(b, size + 3, 49)), /safely/);
  let hidden = 0;
  for (let i = data; i < data + 12; i++) for (let k = 0; k < 8; k++) { try { const p = pictureOf(but(b, i, b[i] ^ (1 << k))); assert.deepEqual([p.w, p.h], [48, 32]); } catch (e) { assert.ok(e instanceof Bad, e.stack); hidden++; } }
  assert.ok(hidden > 25, `${hidden}`);
  // the same stream twice, one after the other in one item: two pictures
  const long = b.length - data, twice = new Uint8Array(Buffer.concat([b, b.subarray(data)])), place = Buffer.from(b).indexOf(Buffer.from([long >> 24, long >> 16, long >> 8, long]), find(b, "iloc"));
  twice.set([0, 0, (long * 2) >> 8, (long * 2) & 255], place); twice.set([0, 0, (long * 2 + 8) >> 8, (long * 2 + 8) & 255], data - 8);
  refused(() => pictureOf(twice), /safely/);
  refused(() => pictureOf(bytes(0, 0, 0, 24, chars("ftypavif"), Array(40).fill(0))), /safely/);
  refused(() => pictureOf(bytes(0, 0, 0, 24, chars("ftypavis"), Array(40).fill(0))), /kind of picture/);
  const roll = dice(5);
  for (let n = 0; n < 6000; n++) {
    const c = new Uint8Array(all[n % 3]);
    for (let k = 0; k <= n % 4; k++) c[Math.floor(roll() * (n % 2 ? c.length : 300))] = Math.floor(roll() * 256);
    try { const p = pictureOf(n % 9 ? c : c.subarray(0, Math.floor(roll() * c.length))); assert.deepEqual([p.w, p.h], [48, 32]); } catch (e) { assert.ok(e instanceof Bad, e.stack); }
  }
});

test("an SVG gets the size it says, or its drawing's", () => {
  const size = (attrs) => { const { w, h, slices: [s] } = svg(svgOf("<rect width='9' height='9'/>", attrs)); assert.equal(s.match(/<svg[^>]*\swidth="/g).length, 1); assert.match(s, /<rect width="9" height="9"><\/rect><\/svg>$/); return [w, h].map((v) => Math.round(v * 100) / 100); };
  assert.deepEqual(size('viewBox="0 0 200 100"'), [200, 100]);
  assert.deepEqual(size('width="25.4mm" height="1in" viewBox="0 0 9 9"'), [96, 96]);
  assert.deepEqual(size("height='50px' viewBox='0,0,200,100'"), [100, 50]);
  assert.deepEqual(size('width="100%" height="100%"'), [300, 150]);
  assert.deepEqual(size('width="100%" height="100%" viewBox="0 0 40 20"'), [40, 20]);
  assert.equal(svg(Buffer.from('<!DOCTYPE svg PUBLIC "-//W3C//DTD SVG 1.1//EN" "http://www.w3.org/Graphics/SVG/1.1/DTD/svg11.dtd"><svg width="3" height="4"/>')).h, 4);
});

test("the browser is given a drawing made anew, with nothing in it that was not read", () => {
  const { slices } = svg(svgOf(`<script>1</script><metadata><rect/></metadata><animate/><title>t</title><text onclick="x()" data-a="1">a &amp; &lt;b&gt;</text><a href="javascript:1"><rect id="r"/></a><image href="https://a.org/x.png"/><use href="b.svg#c"/><rect fill="url(https://a.org/#g) red"/><x:rect xmlns:x="urn:x"/>`));
  const s = slices.join("");
  assert.ok(!/script|metadata|animate|title|onclick|data-a|javascript|a\.org|b\.svg|x:rect/.test(s), s);
  assert.match(s, /<text>a &#38; &#60;b&#62;<\/text>/);
  assert.match(s, /<rect fill="red">/);
  // what a sheet of rules, a handler or markup of another kind would run or fetch: refused, or not in what is drawn
  const out = "https://a.org/x", ways = {
    "a script": "<script>fetch('X')</script>", "a script elsewhere": '<script href="X"/>', "handlers": `<rect onload="fetch('X')" onerror="1" onclick="1" onbegin="1"/>`,
    "foreign markup": '<foreignObject width="9" height="9"><iframe xmlns="http://www.w3.org/1999/xhtml" src="X"/></foreignObject>', "a link": '<a href="X"><rect/></a>', "an old link": '<a xmlns:l="http://www.w3.org/1999/xlink" l:href="X"><rect/></a>',
    "a picture": '<image href="X" width="9" height="9"/>', "another file": '<use href="X#a"/>', "an effect's picture": '<filter id="f"><feImage href="X"/></filter><rect filter="url(#f)"/>',
    "a sheet": "<style>@import 'X';</style>", "a sheet by address": "<style>@import url(X);</style>", "a font": "<style>@font-face { font-family: a; src: url(X); } text { font-family: a }</style><text>a</text>",
    "a background": "<style>rect { background: url(X) }</style><rect/>", "a paint": "<style>rect { fill: url(X#g) }</style><rect/>", "a paint, escaped": "<style>rect { fill: \\75rl(X#g) }</style><rect/>", "a cursor": '<rect style="cursor: url(X), auto"/>',
    "a mask": '<rect style="mask: url(X#m)"/>', "a marker": '<path d="M0 0h1" marker-end="url(X#m)"/>', "a set": '<rect style="fill: image-set(\'X\' 1x)"/>', "a sheet beside it": '<?xml-stylesheet href="X"?><rect/>', "a link to a sheet": '<link xmlns="http://www.w3.org/1999/xhtml" rel="stylesheet" href="X"/>',
  };
  for (const [what, code] of Object.entries(ways)) {
    let drawn = "";
    try { drawn = svg(svgOf(`${code.replaceAll("X", out)}<circle r="5"/>`)).slices.join(""); } catch (e) { assert.ok(e instanceof Bad, `${what}: ${e.stack}`); assert.ok(!e.message.includes("a.org"), what); continue; }
    assert.ok(!/a\.org|script|\son\w+=|foreign|iframe|@import|font-face|image-set|stylesheet|<style|url\((?!#n\d+\))/i.test(drawn), `${what}: ${drawn}`);
  }
  // every name in it is our own, and there
  for (const one of svg(rich).slices) { const ids = [...one.matchAll(/ id="([^"]*)"/g)].map((m) => m[1]); assert.ok(ids.every((id) => /^n\d+$/.test(id))); assert.equal(new Set(ids).size, ids.length); for (const [, to] of one.matchAll(/(?:url\(|href=")#(\w+)/g)) assert.ok(ids.includes(to), to); }
  // a long one comes in slices, each whole in itself
  const long = svg(svgOf(`<g fill="red" transform="scale(2)"><g stroke="blue">${"<rect/>".repeat(9000)}</g><circle/></g>`));
  assert.ok(long.slices.length >= 3);
  for (const one of long.slices) { assert.match(one, /<g fill="red" transform="scale\(2\)">(<g stroke="blue">)?</); assert.equal(one.match(/<g[ >]/g).length, one.match(/<\/g>/g).length); }
  assert.equal(long.slices.join("").match(/<rect/g).length, 9000);
});

const chain = (n, ref = (i) => `#a${i}`, id = (i) => `id="a${i}"`) => `<g ${id(0)}><path d="M0 0h1"/></g>${Array.from({ length: n }, (_, i) => `<g ${id(i + 1)}><use href="${ref(i)}"/><use href="${ref(i)}"/></g>`).join("")}<use href="${ref(n)}"/>`;
const wide = (b) => Buffer.concat([Buffer.from([0xff, 0xfe]), Buffer.from(b.toString(), "utf16le")]);
const inside = (b) => `<image href="data:image/svg+xml;base64,${b.toString("base64")}"/>`;

test("a drawing that repeats itself into billions is refused, however it says so", () => {
  const blur = `<filter id="f">${"<feGaussianBlur stdDeviation='90'/>".repeat(20)}</filter>${"<rect/>".repeat(200)}`, others = Array.from({ length: 41 }, (_, i) => `<g x:id="a${i}"/>`).join("");
  const painted = (how) => `<g id="a0"><path d="M0 0h1"/></g>${Array.from({ length: 40 }, (_, i) => `<pattern id="a${i + 1}">${how(i)}${how(i)}</pattern>`).join("")}${how(40)}`;
  const hostile = {
    use: svgOf(chain(40)), "a use by its old name": svgOf(chain(40).replaceAll(" href", " xlink:href")), "a use by another prefix": svgOf(`<g xmlns:q="http://www.w3.org/1999/xlink">${chain(40).replaceAll(" href", " q:href")}</g>`),
    "an entity in a name": svgOf(chain(40, (i) => `&#35;a${i}`)), "percent in a name": svgOf(chain(40, (i) => `#%61${i}`)), "a line end in a name": svgOf(chain(40, (i) => `\n#a\t${i}`)),
    "another's id after": svgOf(`<g xmlns:x="urn:x">${chain(40)}${others}</g>`), "another's id before": svgOf(`<g xmlns:x="urn:x">${others}${chain(40)}</g>`),
    paint: svgOf(painted((i) => `<rect fill="url(#a${i})"/>`)), "paint by style": svgOf(painted((i) => `<rect style="fill:url( '#a${i}' )"/>`)), "paint, escaped": svgOf(painted((i) => `<rect style="fill:u\\72l(#a${i})"/>`)), "paint, percent": svgOf(painted((i) => `<rect fill="url(#%61${i})"/>`)),
    "paint for a whole group": svgOf(`<pattern id="p">${"<rect/>".repeat(1000)}</pattern><g fill="url(#p)">${"<rect/>".repeat(1000)}</g>`),
    "a rule for all": svgOf(`<style><![CDATA[ rect { filter: url("#f") } ]]></style>${blur}`), "a rule after a child": svgOf(`<style><title/>rect{filter:url(#f)}</style>${blur}`), "an effect without a name": svgOf(`<style>rect{filter:blur(9px) blur(9px)}</style>${"<rect/>".repeat(400)}`),
    "a marker on a long line": svgOf(`<marker id="m">${"<path d='M0 0h1'/>".repeat(100)}</marker><g marker-mid="url(#m)"><path d="${"M0 0h9".repeat(9000)}"/></g>`),
    "a long line again and again": svgOf(`<path id="p" d="${"M0 0h9".repeat(20000)}"/>${'<use href="#p"/>'.repeat(400)}`),
    "UTF-16": wide(svgOf(chain(40))), "UTF-7": Buffer.from('<?xml version="1.0" encoding="UTF-7"?><svg>+ADw-g/+AD4-</svg>'), "not UTF-8": Buffer.concat([Buffer.from("<svg><g id='"), Buffer.from([0xff]), Buffer.from("'/></svg>")]),
    inside: svgOf(inside(svgOf(chain(40)))), "inside, UTF-16": svgOf(inside(wide(svgOf(chain(40))))), "inside, as text": svgOf(`<image href="data:image/svg+xml,${encodeURIComponent(svgOf(chain(40)).toString())}"/>`),
    "inside itself without end": Array.from({ length: 6 }).reduce((b) => svgOf(inside(b)), svgOf("<rect/>")),
    deep: svgOf("<g>".repeat(5000) + "</g>".repeat(5000)), many: svgOf("<rect/>".repeat(400_000)), "one group that can't be cut": svgOf(`<g opacity=".5">${"<rect/>".repeat(40_000)}</g>`),
    "rules without end": svgOf(`<style>${Array.from({ length: 5000 }, () => "g g g g *{fill:red}").join("")}</style>${"<g>".repeat(50)}${"<rect/>".repeat(5000)}${"</g>".repeat(50)}`),
    "a huge picture inside": svgOf(`<image href="data:image/png;base64,${wrapped(30000, 30000, Buffer.from("x")).toString("base64")}"/>`), "large ones together": svgOf(`<image href="data:image/png;base64,${wrapped(3000, 3000, Buffer.from("x")).toString("base64")}"/>`.repeat(2)),
    "growing entities": Buffer.from('<!DOCTYPE svg [<!ENTITY a "aaaa"><!ENTITY b "&a;&a;">]><svg>&b;</svg>'), "an unknown entity": svgOf("<text>&b;</text>"),
    "an attribute twice": svgOf('<use href="#a" href="#b"/>'), "a picture of an element": svgOf('<filter id="f"><feImage href="#f"/></filter>'), "a page inside": svgOf("<foreignObject/>"),
  };
  for (const [what, b] of Object.entries(hostile)) { const ms = worked(); assert.throws(() => svg(b), (e) => e instanceof Bad || assert.fail(`${what}: ${e.stack}`), what); assert.ok(ms() < 5000, what); }
  // an animation could put a name there; none is in the new drawing
  assert.ok(!/animate|<set/.test(svg(svgOf('<g id="b"/><use><set attributeName="href" to="#b"/><animate values="#b"/></use>')).slices.join("")));
  // what real drawings do
  svg(svgOf(`<style>.a{fill:url(#g)} .b{clip-path:url(#c)}</style><linearGradient id="g"><stop offset="0"/><stop offset="1"/></linearGradient><clipPath id="c"><rect/></clipPath><symbol id="s"><path d="M0 0h5"/></symbol>${'<g class="a"><path d="M1 2l3 4"/><use href="#s"/></g>'.repeat(5000)}`));
  // itself in itself is cut there
  assert.ok(!svg(svgOf('<g id="r"><rect/><use href="#r"/></g>')).slices[0].includes("href"));
});

test("spoiled drawings and pictures are read or refused, nothing else", () => {
  const roll = dice(4), good = rich;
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

test("a line of the file is in its row: notes, empty lines and cells of many lines counted", () => {
  const t = sheet('# one\n# two\nname,said\n\na,"x\ny\nz"\r\nb,2');
  assert.deepEqual([1, 2, 3, 5, 6, 7, 8, 9].map((l) => t.on(l)), [-1, -1, 0, 1, 1, 1, 2, -1]);
  assert.equal(sheet("#a,b\n1,2").on(2), 1);
});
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
  // lines of notes before a table are none of its rows; one that names the columns is
  const noted = sheet("# rings, for bores\r\n# units: mm\nsize,d1\n8,8.4\n");
  assert.deepEqual([noted.notes, all(noted)], [["# rings, for bores", "# units: mm"], [["size", "d1"], ["8", "8.4"]]]);
  assert.deepEqual(sheet("# one, two, three\na,b\n1,2\n").notes, ["# one, two, three"]);
  for (const s of ["#,name\n1,a\n", "# id\n5\n", "# all\n# of it", "a,b\n# c,d\n"]) assert.deepEqual(sheet(s).notes, [], s);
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

// cells of one length whose quick numbers are equal (FNV-1a), found by trying
const ALIKE = [["3BU97C06", "HZ84R7N4"], ["P5Y8M3UW", "5ZYH8AGH"], ["U259QYL2", "T7JE7YNM"], ["HEHHWQBH", "H4P6T78B"]];
test("CSV: two cells whose quick numbers are equal are still two cells", () => {
  for (const [was, is] of ALIKE) {
    const a = sheet(`id,part,price\n1,x,3\n2,${was},1\n3,y,1\n`), b = sheet(`id,part,price\n1,x,3\n2,${is},1\n3,y,1\n`);
    assert.equal(a.hash(2, 1), b.hash(2, 1), "the test's own cells");
    const { rows, said, differs } = compared(a, b);
    assert.deepEqual(rows, [[0, 0], [1, 1], [2, 2], [3, 3]]);
    assert.deepEqual(rows.map(said), ["", "", "changed", ""]);
    assert.deepEqual([0, 1, 2].map((c) => differs(rows[2], c)), [false, true, false]);
  }
  // in every cell of the row, and in a column's name
  const row = (k) => ALIKE.map((p) => p[k]).join(), all4 = compared(sheet(`a,b,c,d\n${row(0)}\n`), sheet(`a,b,c,d\n${row(1)}\n`));
  assert.ok(all4.rows.slice(1).every((r) => all4.said(r)), JSON.stringify(all4.rows));
  const named = compared(sheet(`id,${ALIKE[0][0]}\n1,2\n`), sheet(`id,${ALIKE[0][1]}\n1,2\n`));
  assert.deepEqual(named.columns, [[0, 0], [1, -1], [-1, 1]]);
});

test("CSV: every kind of difference is one, and only a difference", () => {
  const cells = (x, y) => { const { rows, said, differs } = compared(sheet(`id,v\n1,${x}\n2,z`), sheet(`id,v\n1,${y}\n2,z`)); assert.equal(said(rows[1]) === "changed", differs(rows[1], 1)); return said(rows[1]); };
  for (const [x, y] of [["a", "b"], ["a", "a "], ["", "0"], ["ab", "a"], ['"a""b"', 'a""b'], ['"a"', '"a"""'], ["é", "e"], ["x".repeat(900), `${"x".repeat(899)}y`]]) { assert.equal(cells(x, y), "changed", `${x} ${y}`); assert.equal(cells(y, x), "changed", `${y} ${x}`); }
  for (const [x, y] of [["a", '"a"'], ['a"b', '"a""b"'], ["", '""']]) { assert.equal(cells(x, y), "", `${x} ${y}`); assert.equal(cells(y, x), "", `${y} ${x}`); }
  // a name changed after what is shown of it
  const long = "n".repeat(500);
  assert.deepEqual(compared(sheet(`id,${long}1\n1,2\n`), sheet(`id,${long}2\n1,2\n`)).columns, [[0, 0], [1, -1], [-1, 1]]);
});

test("CSV: what is called the same is, whatever the tables", () => {
  const roll = dice(21), some = [...ALIKE.flat(), "", "a", '"a"', '"a""b"', 'a"b', 'a""b'];
  const value = (c) => (c.length > 1 && c.startsWith('"') && c.endsWith('"') ? c.slice(1, -1).replaceAll('""', '"') : c);
  for (let i = 0; i < 400; i++) {
    const make = () => [["p", "q", "r"], ...Array.from({ length: 1 + roll() * 12 }, () => Array.from({ length: 3 }, () => some[Math.floor(roll() * some.length)]))];
    const x = make(), y = roll() < 0.5 ? make() : x.map((r, n) => r.map((c) => (n && roll() < 0.2 ? some[Math.floor(roll() * some.length)] : c)));
    const { rows, said, differs } = compared(sheet(x.map((r) => r.join()).join("\n")), sheet(y.map((r) => r.join()).join("\n")));
    assert.deepEqual([rows.filter((r) => r[0] >= 0).length, rows.filter((r) => r[1] >= 0).length], [x.length, y.length]);
    for (const r of rows) {
      if (r[0] < 0 || r[1] < 0) continue;
      const off = [0, 1, 2].map((c) => value(x[r[0]][c]) !== value(y[r[1]][c]));
      assert.deepEqual([0, 1, 2].map((c) => differs(r, c)), off);
      assert.equal(said(r), off.includes(true) ? "changed" : "");
    }
  }
});

test("CSV: a table made so that every quick number is the same is still quick", () => {
  // 2^17 rows of 17 cells, each one of two that are alike by their number
  const [p, q] = ALIKE[0], make = (flip) => sheet(`${Array.from({ length: 17 }, (_, c) => `c${c}`).join()}\n${Array.from({ length: 1 << 17 }, (_, r) => Array.from({ length: 17 }, (_, c) => (((r ^ flip) >> c) & 1 ? p : q)).join()).join("\n")}`);
  const a = make(0), b = make(5), ms = worked(), { rows, said, differs } = compared(a, b);
  for (const r of rows) if (r[0] >= 0 && r[1] >= 0) assert.equal(said(r) === "changed", r[0] !== 0 && ((r[0] - 1) ^ 5) !== r[1] - 1);
  assert.ok(ms() < 10_000, `${ms()} ms`);
  assert.equal(typeof differs(rows[1], 0), "boolean");
});

test("two lists side by side: pairs hold the same, in order, and a large one is quick", () => {
  const roll = dice(8);
  for (let i = 0; i < 300; i++) {
    const make = () => Array.from({ length: roll() * 40 }, () => Math.floor(roll() * 6)), a = make(), b = make(), p = same(a, b);
    p.forEach(([x, y], k) => { assert.equal(a[x], b[y]); if (k) assert.ok(x > p[k - 1][0] && y > p[k - 1][1]); });
  }
  const a = Array.from({ length: 400_000 }, (_, i) => i), b = a.filter((i) => i % 1000).map((i) => (i % 777 ? i : -i - 1)), ms = worked(), p = same(a, b);
  assert.equal(p.length, a.filter((i) => i % 1000 && i % 777).length);
  assert.ok(ms() < 5000);
  // nothing alike, and all alike
  same(a, a.map((i) => -i - 1));
  same(new Array(400_000).fill(1), new Array(399_000).fill(1));
});

const read = (s) => fg(new Uint8Array(Buffer.from(s)));

test(".fg: its words, nothing of a line left out", () => {
  assert.deepEqual(words("param top.r = 2.5mm  # a radius"), [["k", "param"], ["", " top.r = "], ["n", "2.5mm"], ["", "  "], ["c", "# a radius"]]);
  assert.deepEqual(words("for i in 0..n {").filter(([k]) => k), [["k", "for"], ["k", "in"], ["n", "0"]]);
  assert.deepEqual(words('a = part("x # 1.fg", at: b.at)').filter(([k]) => k), [["f", "part"], ["s", '"x # 1.fg"'], ["k", "at"]]);
  const roll = dice(6), bits = ["#", '"', "1e", ".", "..", "param", " ", "é", "\u{1F600}", "0.5in", "(", "\\", "\t"];
  for (let i = 0; i < 3000; i++) { const s = Array.from({ length: roll() * 20 }, () => bits[Math.floor(roll() * bits.length)]).join(""); assert.equal(words(s).map(([, t]) => t).join(""), s); }
});

test(".fg: what kind of file, and its parameters", () => {
  const { kind, params } = read("# A plate\nshared L = 40  # length\nparam hole[left].d = L / 8 # of the left one\nparam top.r = 2\nbody = extrude(s, 3)\n");
  assert.equal(kind, "Part");
  assert.deepEqual(params, [{ of: null, name: "L", value: "40", note: "length", line: 1 }, { of: "hole[left]", name: "d", value: "L / 8", note: "of the left one", line: 2 }, { of: "top", name: "r", value: "2", note: "", line: 3 }]);
  for (const [s, k] of [["assembly\n", "Assembly"], ['shared a = 1\nbase = part("base.fg", ground: true)\n', "Assembly"], ["pcb {\n", "Board"], ["harness(a, b)\n", "Harness"], ["robot = 3\n", "Part"], ["", "Part"]]) assert.equal(read(s).kind, k, s);
  refused(() => read("\n".repeat(60_000)), /too long/);
  refused(() => read("a".repeat(30_000)), /too long/);
});

test(".fg: which have a solid, by their start", () => {
  const of = (s) => solid(new Uint8Array(Buffer.from(s)));
  for (const s of ["", "a = 1\n", "assembly\nb = 2\n", "# drawing\nh = 4", "drawing_w = 3\n", "\u0000\u0001"]) assert.equal(of(s), true, s);
  for (const s of ["drawing\n", "# an A3\r\n\r\nschematic # x\r\n", "pcb\n", "machining", "symbol_library\n", "urdf\n"]) assert.equal(of(s), false, s);
});

test(".fg: a file it names is one of the repository's, or none", () => {
  for (const [s, from, to] of [['"arm.fg"', "robot/all.fg", "robot/arm.fg"], ['"../lib/nut.step"', "a/b/c.fg", "a/lib/nut.step"], ['"./x.fg"', "y.fg", "x.fg"], ['"../../x.fg"', "a/b.fg", null], ['"/etc/x.fg"', "b.fg", null], ['"https://a.org/x.fg"', "b.fg", null], ['"javascript:x.fg"', "b.fg", null], ['"lid"', "b.fg", null], ['"notes.exe"', "b.fg", null]]) assert.equal(named(s, from), to, s);
});
