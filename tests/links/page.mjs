// The page a link opens, in a real browser (docs/design/links.md): what is
// shared is seen, played from its middle and saved whole; a password is asked
// for; an ended link says so; what was shared is never run, whatever it is
// named and holds; nothing is asked of anywhere else; the key is sent to nobody.
//   node page.mjs <the page's files> <core/links> <chromium> <ffmpeg> [folder for pictures]
// The door is made up here, and seals as core/links does: that both seal alike
// is held by core/links/tests/vectors.json, which is opened here too.
import { execFileSync } from "node:child_process";
import { createServer } from "node:http";
import { mkdir, mkdtemp, readFile, readdir, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join } from "node:path";
import { crc32, deflateSync, gunzipSync } from "node:zlib";
import { browser, page } from "../window/corner.mjs";

const [files, core, chromium, ffmpeg, pictures] = process.argv.slice(2);
const { subtle } = globalThis.crypto;
const bad = [];
let held = 0;
const check = (what, ok, got = "") => { if (ok) held++; else bad.push(`${what}${got === "" ? "" : `: ${JSON.stringify(got)}`}`); };
const text = new TextEncoder(), hex = (b) => Buffer.from(b).toString("hex"), cat = (...a) => Buffer.concat(a.map((x) => Buffer.from(x)));

// ---- the keys and the seals

const derived = async (from, what) => new Uint8Array(await subtle.deriveBits({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(), info: text.encode(`commonty link v1 ${what}`) }, await subtle.importKey("raw", from, "HKDF", false, ["deriveBits"]), 256));
const gcm = async (key, iv, additionalData, data) => new Uint8Array(await subtle.encrypt({ name: "AES-GCM", iv, additionalData }, await subtle.importKey("raw", key, "AES-GCM", false, ["encrypt"]), data));
const SEGMENT = 256 * 1024;

async function link({ title, items, password = null, kind = "files", coming, adds, opens, secret = crypto.getRandomValues(new Uint8Array(32)) }) {
  const id = await derived(secret, "id");
  let list = await derived(secret, "list"), proof = null;
  if (password) {
    const typed = await subtle.importKey("raw", text.encode(password), "PBKDF2", false, ["deriveBits"]);
    const both = cat(secret, new Uint8Array(await subtle.deriveBits({ name: "PBKDF2", hash: "SHA-256", salt: await derived(secret, "password salt"), iterations: 600_000 }, typed, 256)));
    [list, proof] = [await derived(both, "list with password"), await derived(both, "proof")];
  }
  const packs = {}, said = [];
  let n = 0, at = 0, out = [];
  const sealed1 = async (data) => {
    const key = crypto.getRandomValues(new Uint8Array(32)), from = at, many = Math.max(1, Math.ceil(data.length / SEGMENT));
    for (let i = 0; i < many; i++) {
      const iv = Buffer.alloc(12);
      iv.writeUInt32BE(i, 7);
      iv[11] = i + 1 === many ? 1 : 0;
      const s = await gcm(key, iv, text.encode("commonty link part v1"), data.subarray(i * SEGMENT, (i + 1) * SEGMENT));
      out.push(s);
      at += s.length;
    }
    return { pack: n, at: from, size: data.length, key: hex(key) };
  };
  for (const [name, data, about, small = {}, spoilt = false] of items) {
    const parts = { whole: await sealed1(data) };
    if (spoilt) parts.whole.key = hex(crypto.getRandomValues(new Uint8Array(32)));
    for (const [what, d] of Object.entries(small)) parts[what] = await sealed1(d);
    said.push({ name, parts, about });
  }
  packs[n++] = cat(...out);
  let plain = Buffer.from(JSON.stringify({ kind, title, items: said, coming, adds, opens }));
  plain = cat(plain, Buffer.alloc(4096 - 28 - (plain.length - (4096 - 28)) % 4096 % 4096, " ")).subarray(0, Math.ceil((plain.length + 28) / 4096) * 4096 - 28);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const sealed = cat(iv, await gcm(list, iv, cat(text.encode("commonty link list v1"), id), plain));
  return { id: hex(id), hash: Buffer.from(cat([1], secret)).toString("base64url"), secret, packs, list: sealed, proof: proof && hex(proof) };
}

// ---- the door

const TYPES = { ".js": "text/javascript; charset=utf-8", ".css": "text/css; charset=utf-8", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
// the page's rules, as the box's program sends them
const rules = /RULES: &str = "([^;]+(?:;[^"]*)?)"/s.exec(await readFile(join(core, "boxes/src/serving.rs"), "utf8"))[1].replace(/\\\n\s*/g, "");
const links = new Map(), asked = [], came = new Map();
let slow = 0, thin = 0, busy = 0, lost = 0, hold = null, fails = null;
const door = createServer(async (req, res) => {
  const url = new URL(req.url, "http://x");
  asked.push({ when: Date.now(), url: req.url, headers: JSON.stringify(req.headers), method: req.method });
  const say = (status, headers = {}, body = "") => { res.writeHead(status, { "x-content-type-options": "nosniff", ...headers }); res.end(body); };
  if (url.pathname === "/") return say(200, { "content-type": "text/html; charset=utf-8", "content-security-policy": rules, "referrer-policy": "no-referrer" }, await readFile(join(files, "index.html")));
  const file = /^\/_\/([\w./-]+)$/.exec(url.pathname)?.[1];
  if (file && !file.includes("..") && TYPES[extname(file)]) {
    // one that comes late, and one that does not come the first time
    if (hold?.file === file) await hold.until;
    if (fails === file) { fails = null; return req.socket.destroy(); }
    const head = { "content-type": TYPES[extname(file)], "service-worker-allowed": "/" };
    const small = /\bgzip\b/.test(req.headers["accept-encoding"]) && await readFile(join(files, `${file}.gz`)).catch(() => null);
    if (small) return say(200, { ...head, "content-encoding": "gzip" }, small);
    return readFile(join(files, file)).then((b) => say(200, head, b), () => say(404));
  }
  const [, into, given] = /^\/v1\/added\/([0-9a-f]{64})\/([0-9a-f]{64})$/.exec(url.pathname) ?? [];
  if (into) {
    const l = links.get(into), at = Number(url.searchParams.get("at")), of = Number(url.searchParams.get("of")), body = [];
    for await (const b of req) body.push(b);
    if (!l?.takes) return say(404);
    if (l.proof && req.headers["link-proof"] !== l.proof) return say(401);
    if (l.full) return say(507);
    if (busy > 0) { busy--; return say(429, { "retry-after": "1" }); }
    const one = came.get(given) ?? { of, bytes: Buffer.alloc(0) }, piece = Buffer.concat(body);
    if (at !== one.bytes.length || piece.length > 4 << 20 || at + piece.length > of) return say(409, { "link-have": String(one.bytes.length) });
    one.bytes = Buffer.concat([one.bytes, piece]);
    came.set(given, one);
    // the answer is lost on its way: the page asks again and hears how far it is
    if (lost > 0) { lost--; return req.socket.destroy(); }
    return say(200, { "link-have": String(one.bytes.length) });
  }
  const [, id, pack] = /^\/v1\/packs\/([0-9a-f]{64})\/(list|\d+)$/.exec(url.pathname) ?? [];
  const l = links.get(id);
  if (!l) return say(404);
  if (l.proof && req.headers["link-proof"] !== l.proof) return say(401);
  if (busy > 0) { busy--; return say(429, { "retry-after": "1" }); }
  if (l.late) return say(429, { "retry-after": "5000" });
  if (l.once && pack !== "list") {
    l.who ??= req.headers["link-opening"];
    if (!l.who || l.who !== req.headers["link-opening"]) return say(404);
  }
  const all = pack === "list" ? l.list : l.packs[pack], from = Number(url.searchParams.get("from")), asks = Number(url.searchParams.get("to"));
  // the list is given as far as it goes, as the door does
  const to = pack === "list" && all ? Math.min(asks, all.length) : asks;
  if (!all || !(from < to && to <= all.length && asks - from <= 4 << 20)) return say(404);
  if (slow) await new Promise((r) => setTimeout(r, slow));
  // a thin line: a little at a time
  if (thin) {
    res.writeHead(200, { "content-type": "application/octet-stream", "link-length": String(all.length) });
    for (let at = from; at < to && !res.destroyed; at += 64 << 10) { res.write(all.subarray(at, Math.min(to, at + (64 << 10)))); await new Promise((r) => setTimeout(r, thin)); }
    return res.end();
  }
  say(200, { "content-type": "application/octet-stream", "link-length": String(all.length), "content-disposition": "attachment", "content-security-policy": "sandbox; default-src 'none'" }, all.subarray(from, to));
});
await new Promise((done) => door.listen(0, "127.0.0.1", done));
const site = `http://127.0.0.1:${door.address().port}/`;

// ---- what is shared

function png(w, h) {
  const rows = Buffer.concat(Array.from({ length: h }, (_, y) => Buffer.from([0, ...Array.from({ length: w }, (_, x) => [40 + x, 90 + y, 160]).flat()])));
  const chunk = (type, data) => { const b = cat(text.encode(type), data), n = Buffer.alloc(4), c = Buffer.alloc(4); n.writeUInt32BE(data.length); c.writeUInt32BE(crc32(b)); return cat(n, b, c); };
  const head = Buffer.alloc(13); head.writeUInt32BE(w); head.writeUInt32BE(h, 4); head.set([8, 2, 0, 0, 0], 8);
  return cat([137, 80, 78, 71, 13, 10, 26, 10], chunk("IHDR", head), chunk("IDAT", deflateSync(rows)), chunk("IEND", new Uint8Array()));
}
const dir = await mkdtemp(join(tmpdir(), "links-"));
execFileSync(ffmpeg, ["-hide_banner", "-loglevel", "error", "-y", "-f", "lavfi", "-i", "testsrc2=size=640x360:rate=24:duration=40", "-f", "lavfi", "-i", "sine=frequency=440:duration=40", "-c:v", "libvpx", "-b:v", "1500k", "-deadline", "realtime", "-cpu-used", "8", "-c:a", "libvorbis", join(dir, "film.webm")]);
const film = await readFile(join(dir, "film.webm"));
const PDF = Buffer.from("%PDF-1.4\n1 0 obj<</Type/Catalog/Pages 2 0 R/OpenAction<</S/JavaScript/JS(app.alert\\(1\\))>>>>endobj\n2 0 obj<</Type/Pages/Kids[3 0 R]/Count 1>>endobj\n3 0 obj<</Type/Page/Parent 2 0 R/MediaBox[0 0 200 200]>>endobj\ntrailer<</Root 1 0 R>>\n");
const RUNS = "try{(window.top||window).ran=1}catch(e){};fetch('/ran');";
const HOSTILE = {
  "page.html": `<!doctype html><script>${RUNS}</script><img src=x onerror="${RUNS}">`,
  "drawing.svg": `<svg xmlns="http://www.w3.org/2000/svg" onload="${RUNS}"><script>${RUNS}</script></svg>`,
  "notes.md": `# Hello\n\n<script>${RUNS}</script>\n<img src=x onerror="${RUNS}">\n\n[press](javascript:${encodeURIComponent(RUNS)}) [out](https://elsewhere.example/)\n\n![p](https://elsewhere.example/p.png)\n`,
  "script.js": RUNS,
  "not a picture.png": `<!doctype html><script>${RUNS}</script>`,
  "not a film.webm": `<!doctype html><script>${RUNS}</script>`,
  "not a paper.pdf": `<!doctype html><script>${RUNS}</script>`,
  '<img src=x onerror="fetch(`\/ran`)">.txt': "a name that is markup",
  "../../out of here.txt": "climbs",
};
const long = Buffer.from(Array.from({ length: 3_000_000 }, (_, i) => (i * 7 + (i >> 9)) & 255));
const items = [
  ["beach.png", png(300, 200)], ["film.webm", film], ["long.bin", long], ["empty.txt", Buffer.alloc(0)], ["plan.txt", Buffer.from("Open the house\nin May")], ["a paper.pdf", PDF],
  ["Dinner/soup.md", Buffer.from("# Soup\n\n- onions\n")], ["Dinner/Summer/bread.txt", Buffer.from("flour")],
  ...Object.entries(HOSTILE).map(([n, d]) => [`Odd/${n}`, Buffer.from(d)]),
];
const all = await link({ title: "Lake house <b>2027</b>", items });
const one = await link({ title: "beach.png", items: [items[0]] });
const secret = await link({ title: "Only for Oma", items: [items[4]], password: "caf\u00e9 au lait" });
for (const l of [all, one, secret]) links.set(l.id, l);

// ---- the page

const b = await browser(chromium);
// the kit's own styles, all of them: what of them fits something on the page has
// to be in those the page was given (app/links-site.py)
const KIT = await readFile(process.env.KIT ?? join(core, "../../app/web/kit/kit.css"), "utf8"), undressed = new Set();
const dressed = async (p) => { for (const s of await p.run(`(() => {
  const each = (rules) => [...rules].flatMap((r) => (r.selectorText ? r.selectorText.split(/,(?![^(\\[]*[)\\]])/).map((s) => s.trim()) : r.cssRules && !(r instanceof CSSKeyframesRule) ? each(r.cssRules) : []));
  const kit = new CSSStyleSheet(); kit.replaceSync(${JSON.stringify(KIT)});
  const given = [...document.styleSheets].find((s) => s.href?.endsWith("/kit.css"));
  if (!given) return ["no kit.css"];
  const has = new Set(each(given.cssRules));
  return each(kit.cssRules).filter((s) => { if (has.has(s)) return false; try { return document.querySelector(s.replace(/::[\\w-]+|:(hover|active|focus(-visible|-within)?|disabled|checked|open)/g, "") || "*"); } catch { return false; } });
})()`)) undressed.add(s); };
const shot = async (p, name) => { await dressed(p); if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), await p.shot()); } };
// what is saved is kept here instead of on a disk
const SAVED = `window.saved = []; const real = URL.createObjectURL; const blobs = new Map();
  URL.createObjectURL = (b) => { const u = real.call(URL, b); blobs.set(u, b); return u; };
  HTMLAnchorElement.prototype.click = function () { window.saved.push({ name: this.download, blob: blobs.get(this.href), type: blobs.get(this.href)?.type }); };
  delete window.showSaveFilePicker;`;
const open = async (hash, o = {}) => { const p = await page(b, { width: 1100, height: 760, script: SAVED, ...o }); await p.open(`${site}#${hash}`); const close = p.close; p.close = async () => { await dressed(p); await close.call(p); }; return p; };
const press = (p, find) => p.run(`(${find}).click()`);
const back = async (p) => { await press(p, "document.querySelector('[aria-label=Back]')"); await p.until("!document.querySelector('.lk-one')", "the list again"); };
const row = (name) => `[...document.querySelectorAll(".lk-open")].find((r) => r.querySelector("b").textContent === ${JSON.stringify(name)})`;
const words = (p) => p.run("document.body.innerText");
const settled = (p) => p.until("document.querySelector('.lk-stage') && !document.querySelector('.lk-stage > .c-spin')", "what is open");
const bytesOf = (p) => p.run("saved.at(-1).blob.arrayBuffer().then((b) => crypto.subtle.digest('SHA-256', b)).then((d) => Array.from(new Uint8Array(d), (x) => x.toString(16).padStart(2, '0')).join(''))");
const sha = async (d) => hex(await subtle.digest("SHA-256", d));

async function vectors() {
  // the page's own code against what the Rust is held to
  const { openList, openSegment, keys, read, Newer } = await import(join(files, "site/opens.js"));
  const v = JSON.parse(await readFile(join(core, "tests/vectors.json"), "utf8"));
  const l = read(`#AQIC${"AgIC".repeat(10)}`), un = (s) => new Uint8Array(Buffer.from(s, "hex"));
  const k = await keys(l), w = await keys(l, "correct horse");
  check("the keys are core/links's", hex(k.id) === v.open.id && hex(k.list) === v.open.list && hex(w.list) === v.password.list && hex(w.proof) === v.password.proof);
  const list = await openList(un(v.open.sealed), k);
  check("a list opens", list.title === "Pinned");
  const part = list.items[0].parts.whole;
  const key = await subtle.importKey("raw", un(part.key), "AES-GCM", false, ["decrypt"]);
  check("a part opens", Buffer.from(await openSegment(key, part.size, 0, un(v.part))).toString() === "hello");
  const { sealer } = await import(join(files, "site/adds.js"));
  const curve = { name: "ECDH", namedCurve: "P-256" }, a = v.added;
  const own = { privateKey: await subtle.importKey("jwk", a.own, curve, true, ["deriveBits"]), publicKey: await subtle.importKey("jwk", { ...a.own, d: undefined }, curve, true, []) };
  const made = await sealer({ to: a.to }, un(a.id), new File(["hello"], "Größe.txt"), own);
  check("what is added is sealed as core/links opens it", hex(await made.bytes(0, made.length)) === a.sealed);
  let newer = false;
  try { read(`#BQIC${"AgIC".repeat(10)}`); } catch (e) { newer = e instanceof Newer; }
  check("another version is not taken for this one", newer && read("#abc") === null && read("") === null);
}

async function seen() {
  busy = 2; // the box asks for a moment first
  const p = await open(all.hash);
  await p.until("document.querySelector('.lk-list')", "the list");
  check("the title is text", await p.run("document.querySelector('h1').textContent") === "Lake house <b>2027</b>");
  check("folders and files", (await p.run("[...document.querySelectorAll('.lk-open b')].map((b) => b.textContent).join('|')")) === "Dinner|Odd|a paper.pdf|beach.png|empty.txt|film.webm|long.bin|plan.txt");
  await shot(p, "list");
  await press(p, row("Dinner"));
  await press(p, row("Summer"));
  check("a folder in a folder", await p.run(`Boolean(${row("bread.txt")})`));
  await press(p, "document.querySelector('.lk-path button')");
  await press(p, row("beach.png"));
  await p.until("document.querySelector('.lk-stage img')?.naturalWidth === 300", "the picture");
  await p.rest();
  await shot(p, "picture");
  await back(p);
  await press(p, row("plan.txt"));
  await settled(p);
  check("a text is read", (await p.run("document.querySelector('.lk-text').textContent")) === "Open the house\nin May");
  await back(p);
  await press(p, row("a paper.pdf"));
  await settled(p);
  check("a PDF is in the browser's own viewer, or to be saved", await p.run("navigator.pdfViewerEnabled ? document.querySelector('.lk-stage iframe')?.src.startsWith('blob:') : Boolean(document.querySelector('.lk-none'))"));
  await p.close();
}

async function plays() {
  const p = await open(all.hash);
  await p.until(row("film.webm"), "the list");
  const before = asked.length;
  await press(p, row("film.webm"));
  await p.until("document.querySelector('.lk-stage video')?.readyState >= 1", "the film's start");
  const first = asked.slice(before).filter((a) => a.url.includes("/v1/packs/")).reduce((n, a) => n + Number(/to=(\d+)/.exec(a.url)[1]) - Number(/from=(\d+)/.exec(a.url)[1]), 0);
  await p.run("(() => { const v = document.querySelector('video'); v.muted = true; v.currentTime = 30; return v.play(); })()");
  await p.until("(() => { const v = document.querySelector('video'); return v.currentTime > 30.3 && !v.error; })()", "the film from its middle");
  await p.run("document.querySelector('video').pause()");
  await shot(p, "film");
  check("a film starts before all of it is here", first < film.length, { first, film: film.length });
  const src = await p.run("document.querySelector('video').src");
  check("nothing but a player is answered", await p.run(`Promise.all([fetch(${JSON.stringify(src)}).then((r) => r.status), new Promise((done) => { const f = document.createElement('iframe'); f.onload = () => done(1); f.src = ${JSON.stringify(src)}; document.body.append(f); setTimeout(() => done(1), 1500); })]).then(([s]) => s)`) === 404);
  await p.close();
}

async function saves() {
  const p = await open(all.hash);
  await p.until(row("long.bin"), "the list");
  await press(p, "document.querySelector('[aria-label=\"Download long.bin\"]')");
  await p.until("saved.length === 1", "the file saved");
  check("a file is saved whole", await bytesOf(p) === await sha(long) && await p.run("saved[0].name") === "long.bin");
  check("as nothing a browser would open", await p.run("saved[0].type") === "application/octet-stream");
  await press(p, "[...document.querySelectorAll('c-button button')].find((x) => x.textContent === 'Download all')");
  await p.until("saved.length === 2", "all of it saved");
  const zip = Buffer.from(await p.run("saved[1].blob.arrayBuffer().then((b) => { let s = ''; const u = new Uint8Array(b); for (let i = 0; i < u.length; i += 32768) s += String.fromCharCode(...u.subarray(i, i + 32768)); return btoa(s); })"), "base64");
  await writeFile(join(dir, "all.zip"), zip);
  const got = JSON.parse(execFileSync("python3", ["-I", "-c", "import zipfile,json,sys,hashlib\nz=zipfile.ZipFile(sys.argv[1])\nassert z.testzip() is None\nprint(json.dumps({n:hashlib.sha256(z.read(n)).hexdigest() for n in z.namelist()}))", join(dir, "all.zip")]).toString());
  const names = Object.keys(got);
  check("all of it, each whole", names.length === items.length && got["film.webm"] === await sha(film) && got["Dinner/Summer/bread.txt"] === await sha(Buffer.from("flour")) && got["empty.txt"] === await sha(Buffer.alloc(0)), names);
  check("no name leads out of its folder", names.every((n) => !n.split("/").includes("..") && !n.startsWith("/")) && names.includes("Odd/out of here.txt"), names);
  check("nothing is said once it is done", await p.run("document.querySelector('#saving').textContent") === "");
  // stopped: nothing is saved
  slow = 300;
  await press(p, "document.querySelector('[aria-label=\"Download film.webm\"]')");
  await p.until("document.querySelector('.lk-saving')", "how far it is");
  await shot(p, "saving");
  await press(p, "document.querySelector('.lk-saving button')");
  slow = 0;
  await new Promise((r) => setTimeout(r, 900));
  check("a stopped one is not saved", await p.run("saved.length") === 2);
  await p.close();
}

// a page that runs what was shared
async function hostile() {
  const p = await open(all.hash);
  await p.until(row("Odd"), "the list");
  await press(p, row("Odd"));
  await p.rest();
  const names = await p.run("[...document.querySelectorAll('.lk-open b')].map((b) => b.textContent)");
  check("a name that is markup is text", names.some((n) => n.startsWith("<img")) && await p.run("!document.querySelector('.lk-list img')"), names);
  for (const name of names) {
    if (!await p.run(`Boolean(${row(name)})`)) { check(`${name} is there`, name === ".."); continue; }
    await press(p, row(name));
    if (await p.run("Boolean(document.querySelector('.lk-list'))")) { await press(p, "[...document.querySelectorAll('.lk-path button')].at(-2)"); continue; }
    await settled(p);
    await new Promise((r) => setTimeout(r, 300));
    const stage = await p.run("(() => { const s = document.querySelector('.lk-stage'), a = [...s.querySelectorAll('a')].map((x) => x.getAttribute('href')), f = s.querySelector('iframe'); return { scripts: s.querySelectorAll('script').length, on: s.querySelectorAll('[onerror],[onload]').length, a, frame: f && f.src }; })()");
    check(`${name} is shown and not run`, !stage.scripts && !stage.on && !stage.a.some((h) => /^\s*javascript/i.test(h)), stage);
    if (name.endsWith(".svg")) check("an SVG is only saved", await p.run("Boolean(document.querySelector('.lk-none'))"));
    if (name === "notes.md") check("its links leave without saying from where", await p.run("[...document.querySelectorAll('.lk-stage a')].every((x) => x.rel.includes('noreferrer') && x.target === '_blank')"));
    await back(p);
  }
  check("nothing shared ran", await p.run("window.ran === undefined"));
  await p.close();
}

async function password() {
  const p = await open(secret.hash);
  await p.until("document.querySelector('#password input')", "the question");
  const type = async (w) => { await p.run(`document.querySelector('#password input').value = ${JSON.stringify(w)}`); await press(p, "document.querySelector('.lk-ask c-button button')"); };
  check("no name before the password", !(await words(p)).includes("Oma") && await p.run("document.title") === "Commonty");
  await type("wrong");
  await p.until("document.querySelector('#password .wrong')?.textContent.includes('not the password')", "that it is not");
  await shot(p, "password");
  // the same word as another keyboard writes it
  await type("cafe\u0301 au lait");
  await p.until("document.querySelector('.lk-text')", "what is shared");
  await p.close();
}

async function ends() {
  const gone = await open(Buffer.from(cat([1], crypto.getRandomValues(new Uint8Array(32)))).toString("base64url"));
  await gone.until("document.body.innerText.includes('This link has ended')", "that it has ended");
  await shot(gone, "ended");
  await gone.close();
  const cut = await open(all.hash.slice(0, 30));
  await cut.until("document.body.innerText.includes('Part of this link is missing')", "that it is cut");
  await cut.close();
  // ended while someone looks
  const p = await open(one.hash, { width: 390, height: 780 });
  await p.until("document.querySelector('.lk-stage img')?.naturalWidth === 300", "the one picture at once");
  await p.rest();
  check("nothing past a phone's edge", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  await shot(p, "phone");
  links.delete(one.id);
  await press(p, "document.querySelector('.lk-bar c-button button')");
  await p.until("document.querySelector('#saving').textContent.includes('This link has ended')", "that it has ended meanwhile");
  await p.close();
  links.set(one.id, { ...one, late: true });
  const late = await open(one.hash);
  await late.until("document.body.innerText.includes('It opens again at')", "when it opens again");
  await late.close();
}

// opened while its files are still being sent
async function comes() {
  const early = await link({ title: "Garden", items: [items[0]], coming: 1 });
  links.set(early.id, early);
  const p = await open(early.hash);
  await p.until("document.querySelector('.lk-top .said')?.textContent.includes('1 more is still being sent')", "that more is coming");
  check("what is there is shown", (await words(p)).includes("beach.png"));
  // all there: the same link, with a list of its own
  const whole = await link({ title: "Garden", items: [items[0], items[4]], secret: early.secret });
  links.set(early.id, whole);
  await p.until("document.querySelectorAll('.lk-row').length === 2 && !document.querySelector('.lk-top .said').textContent.includes('sent')", "the rest by itself", 30);
  await p.close();
}

// ---- adding

const curve = { name: "ECDH", namedCurve: "P-256" };
const owner = await subtle.generateKey(curve, true, ["deriveBits"]);
const ownerTo = hex(await subtle.exportKey("raw", owner.publicKey));
// what came, opened as the owner's device does
async function got(id, { of, bytes }) {
  if (bytes.length !== of) return null;
  const from = bytes.subarray(0, 65), un = (s) => new Uint8Array(Buffer.from(s, "hex"));
  const shared = await subtle.importKey("raw", await subtle.deriveBits({ name: "ECDH", public: await subtle.importKey("raw", from, curve, false, []) }, owner.privateKey, 256), "HKDF", false, ["deriveKey"]);
  const key = (what) => subtle.deriveKey({ name: "HKDF", hash: "SHA-256", salt: new Uint8Array(), info: cat(text.encode(`commonty link added v1 ${what}\0`), un(id), from, un(ownerTo)) }, shared, { name: "AES-GCM", length: 256 }, false, ["decrypt"]);
  const name = JSON.parse(Buffer.from(await subtle.decrypt({ name: "AES-GCM", iv: new Uint8Array(12), additionalData: text.encode("commonty link added name v1") }, await key("name"), bytes.subarray(65, 1105))).toString()).name;
  const file = await key("file"), body = bytes.subarray(1105), step = SEGMENT + 16, many = Math.ceil(body.length / step), out = [];
  for (let i = 0; i < many; i++) {
    const iv = Buffer.alloc(12);
    iv.writeUInt32BE(i, 7);
    iv[11] = i + 1 === many ? 1 : 0;
    out.push(Buffer.from(await subtle.decrypt({ name: "AES-GCM", iv, additionalData: text.encode("commonty link part v1") }, file, body.subarray(i * step, (i + 1) * step))));
  }
  return { name, data: Buffer.concat(out) };
}
// files given to the page as a drop gives them; what is made is `size` bytes of its place's number
const drop = (p, list) => p.run(`(() => { const d = new DataTransfer(); for (const [name, size] of ${JSON.stringify(list)}) d.items.add(new File([Uint8Array.from({ length: size }, (_, i) => (i * 7 + (i >> 9)) & 255)], name));
  dispatchEvent(new DragEvent("drop", { dataTransfer: d, cancelable: true })); })()`);
const said = (p, what, seconds = 30) => p.until(`document.querySelector("#adding").textContent.includes(${JSON.stringify(what)})`, what, seconds);

async function adds() {
  const may = { to: ownerTo, most: 9_000_000 };
  const open1 = await link({ title: "Wedding", items: [items[0]], adds: may, password: "for the family" });
  links.set(open1.id, { ...open1, takes: true });
  const p = await open(open1.hash, { width: 390, height: 780 });
  await p.until("document.querySelector('#password input')", "the password");
  await p.run("(() => { const f = document.querySelector('#password'); f.value = 'for the family'; document.querySelector('.lk-ask').requestSubmit(); })()");
  await p.until("[...document.querySelectorAll('c-button')].some((b) => b.textContent.trim() === 'Add files')", "Add files");
  check("who sees it is said", (await words(p)).includes("Only whoever made this link sees what you add"));
  await shot(p, "adds");
  check("a phone is wide enough", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  busy = 1; lost = 1;
  const odd = `<img src=x onerror="fetch('/ran')">.jpg`;
  await drop(p, [["Oma dances.mov", 6_000_000], [odd, 5], ["empty", 0], ["too large.bin", 9_000_001]]);
  await said(p, "3 files added");
  const all = await Promise.all([...came.values()].map((c) => got(open1.id, c)));
  const byName = new Map(all.map((c) => [c?.name, c?.data]));
  check("each came whole, once", all.length === 3 && Buffer.from(Array.from({ length: 6_000_000 }, (_, i) => (i * 7 + (i >> 9)) & 255)).equals(byName.get("Oma dances.mov") ?? Buffer.alloc(0)) && byName.get(odd)?.length === 5 && byName.get("empty")?.length === 0, all.map((c) => [c?.name, c?.data.length]));
  check("what did not is said", (await words(p)).includes("too large.bin: it is larger than 9.0 MB"));
  await shot(p, "added");
  check("what is on its way is under no name", ![...came.values()].some((c) => c.bytes.includes("dances")));
  // no room, then none taken any more
  links.get(open1.id).full = true;
  await drop(p, [["a.txt", 5], ["b.txt", 5]]);
  await said(p, "Nothing was added");
  check("both are said, and why", (await words(p)).match(/there is no room for more now/g)?.length === 2);
  Object.assign(links.get(open1.id), { full: false, takes: false });
  await drop(p, [["a.txt", 5]]);
  await said(p, "takes no more files");
  // stopped half way
  Object.assign(links.get(open1.id), { takes: true });
  busy = 5;
  const before = came.size;
  await drop(p, [["a.txt", 5], ["b.txt", 5]]);
  await p.until("document.querySelector('#adding c-iconbutton[label=\"Stop adding\"], #adding [aria-label=\"Stop adding\"]')", "a way to stop");
  await press(p, "document.querySelector('#adding button')");
  await said(p, "Stopped");
  busy = 0;
  check("nothing more is sent", came.size === before);
  await p.close();
  // a link that takes none has no such button, and what is dropped on it stays where it was
  const none = await open(all1.hash);
  await none.until("document.querySelector('.lk-list')", "the list");
  await drop(none, [["a.txt", 5]]);
  await none.rest();
  check("no adding where nobody said so", came.size === before && !(await words(none)).includes("Add files") && (await none.run("document.querySelector('#adding').textContent")) === "");
  await none.close();
}
const all1 = all;

// ---- as someone outside sees it, on a phone

async function outside() {
  const size = { width: 390, height: 780 }, down = "[...document.querySelectorAll('.lk-stage c-button')].find((b) => b.textContent.trim() === 'Download')";
  const trip = await link({ title: "Trip", items: [["Plans/a.txt", Buffer.from("a")], ["Plans/Old/b.txt", Buffer.from("b")], ["budget.xlsx", Buffer.alloc(2_000_000, 7)], ["code.py", Buffer.from("def a():\n    return 1\n")], ["costs.csv", Buffer.from("tent,40\n")],
    ["notes.md", Buffer.from("# Boat\n\n| Day | Tide |\n| --- | --- |\n| Fri | 14:10 |\n")], ["song.webm", film, { length: 40_000 }, { tile: items[0][1] }], ["tide.mp3", Buffer.alloc(3000)], ["words.txt", Buffer.from("under the blue pot")]] });
  const none = await link({ title: "Nothing yet", items: [] });
  for (const l of [trip, none]) links.set(l.id, l);
  const e = await open(none.hash, size);
  await e.until("document.querySelector('.lk-top h1')", "the empty one");
  check("an empty one says so", (await words(e)).includes("Nothing is in it") && !await e.run("Boolean(document.querySelector('.lk-list'))"));
  await e.close();

  const p = await open(trip.hash, size);
  const show = async (name) => { await p.until(row(name), name); await press(p, row(name)); await settled(p); };
  await p.until(row("Plans"), "the list");
  await press(p, "document.querySelector('[aria-label=\"Download Plans\"]')");
  await p.until("saved.length === 1", "a folder saved");
  const zip = Buffer.from(await p.run("saved[0].blob.arrayBuffer().then((b) => btoa(String.fromCharCode(...new Uint8Array(b))))"), "base64").toString("latin1");
  check("a folder is saved alone, from its row", await p.run("saved[0].name") === "Plans.zip" && zip.includes("Plans/Old/b.txt") && zip.includes("Plans/a.txt") && !zip.includes("words.txt"));
  // light words on dark, dark words on light
  const reads = (what) => p.run(`(() => { const light = (c) => { const [r, g, b] = c.match(/[\\d.]+/g).map(Number); return (r + g + b) / 765; }; let e = document.querySelector(${JSON.stringify(what)}); const ink = light(getComputedStyle(e).color);
    while (/^(transparent|rgba\\(0, 0, 0, 0\\))$/.test(getComputedStyle(e).backgroundColor)) e = e.parentElement; return Math.abs(ink - light(getComputedStyle(e).backgroundColor)); })()`);
  for (const [name, what] of [["code.py", ".lk-stage .t"], ["words.txt", ".lk-stage .plain"], ["costs.csv", ".lk-stage .plain"], ["notes.md", ".lk-stage td"], ["budget.xlsx", ".lk-none b"]]) {
    await show(name);
    const got = await reads(what);
    check(`${name} can be read`, got > 0.5, got);
    if (name === "code.py") check("and what is above it", await reads(".lk-stage .count") > 0.5);
    if (name !== "budget.xlsx") await back(p);
  }
  check("what is not shown has its download in its place", await p.run(`Boolean(${down})`));
  // what is said below stands under it
  thin = 200;
  await press(p, `${down}.querySelector('button')`);
  await p.until("/^[1-9][\\d.]* .*of 2.0 MB$/.test(document.querySelector('.lk-saving').children[2].textContent)", "how much of it is here");
  check("it lies over nothing", await p.run("document.querySelector('.lk-stage').getBoundingClientRect().bottom <= document.querySelector('.lk-saving').getBoundingClientRect().top && document.querySelector('.lk-saving').getBoundingClientRect().bottom <= innerHeight && document.documentElement.scrollHeight <= innerHeight"));
  await shot(p, "outside-saving");
  await press(p, "document.querySelector('.lk-saving button')");
  thin = 0;
  await back(p);
  await show("song.webm");
  await p.until("document.querySelector('.lk-stage video')?.poster", "a film's picture, whoever shared it");
  await back(p);
  // a part that does not come, and then does
  await p.until(row("words.txt"), "the list");
  const packs = links.get(trip.id).packs;
  links.get(trip.id).packs = { 0: Buffer.alloc(packs[0].length) };
  await press(p, row("words.txt"));
  await p.until("[...document.querySelectorAll('.lk-stage c-button')].some((b) => b.textContent.trim() === 'Try again')", "a way to try again", 40);
  links.get(trip.id).packs = packs;
  await press(p, "document.querySelector('.lk-stage c-button button')");
  await p.until("document.querySelector('.lk-text')?.textContent === 'under the blue pot'", "what did not come before");
  await p.close();
}

// ---- a page

async function written() {
  const blocks = [{ type: "h1", text: "Friday" }, { type: "text", text: "x", spans: [{ text: "Take the ", marks: [] }, { text: "ferry", marks: ["bold"], color: "red" }, { text: " here", marks: [], link: "https://example.org/a" }, { text: " bad", marks: [], link: "javascript:alert(1)", highlight: "x\" onclick=" }] },
    { type: "todo", text: "Tent", checked: true }, { type: "bullet", text: "One" }, { type: "bullet", text: "In one", depth: 1 }, { type: "bullet", text: "Two" },
    { type: "toggle", text: "More" }, { type: "text", text: "inside the toggle", depth: 1 },
    { type: "table", text: "", table: { header: true, side: false, rows: [[{ text: "Day" }, { text: "Cost" }], [{ text: "Fri" }, { text: "12" }]] } },
    { type: "text", text: "left", column: 1 }, { type: "text", text: "right", column: 2 }, { type: "text", text: "<img src=x onerror=alert(1)>" },
    { type: "callout", text: "Mind the step", icon: "!", tone: "yellow" }, { type: "file", name: "map.png" }, { type: "file", name: "tickets.zip" }, { type: "divider" }, { type: "newer than this page", text: "still its words" }];
  const l = await link({ title: "Trip", kind: "pages", items: [["Trip.md", Buffer.from("# Trip\n"), null, { lines: Buffer.from(JSON.stringify(blocks)) }], ["files/map.png", items[0][1]], ["files/tickets.zip", Buffer.alloc(900)]] });
  links.set(l.id, l);
  const p = await open(l.hash, { width: 390, height: 780 });
  await p.until("document.querySelector('.lk-lines')", "the page");
  await p.run("document.querySelector('.lk-picture')?.scrollIntoView()");
  await p.until("document.querySelector('.lk-picture img')?.naturalWidth > 0", "the picture in it");
  const q = (s) => p.run(`Boolean(document.querySelector(${JSON.stringify(`.lk-lines ${s}`)}))`);
  check("words with their looks", await q("span.t-red b") && await q("h2") && await q("input:checked") && await q("ul.bullet > li li") && await q("details p") && await q("th") && await q(".callout.bg-yellow"));
  check("a link leads to a web address or nowhere", (await p.run("[...document.querySelectorAll('.lk-lines a')].map((a) => a.href).join()")) === "https://example.org/a");
  check("nothing in it is markup", !await q("p img") && (await words(p)).includes("<img src=x onerror=alert(1)>") && (await words(p)).includes("still its words"));
  check("two columns", (await p.run("document.querySelector('.lk-lines .columns').children.length")) === 2);
  check("as wide as the phone", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  check("a file to save", (await p.run("document.querySelector('button.lk-file b').textContent")) === "tickets.zip");
  await p.run("scrollTo(0, 0)");
  await shot(p, "written");
  await p.close();
}

// ---- a playlist

async function music() {
  const said = [{ title: "Low <b>Tide</b>", artist: "The Choir", album: "Harbour", ms: 185_000 }, { title: "Untitled", artist: "", album: "" }];
  const l = await link({ title: "Sunday", kind: "music", items: [["Sunday.txt", Buffer.from("The Choir - Low Tide\nUntitled\n"), { songs: 2 }, { songs: Buffer.from(JSON.stringify(said)) }]] });
  links.set(l.id, l);
  const p = await open(l.hash, { width: 390, height: 780 });
  await p.until("document.querySelectorAll('.lk-songs li').length === 2", "the songs");
  check("its songs in words, never run", (await words(p)).includes("Low <b>Tide</b>") && (await words(p)).includes("The Choir · Harbour") && (await words(p)).includes("3:05") && (await words(p)).includes("2 songs, 3 min"));
  check("as wide as the phone", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  await shot(p, "music");
  await p.close();
}

// ---- a password, which opens once

async function once() {
  const rows = [{ label: "Username", value: "ana", secret: false }, { label: "Password", value: "<b>made-up</b> 1", secret: true }, { label: "Website", value: "javascript:fetch('/ran')", secret: false }];
  const l = await link({ title: "Bank", kind: "passwords", opens: 1, items: [["Bank.txt", Buffer.from("x"), null, { rows: Buffer.from(JSON.stringify(rows)) }]] });
  links.set(l.id, { ...l, once: true });
  const [p, other] = [await open(l.hash, { width: 390, height: 780 }), await open(l.hash)];
  for (const x of [p, other]) await x.until("[...document.querySelectorAll('c-button')].some((b) => b.textContent.trim() === 'Open it')", "the button");
  check("to look at it opens nothing", links.get(l.id).who === undefined && (await words(p)).includes("This opens once") && !(await words(p)).includes("ana"));
  await shot(p, "once");
  await press(p, "document.querySelector('.lk-card c-button button')");
  await p.until("document.querySelectorAll('.lk-entry c-copyfield').length === 3", "what it holds");
  check("the password is hidden until shown", !(await words(p)).includes("made-up") && (await words(p)).includes("ana"));
  await shot(p, "once-opened");
  await p.run("[...document.querySelectorAll('.lk-entry button')].find((b) => b.textContent.trim() === 'Show').click()");
  check("and is words, as is a website", (await words(p)).includes("<b>made-up</b> 1") && await p.run("!document.querySelector('.lk-entry a, .lk-entry .val b')"));
  check("as wide as the phone", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  await press(other, "document.querySelector('.lk-card c-button button')");
  await other.until("document.querySelector('.lk-card h1')?.textContent === 'This link has ended'", "that it has ended for anyone else");
  await p.close(); await other.close();
}

// ---- a text shared from Passwords: open to anyone for as long as it is there, or so many times

async function sent() {
  const rows = [{ label: "Text", value: "<i>made-up</i> 2", secret: true }];
  const items = [["Wifi.txt", Buffer.from("x"), null, { rows: Buffer.from(JSON.stringify(rows)) }]];
  const l = await link({ title: "Wifi", kind: "passwords", items });
  links.set(l.id, l);
  for (let i = 0; i < 2; i++) {
    const p = await open(l.hash, { width: 390, height: 780 });
    await p.until("document.querySelectorAll('.lk-entry c-copyfield').length === 1", "the text, with nothing to press first");
    check("hidden until shown, and nothing says it is gone", !(await words(p)).includes("made-up") && !(await words(p)).includes("gone"), await words(p));
    await p.run("[...document.querySelectorAll('.lk-entry button')].find((b) => b.textContent.trim() === 'Show').click()");
    check("it is words, never a page", (await words(p)).includes("<i>made-up</i> 2") && await p.run("!document.querySelector('.lk-entry i:not([class])')"));
    await shot(p, "sent");
    await p.close();
  }
  const three = await link({ title: "Wifi", kind: "passwords", opens: 3, items });
  links.set(three.id, three);
  const p = await open(three.hash);
  await p.until("[...document.querySelectorAll('c-button')].some((b) => b.textContent.trim() === 'Open it')", "the button");
  check("how often it opens is said before it is", (await words(p)).includes("3 times in all") && !(await words(p)).includes("opens once"), await words(p));
  await p.close();
}

// ---- a film

async function movies() {
  const vtt = Buffer.from("WEBVTT\n\n00:00.000 --> 00:39.000\n<b>Hello</b> <script>x</script>\n"), still = { tile: items[0][1] };
  const film1 = (sound, spoilt = false) => link({ title: "Quiet Test (2024)", kind: "movies", items: [["Quiet Test (2024).webm", film, { length: 40_000, sound }, still], ["Quiet Test (2024).de.vtt", vtt, { language: "de" }, {}, spoilt]] });
  const [heard, unheard, odd] = [await film1("vorbis"), await film1("ac-3", true), await link({ title: "Odd", kind: "movies", items: [["Odd.mkv", Buffer.from("no film"), { sound: "\"><script>" }]] })];
  for (const l of [heard, unheard, odd]) links.set(l.id, l);
  const p = await open(heard.hash, { width: 390, height: 780 });
  await p.until("document.querySelector('.lk-stage video')?.readyState >= 1 && document.querySelector('.lk-stage track') && document.querySelector('video').poster", "the film, at once, with its subtitles and picture");
  check("it is called by its title", (await p.run("document.querySelector('.lk-bar .name').textContent")) === "Quiet Test (2024)" && !(await words(p)).includes("without sound"));
  await p.run("document.querySelector('video').textTracks[0].mode = 'showing'");
  await p.until("document.querySelector('video').textTracks[0].cues?.length === 1", "what is said in it");
  check("its subtitles by their language", (await p.run("document.querySelector('track').label")) === "German" && (await p.run("document.querySelector('track').srclang")) === "de");
  check("as wide as the phone", await p.run("document.documentElement.scrollWidth <= innerWidth"));
  await shot(p, "movie");
  await back(p);
  await p.until("document.querySelectorAll('.lk-open').length === 2", "the film and its subtitles, to save");
  await p.close();
  const q = await open(unheard.hash, { width: 390, height: 780 });
  await q.until("document.querySelector('.lk-silent')?.textContent.includes('without sound')", "that this browser has no such sound");
  await q.until("document.querySelector('.lk-silent').textContent.includes('The subtitles (German) could not be loaded.')", "that its subtitles did not come");
  check("the player stays beside what is said", await q.run("(() => { const v = document.querySelector('.lk-stage video').getBoundingClientRect(), s = document.querySelector('.lk-silent').getBoundingClientRect(); return v.height > 200 && s.top >= v.bottom - 1 && s.bottom <= innerHeight; })()"));
  await shot(q, "movie-silent");
  await q.close();
  const o = await open(odd.hash);
  await o.until("document.querySelector('.lk-none')", "that it cannot be played");
  check("and still saved", await o.run("[...document.querySelectorAll('c-button')].some((b) => b.textContent.trim() === 'Download')"));
  await o.close();

  // a season: its episodes in order, each with its own subtitles
  const episode = (name) => [name, film, { length: 40_000, sound: "vorbis" }];
  const season = await link({ title: "Harbour Lights, season 2", kind: "movies", items: [episode("S02E01.webm"), episode("S02E02 A.webm"), ["S02E02 A.de.vtt", vtt, { language: "de" }],
    episode("S02E02 A.B.webm"), ["S02E02 A.B.fr.vtt", vtt, { language: "fr" }], ["S02E02 A.B.fr (2).vtt", vtt, { language: "fr" }], episode("S02E10 Last.webm")] });
  links.set(season.id, season);
  const e = await open(season.hash, { width: 390, height: 780 });
  await e.until("document.querySelectorAll('.lk-open').length === 4", "the episodes, and no subtitles among them");
  check("in order, with how long they are", (await e.run("[...document.querySelectorAll('.lk-open')].map((r) => r.textContent).join()")) === "S02E010:40,S02E02 A.B0:40,S02E02 A0:40,S02E10 Last0:40", await e.run("[...document.querySelectorAll('.lk-open')].map((r) => r.textContent).join()"));
  check("and how many", (await words(e)).includes("4 episodes"));
  await shot(e, "season");
  await press(e, "document.querySelectorAll('.lk-open')[2]");
  await e.until("document.querySelector('.lk-stage video')?.readyState >= 1 && document.querySelector('.lk-stage track')", "an episode with its subtitles");
  check("and only its own", (await e.run("[...document.querySelectorAll('track')].map((t) => t.srclang).join()")) === "de");
  await press(e, "document.querySelector('[aria-label=Previous]')");
  await e.until("document.querySelector('.lk-bar .name').textContent === 'S02E02 A.B' && document.querySelectorAll('.lk-stage track').length === 2", "the one before, with both of its own");
  check("they are that one's", (await e.run("[...document.querySelectorAll('track')].map((t) => t.srclang).join()")) === "fr,fr");
  check("one of four", (await words(e)).includes("2 of 4"));
  await e.close();
}

// ---- photos

async function photos() {
  const small = { tile: items[0][1], screen: items[0][1] };
  const many = Array.from({ length: 60 }, (_, i) => [`IMG_${100 - i}.heic`, Buffer.from("no browser here opens this"), { w: 300, h: 200 }, small]);
  const album = await link({ title: "Lake", kind: "photos", items: [...many, ["dive.mp4", Buffer.alloc(9), { length: 75_000 }, {}], ["odd.png", items[0][1], null, { tile: Buffer.from("broken") }]] });
  links.set(album.id, album);
  const p = await open(album.hash, { width: 390, height: 780 });
  await p.until("document.querySelectorAll('.lk-photo img').length >= 9", "the photos");
  await p.rest();
  check("as they were taken, and how many", (await p.run("document.querySelector('.lk-photo').title")) === "IMG_100.heic" && (await words(p)).includes("62 photos"));
  check("those far below are not fetched yet", (await p.run("document.querySelectorAll('.lk-photo img').length")) < 60);
  check("a film says how long", (await p.run("document.querySelector('.lk-photo .long').textContent")) === "1:15");
  check("three beside each other on a phone", (await p.run("new Set([...document.querySelectorAll('.lk-photo')].map((c) => c.offsetLeft)).size")) === 3 && await p.run("document.documentElement.scrollWidth <= innerWidth"));
  await shot(p, "photos");
  await p.run("scrollTo(0, 1e6)");
  await p.until("document.querySelectorAll('.lk-photo')[59].querySelector('img')", "the last ones as they come near");
  check("one whose picture is broken is still there", await p.run("Boolean(document.querySelectorAll('.lk-photo')[61].querySelector('.icon'))"));
  await press(p, "document.querySelector('.lk-photo')");
  await p.until("document.querySelector('.lk-stage img')?.naturalWidth === 300", "its larger picture, where the browser cannot open the file");
  const swipe = (x) => p.run(`(() => { const s = document.querySelector(".lk-stage"), t = (clientX) => [new Touch({ identifier: 1, target: s, clientX, clientY: 300 })];
    s.dispatchEvent(new TouchEvent("touchstart", { touches: t(200) })); s.dispatchEvent(new TouchEvent("touchend", { changedTouches: t(200 + ${x}) })); return document.querySelector(".lk-bar .name").textContent; })()`);
  check("a swipe goes on, and back", (await swipe(-120)) === "IMG_99.heic" && (await swipe(-20)) === "IMG_99.heic" && (await swipe(120)) === "IMG_100.heic");
  await p.close();
}

// ---- films as a link gives them, their place taken out (film.rs): each is
// played beside the film it was made of, and shows and sounds the same. What
// this browser has no decoder for is said, and saved all the same

async function cleaned() {
  const dir = process.env.FILMS ?? join(core, "../photos/core/tests/films");
  // what a browser makes of a film: its size, its length, a picture of its middle, and whether it is heard
  const SEEN = `(async () => {
    const v = document.querySelector(".lk-stage video");
    v.muted = true;
    v.currentTime = 1.5;
    await new Promise((done) => v.addEventListener("seeked", done, { once: true }));
    const c = document.createElement("canvas"); c.width = v.videoWidth; c.height = v.videoHeight;
    const x = c.getContext("2d"); x.drawImage(v, 0, 0);
    const px = x.getImageData(0, 0, c.width, c.height).data, hash = await crypto.subtle.digest("SHA-256", px);
    await v.play();
    for (let i = 0; i < 100 && v.currentTime < 2; i++) await new Promise((r) => setTimeout(r, 50));
    const on = v.currentTime >= 2, sound = v.webkitAudioDecodedByteCount > 0;
    v.pause();
    return JSON.stringify({ w: v.videoWidth, h: v.videoHeight, length: Math.round(v.duration * 10), on, sound, error: v.error?.message ?? null, shades: new Set(px).size > 50, picture: Array.from(new Uint8Array(hash)).join() });
  })()`;
  for (const [name, [w, h]] of [["plain.mp4", [160, 90]], ["turned.mov", [90, 160]], ["pieces.mp4", [160, 90]], ["vp9.mp4", [160, 90]], ["vp9.webm", [160, 90]]]) {
    const saw = [];
    for (const from of [name, `${name}.cut`]) {
      const one = await link({ title: name, kind: "photos", items: [[name, await readFile(join(dir, from)), { w, h, length: 3000 }, {}]] });
      links.set(one.id, one);
      const p = await open(one.hash, { width: 390, height: 780 });
      await p.until("document.querySelector('.lk-stage video')?.readyState >= 2", `${from} can be played`);
      saw.push(JSON.parse(await p.run(SEEN)));
      if (from !== name) {
        const box = JSON.parse(await p.run("JSON.stringify(document.querySelector('.lk-stage video').getBoundingClientRect())"));
        check(`${name} is in the window`, box.left >= 0 && box.right <= 390 && box.bottom <= 780, box);
        await shot(p, `cleaned-${name}`);
      }
      await p.close();
    }
    const [was, cut] = saw;
    check(`${name}, cleaned, is played with its picture and its sound`, cut.on && cut.sound && cut.shades && !cut.error && cut.w === w && cut.h === h, cut);
    check(`${name}, cleaned, is what it was`, JSON.stringify(was) === JSON.stringify(cut), saw);
  }
  const hevc = await readFile(join(dir, "hevc.mov.cut")), one = await link({ title: "hevc.mov", kind: "photos", items: [["hevc.mov", hevc, { w: 160, h: 90, length: 3000 }, {}]] });
  links.set(one.id, one);
  const p = await open(one.hash, { width: 390, height: 780 });
  if (await p.run(`document.createElement("video").canPlayType('video/mp4; codecs="hvc1.1.6.L93.B0"')`)) {
    await p.until("document.querySelector('.lk-stage video')?.readyState >= 2", "HEVC, where the browser has it");
    const saw = JSON.parse(await p.run(SEEN));
    check("HEVC, cleaned, is played", saw.on && saw.sound && saw.shades && saw.w === 160, saw);
  } else {
    await p.until("document.querySelector('.lk-none')?.textContent.includes(\"This browser can't play it\") || document.querySelector('.lk-none')?.textContent.includes(\"This browser can't show it\")", "that there is no HEVC here");
    await press(p, "document.querySelector('.lk-none c-button')");
    await p.until("saved.length === 1", "it is saved all the same");
    check("HEVC is saved whole", await bytesOf(p) === await sha(hevc));
  }
  await p.close();
}

// ---- an album of 1,000 photos on a phone with a poor line: what is seen is
// what is fetched, the last is as near as the first, and all of it is saved

async function thousand() {
  const tile = items[0][1], n = 1000;
  const album = await link({ title: "Summer", kind: "photos", items: Array.from({ length: n }, (_, i) => [`IMG_${1000 + i}.jpg`, png(30, 20), { w: 30, h: 20 }, { tile }]) });
  links.set(album.id, album);
  slow = 300;
  const from = asked.length, p = await open(album.hash, { width: 390, height: 780 });
  const pieces = () => asked.slice(from).filter((a) => /packs\/[0-9a-f]+\/\d/.test(a.url)).length;
  await p.until("document.querySelectorAll('.lk-photo img').length >= 9", "the first photos");
  await p.rest();
  check("a thousand are there", (await p.run("document.querySelectorAll('.lk-photo').length")) === n && /1,?000 photos/.test(await words(p)));
  check("only those near are fetched", (await p.run("document.querySelectorAll('.lk-photo img').length")) < 100 && pieces() < 100, pieces());
  await p.run("scrollTo(0, 1e7)");
  await p.until("document.querySelectorAll('.lk-photo')[999].querySelector('img')", "the last one");
  check("those passed by are not fetched", pieces() < 250, pieces());
  await press(p, "document.querySelectorAll('.lk-photo')[999]");
  await p.until("document.querySelector('.lk-bar .name')?.textContent === 'IMG_1999.jpg' && document.querySelector('.lk-stage img')?.naturalWidth > 0", "it opens");
  await p.close();
  slow = 0;
  const q = await open(album.hash, { width: 390, height: 780 });
  await q.until("document.querySelectorAll('.lk-photo').length === 1000", "the album");
  await press(q, "[...document.querySelectorAll('c-button button, c-button')].find((b) => b.textContent.trim().startsWith('Download'))");
  await q.until("saved.length === 1", "all of it saved");
  const end = await q.run("saved[0].blob.slice(-22).arrayBuffer().then((b) => { const v = new DataView(b); return [v.getUint32(0, true), v.getUint16(10, true)]; })");
  check("one zip with every photo", end[0] === 0x06054b50 && end[1] === n, end);
  await q.close();
}

// ---- how soon: what is seen first waits for nothing that it does not need

async function soon() {
  const text = await link({ title: "Note", items: [["note.txt", Buffer.from("under the blue pot")]] }), tile = items[0][1];
  const album = await link({ title: "Lake", kind: "photos", items: Array.from({ length: 40 }, (_, i) => [`IMG_${i}.jpg`, png(30, 20), { w: 30, h: 20 }, { tile }]) });
  const single = await link({ title: "Bank", kind: "passwords", opens: 1, items: [["Bank.txt", Buffer.from("x")]] });
  for (const l of [text, album]) links.set(l.id, l);
  links.set(single.id, { ...single, once: true });
  const of = (l, from) => asked.slice(from).map((a) => a.url).filter((u) => u.includes(l.id)).map((u) => u.split("/").pop().replace(/\?.*/, ""));
  const till = async (what, ok) => { for (let i = 0; i < 200; i++) { if (ok()) return true; await new Promise((r) => setTimeout(r, 50)); } check(what, false); return false; };
  // with the page's own script still on its way, the list and the content are asked for
  let go;
  const late = (file) => { hold = { file, until: new Promise((r) => { go = r; }) }; };
  late("site/page.js");
  let at = asked.length;
  const opening = open(text.hash);
  if (await till("the content is asked for before the page's script is here", () => of(text, at).length >= 2)) held++;
  check("no letters before it", !asked.slice(at).some((a) => a.url.includes("/fonts/")));
  go();
  const p = await opening;
  await settled(p);
  check("and each once", of(text, at).join() === "list,0", of(text, at));
  await p.until("[...document.fonts].some((f) => f.family.includes('Public Sans') && f.status === 'loaded')", "the letters after it");
  await p.close();
  // a list longer than a step of its length is one question
  at = asked.length;
  const a = await open(album.hash, { width: 390, height: 780 });
  await a.until("document.querySelectorAll('.lk-photo img').length > 1", "the photos");
  check("a long list is one question", links.get(album.id).list.length > 8192 && of(album, at).filter((x) => x === "list").length === 1, of(album, at));
  await a.close();
  // what opens once is not opened ahead
  late("site/page.js");
  at = asked.length;
  const opens = open(single.hash);
  await till("its list", () => of(single, at).length >= 1);
  await new Promise((r) => setTimeout(r, 500));
  go();
  const o = await opens;
  await o.until("[...document.querySelectorAll('c-button')].some((b) => b.textContent.trim() === 'Open it')", "the button");
  check("what opens once is opened by its button only", of(single, at).join() === "list", of(single, at));
  await o.close();
  hold = null;
  // a script that did not come is asked for again when it is needed
  fails = "site/save.js";
  const s = await open(text.hash);
  await settled(s);
  await s.until("[...document.styleSheets].some((x) => x.href?.endsWith('letters.css'))", "what comes after");
  await press(s, "document.querySelector('.lk-bar .lk-wide button')");
  await s.until("saved.length === 1", "it is saved all the same");
  check("the script had failed once", fails === null);
  await s.close();
}

// ---- by hand, on a phone with a poor line: what was found there

async function phone() {
  const html = await readFile(join(files, "index.html"), "utf8"), wants = new Set(), seen = new Set(["site/page.js"]);
  for (const f of seen) for (const [, to] of (await readFile(join(files, f), "utf8")).matchAll(/\b(?:import|from) *"(\.[^"]+)"/g)) { const n = join(f, "..", to); seen.add(n); wants.add(n); }
  const ahead = [...html.matchAll(/(?:modulepreload" href|module" async src)="\/_\/([^"]+)"/g)].map((m) => m[1]);
  check("every script is asked for at once, not one after another", ahead.sort().join() === [...wants].sort().join(), { ahead, wants: [...wants].sort() });
  check("something moves before any script is here", /<main id="view">.*c-spin/.test(html));
  const before = html.slice(0, html.indexOf("<main")), styles = [...before.matchAll(/rel="stylesheet" href="\/_\/([^"]+)"/g)].map((m) => m[1]);
  check("it waits for one small style", styles.join() === "site/first.css" && (await readFile(join(files, styles[0]))).length < 1500, styles);
  check("what is sent packed is the same", (await Promise.all(["kit/kit.css", "site/page.js"].map(async (f) => gunzipSync(await readFile(join(files, `${f}.gz`))).equals(await readFile(join(files, f)))))).every(Boolean));

  const tile = items[0][1], many = Array.from({ length: 60 }, (_, i) => [`IMG_${100 + i}.jpg`, png(300, 200), { w: 300, h: 200 }, { tile, screen: cat(png(600, 400)) }]);
  const album = await link({ title: "Lake", kind: "photos", items: many });
  const one = await link({ title: "Lake", kind: "photos", items: [["IMG_100.jpg", png(300, 200), { w: 3000, h: 2000 }, { tile, screen: cat(png(600, 400), Buffer.alloc(900_000)) }]] });
  const films = await link({ title: "Quiet Test (2024)", kind: "movies", items: [["Quiet Test (2024).webm", film, { length: 40_000, sound: "vorbis" }, { tile }]] });
  const files1 = await link({ title: "Trip", items: [["Plans/Rental agreement signed 2027-03-14 final version (2).txt", Buffer.from("a")], ["b.txt", Buffer.from("b")], ["c.txt", Buffer.from("c")], ["large.jpg", cat(png(300, 200), Buffer.alloc(3_000_000))]] });
  for (const l of [album, one, films, files1]) links.set(l.id, l);
  const packs = (from) => asked.slice(from).filter((a) => /packs\/[0-9a-f]+\/\d/.test(a.url)).map((a) => Number(/to=(\d+)/.exec(a.url)[1]) - Number(/from=(\d+)/.exec(a.url)[1]));

  // the browser's own Back, and where the album was
  const p = await open(album.hash, { width: 390, height: 780 });
  await p.until("document.querySelectorAll('.lk-photo').length === 60", "the album");
  await p.run("scrollTo(0, 700)");
  await press(p, "document.querySelectorAll('.lk-photo')[20]");
  await p.until("document.querySelector('.lk-stage img')?.naturalWidth === 600", "the photo");
  const bar = JSON.parse(await p.run("JSON.stringify([...document.querySelectorAll('.lk-bar .name')].map((e) => [e.scrollWidth <= e.clientWidth, e.textContent]))"));
  check("a photo's name fits beside its buttons", bar[0][0] && bar[0][1] === "IMG_120.jpg", bar);
  check("and it is saved from there", await p.run("[...document.querySelectorAll('.lk-bar [aria-label=Download], .lk-bar c-button')].some((e) => e.getBoundingClientRect().width > 0)"));
  await press(p, "document.querySelector('[aria-label=Next]')");
  await p.until("document.querySelector('.lk-bar .name').textContent === 'IMG_121.jpg'", "the next one");
  await p.run("history.back()");
  await p.until("document.querySelectorAll('.lk-photo').length === 60", "the album, by the browser's Back");
  check("it is where it was left", Math.abs(await p.run("scrollY") - 700) < 2, await p.run("scrollY"));
  await p.run("history.forward()");
  await p.until("document.querySelector('.lk-bar .name')?.textContent === 'IMG_121.jpg'", "the photo again");
  await p.close();

  const f = await open(files1.hash, { width: 390, height: 780 });
  await f.until(row("Plans"), "the list");
  await press(f, row("Plans"));
  check("a long name has two lines", await f.run("(() => { const b = document.querySelector('.lk-open b'), r = b.getBoundingClientRect(); return r.height > 30 && document.documentElement.scrollWidth <= innerWidth; })()"));
  await press(f, "document.querySelector('.lk-open')");
  await settled(f);
  await f.run("history.back()");
  await f.until("document.querySelector('.lk-path')", "the folder");
  await f.run("history.back()");
  await f.until(row("Plans"), "the first list");

  // a poor line: every answer comes late
  slow = 700;
  thin = 60;
  await press(f, row("large.jpg"));
  await f.until("/^[\\d.]+ .*of 3.1 MB$/.test(document.querySelector('.lk-far')?.textContent ?? '')", "how much of a large file is here");
  thin = 0;
  await settled(f);
  await f.close();
  thin = 60;
  const q = await open(one.hash, { width: 390, height: 780 });
  await q.until("document.querySelector('.lk-stage img')?.naturalWidth % 600 > 0", "the small picture first");
  const small = await q.run("JSON.stringify(document.querySelector('.lk-stage img').getBoundingClientRect())"), { width, height, bottom } = JSON.parse(small);
  check("all of it on the page, in its own shape", width === 390 && Math.abs(height - 260) < 1 && bottom < 780, small);
  await q.until("document.querySelector('.lk-stage img')?.naturalWidth === 600", "then the large one");
  check("in the same place", small === await q.run("JSON.stringify(document.querySelector('.lk-stage img').getBoundingClientRect())"), small);
  await q.close();
  thin = 0;
  const at = asked.length, m = await open(films.hash, { width: 390, height: 780 });
  await m.until("document.querySelector('.lk-stage video')?.poster", "the film's picture");
  slow = 0;
  await m.until("document.querySelector('.lk-stage video').readyState >= 1", "the film");
  const got = packs(at), when = asked.slice(at).filter((a) => /packs\/[0-9a-f]+\/\d/.test(a.url)).map((a) => a.when);
  check("the film waits for its picture", got[0] === tile.length + 16 && when[1] - when[0] >= 690, { got, when });
  check("a film begins with a little of it", got[1] === 256 * 1024 + 16, got);
  check("it is called what it is called", (await m.run("document.querySelector('.lk-bar .name').textContent")) === "Quiet Test (2024)");
  await m.close();
}

for (const f of [vectors, soon, phone, outside, adds, photos, cleaned, thousand, movies, music, written, once, sent, seen, plays, saves, hostile, password, ends, comes].filter((f) => !process.env.ONLY || process.env.ONLY === f.name)) {
  try { await f(); } catch (e) { bad.push(`${f.name}: ${e.stack ?? e}`); }
}

check("it has every style of the kit that fits it", !undressed.size, [...undressed]);
// what the box was told, all along
const told = asked.map((a) => `${a.method} ${a.url} ${a.headers}`).join("\n");
check("a shared script asked for nothing", !told.includes("/ran"));
check("only the page's files and sealed parts are asked for", asked.every((a) => (a.method === "GET" && /^\/($|_\/|v1\/packs\/|favicon\.ico$)/.test(a.url)) || (a.method === "PUT" && /^\/v1\/added\/[0-9a-f]{64}\/[0-9a-f]{64}\?at=\d+&of=\d+$/.test(a.url))), asked.filter((a) => !/^\/($|_\/|v1\/packs\/)/.test(a.url)).map((a) => a.url));
for (const l of [all, one, secret]) check("the key is sent to nobody", ![l.hash, hex(l.secret), Buffer.from(l.secret).toString("base64")].some((s) => told.includes(s)));
check("nor a name", !/beach|film\.webm|Dinner|Oma/.test(told.replaceAll(/\/_\/kit\/\S+/g, "")));
const own = (await readdir(files, { recursive: true, withFileTypes: true })).filter((f) => f.isFile() && /\.(js|css|html)$/.test(f.name));
for (const f of own) {
  const at = join(f.parentPath, f.name), s = await readFile(at, "utf8");
  check(`${f.name} names no other site`, !/https?:\/\//.test(s));
}
check("the page's rules allow nothing else", !/https?:|\*|unsafe|data: ;/.test(rules) && rules.startsWith("default-src 'none'; script-src 'self';"), rules);

await b.close();
door.close();
if (bad.length) { console.error(`${bad.length} wrong, ${held} right:\n${bad.join("\n")}`); process.exit(1); }
console.log(`the page a link opens: ${held} things right`);
