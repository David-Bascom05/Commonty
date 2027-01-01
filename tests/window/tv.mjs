// The app on a TV in a real window (docs/design/tv.md): let in, gone through
// and played by a remote's keys alone, at a TV's own size. What has the focus
// is always marked and on the glass, nothing asks for a pointer or typing, and
// once the TV is removed nothing of the person's is left on it.
//   node tv.mjs <app/web> <chromium> <film.mp4, 400 s long> [folder for pictures]
// The TV's own page with made-up answers; nothing is asked of any network.
import { createServer } from "node:http";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import { extname, join, normalize } from "node:path";
import { browser, page } from "./corner.mjs";

const [web, chromium, film, pictures] = process.argv.slice(2);
const TYPES = { ".html": "text/html", ".js": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2" };
const bytes = await readFile(film);
const failed = [], ranges = [], places = [], wholes = [];
let held = 0;
const hold = (ok, what) => { if (ok) held++; else { failed.push(what); console.error(`NOT SO: ${what}`); } };

// the page's files, a poster for each picture, and the film by ranges
const poster = (n) => `<svg xmlns="http://www.w3.org/2000/svg" width="200" height="300"><rect width="200" height="300" fill="hsl(${n * 47 % 360} 45% 35%)"/></svg>`;
const server = createServer(async (req, res) => {
  const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^\/+/, "");
  if (path.startsWith("photo/p/")) {
    const n = path.slice(8);
    if (n === "none") { res.writeHead(404); res.end(); return; }
    res.writeHead(200, { "content-type": "image/svg+xml" }); res.end(poster(n.length * 7 + n.charCodeAt(n.length - 1))); return;
  }
  if (path.startsWith("photo/s/")) { wholes.push(path.slice(8)); res.writeHead(200, { "content-type": "image/svg+xml" }); res.end(poster(path.charCodeAt(path.length - 1))); return; }
  if (path.startsWith("photo/v/")) {
    const [, a, b] = /bytes=(\d+)-(\d+)/.exec(req.headers.range ?? "") ?? [0, 0, bytes.length];
    const part = bytes.subarray(Number(a), Number(b) + 1);
    ranges.push(path.slice(8)); places.push(Number(a));
    if (path.endsWith("broken")) { res.writeHead(416); res.end(); return; }
    res.writeHead(206, { "content-range": `bytes ${a}-${Number(a) + part.length - 1}/${bytes.length}`, "content-type": "video/mp4" }); res.end(part); return;
  }
  try {
    const file = await readFile(join(web, path));
    res.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream", "content-security-policy": "default-src 'self'; img-src 'self' data:; media-src blob:; object-src 'none'" }); res.end(file);
  } catch { res.writeHead(404); res.end(); }
});
await new Promise((done) => server.listen(0, "127.0.0.1", done));
const url = `http://127.0.0.1:${server.address().port}/tv.html`;

// the app behind the page: what it shows is window.__shows, set from here
const APP = `(() => {
  const file = (id, more) => ({ id, name: "", overview: "", season: null, episode: null, still: null, ms: 400000, container: "mp4", subtitles: [], place: null, ...more });
  const films = Array.from({ length: 17 }, (_, i) => ({ id: "f" + i, kind: "film", name: "Film " + String.fromCharCode(65 + i), year: 1990 + i, added: 100 + i, overview: "What film " + i + " is about, in a sentence or two that says who does what and why it matters to them in the end.", poster: i === 3 ? "none" : "poster" + i, backdrop: "back" + i, files: [file("v" + i)] }));
  films[0].files[0].subtitles = [["eng", "sub-en"], ["ger", "sub-de"]];
  films[1].files[0].container = "mkv";
  films[2].files[0].id = "broken";
  films[4].files[0].place = { at: 65, of: 400, when: 5, done: false, started: true };
  const show = { id: "s1", kind: "show", name: "A Series With a Rather Long Name That Goes Past One Line of the Screen", year: 2020, added: 1, overview: "Its story.", poster: "s", backdrop: "sb",
    files: [1, 2].flatMap((s) => [1, 2, 3, 4, 5, 6].map((e) => file("e" + s + e, { season: s, episode: e, name: "The One With the Number " + e, still: "still" + e, place: s === 1 && e < 3 ? { at: 399, of: 400, when: 9, done: true, started: false } : null }))) };
  window.__titles = [...films, show];
  const photo = (id, more) => ({ id, taken: 1718400000 + 86400 * id.charCodeAt(1), offset: 120, tile: "t" + id, ms: null, ...more });
  const some = (a, n) => Array.from({ length: n }, (_, i) => photo("p" + String.fromCharCode(65 + i) + a));
  const albums = Array.from({ length: 6 }, (_, i) => ({ id: "a" + i, name: ["Lake", "Grandma's ninetieth birthday with everyone there", "Winter", "Garden", "Walks", "Old"][i], photos: some(i, 14 + i) }));
  albums[0].photos[2] = photo("vC0", { ms: 400000 });
  albums[0].photos[3] = photo("broken", { ms: 3000, tile: null });
  albums.push({ id: "a9", name: "Nothing in it", photos: [] });
  window.__albums = [];
  window.__unread = true;
  window.__all = albums;
  window.__asked = [];
  const code = { state: "code", code: "ABCD-EFGH-JKLM-NPQR", qr: Array.from({ length: 29 }, (_, y) => Array.from({ length: 29 }, (_, x) => ((x * y + x) % 3 ? "1" : "0")).join("")), name: "", check: "", said: "", number: null };
  window.__say = (s) => { window.__shows = { ...code, ...s }; };
  window.__say({});
  window.__tries = 0;
  // half an hour goes by when window.__on says so, and is looked at often
  const now = Date.now.bind(Date), every = window.setInterval.bind(window);
  Date.now = () => now() + (window.__on ?? 0);
  window.setInterval = (f, ms) => every(f, ms === 15000 ? 100 : ms);
  window.__wrong = [];
  window.addEventListener("error", (e) => window.__wrong.push(String(e.message)));
  window.addEventListener("unhandledrejection", (e) => window.__wrong.push(String(e.reason)));
  document.addEventListener("securitypolicyviolation", (e) => window.__wrong.push("policy: " + e.blockedURI));
  window.__TAURI__ = { core: { convertFileSrc: () => "/photo/", invoke: async (name, { action }) => {
    window.__asked.push(name + " " + action.do);
    if (action.do === "shows") return window.__shows;
    if (action.do === "films") return { titles: window.__titles };
    if (action.do === "albums" && window.__unread) throw "not read";
    if (action.do === "albums") return { albums: window.__albums };
    if (action.do === "subtitles") return { vtt: "WEBVTT\\n\\n00:00.000 --> 06:40.000\\nHallo, " + action.item + "\\n" };
    if (action.do === "step") return { ms: 2000 };
    if (action.do === "lock") { (window.__locks ??= []).push(action); if (window.__pin) window.__say({ state: "locked", wait: 0 }); }
    if (action.do === "unlock") {
      if (action.pin === window.__pin) { window.__say({ state: "in", name: "ann", number: 4 }); return { ok: true }; }
      if (++window.__tries >= 2) window.__say({ state: "locked", wait: 61 });
      return { ok: false };
    }
    if (action.do === "place") (window.__places ??= []).push([action.file, action.at]);
    return { ok: true };
  } } };
})();`;

// what is wrong with the page as it stands: the focus marked and whole on the
// glass, no field to type in, no words cut by the edge a TV may not show
const WRONG = `(() => {
  const out = [], now = document.activeElement, all = [...document.querySelectorAll("button")].filter((b) => b.getClientRects().length && !b.closest("[inert]"));
  if (document.querySelector("input, textarea, select")) out.push("something to type in");
  if (all.length) {
    if (!now || now === document.body) out.push("nothing has the focus");
    else {
      const r = now.getBoundingClientRect(), s = getComputedStyle(now);
      if (r.left < 40 || r.right > innerWidth - 40 || r.top < 20 || r.bottom > innerHeight - 10) out.push("the focus is off the glass: " + [r.left, r.top, r.right, r.bottom].map(Math.round));
      if (s.outlineStyle === "none" || parseFloat(s.outlineWidth) < 3) out.push("the focus is not marked");
      const at = document.elementFromPoint((r.left + r.right) / 2, (r.top + r.bottom) / 2);
      if (!now.contains(at)) out.push("the focus is under something");
    }
  }
  if (document.documentElement.scrollWidth > innerWidth || document.documentElement.scrollHeight > innerHeight) out.push("the page is larger than the glass");
  for (const e of document.querySelectorAll("h1, h2, p, code")) {
    if (!e.checkVisibility({ visibilityProperty: true }) || e.closest(".tv-lines, .tv-row, .tv-title")) continue;
    const g = document.createRange(); g.selectNodeContents(e);
    for (const r of g.getClientRects()) if (r.width && !e.matches(".tv-text, h1") && (r.left < 40 || r.right > innerWidth - 40 || r.top < 20 || r.bottom > innerHeight - 20)) { out.push("off the glass: " + e.textContent.slice(0, 40)); break; }
  }
  return [...out, ...window.__wrong];
})()`;

const KEYS = { up: ["ArrowUp", 38], down: ["ArrowDown", 40], left: ["ArrowLeft", 37], right: ["ArrowRight", 39], ok: ["Enter", 13, "\r"] };
const b = await browser(chromium);
if (pictures) await mkdir(pictures, { recursive: true });
for (const [width, height] of [[960, 540], [1280, 720]]) {
  const p = await page(b, { width, height, script: APP });
  const at = `${width}x${height}`;
  const press = async (...keys) => { for (const k of keys) await p.key(...KEYS[k]); };
  const back = () => p.run("window.__back()");
  const good = async (name) => {
    const wrong = await p.run(WRONG);
    hold(!wrong.length, `${at}, ${name}: ${wrong.join("; ")}`);
    if (pictures) { await new Promise((r) => setTimeout(r, 350)); await writeFile(join(pictures, `${at}-${name}.png`), await p.shot()); }
  };
  const has = (what, sel, text) => p.until(`[...document.querySelectorAll(${JSON.stringify(sel)})].some((e) => e.checkVisibility({ visibilityProperty: true }) && e.textContent.includes(${JSON.stringify(text)}))`, `${at}, ${what}: ${text}`);
  const focus = () => p.run("document.activeElement.getAttribute('aria-label') ?? document.activeElement.textContent");
  const time = () => p.run("document.querySelector('.tv-video').currentTime");

  // ---- let in
  await p.open(url);
  await has("the code", "code", "ABCD-EFGH-JKLM-NPQR");
  await good("code");
  hold((await back()) === false, `${at}: Back on the first screen is the TV's`);
  await p.run("window.__say({ code: '', qr: [] })");
  await has("no network", "h1", "Waiting for a connection");
  await good("offline");
  await p.run("window.__say({ state: 'check', name: 'ann', check: '041 296' })");
  await has("the digits", "code", "041 296");
  await good("digits");
  await p.run("window.__say({ said: 'This TV was not let in. Try again with this new code.' })");
  await has("told no", "p", "was not let in");
  await good("told-no");
  await p.run("window.__say({ state: 'in', name: 'ann' })");
  await has("on their way", "h1", "Getting your films");
  await good("on-their-way");

  // ---- the films, by the arrows
  await p.run("window.__say({ state: 'in', name: 'ann', number: 3 })");
  await has("the films", "h2", "Continue watching");
  // (the albums did not read: the films are there all the same)
  hold(await p.run("window.__unread && window.__asked.includes('tv albums')"), `${at}: the films show though the albums do not read`);
  await p.run("window.__unread = false");
  hold((await focus()) === "Film E", `${at}: the film part-way seen is first, not ${await focus()}`);
  await good("films");
  await press("up", "left");
  hold((await focus()) === "Film E", `${at}: at the edge the focus stays`);
  const met = [];
  for (let i = 0; i < 12; i++) { await press("down"); met.push(await focus()); await good(`down-${i}`); }
  hold(met.at(-1).startsWith("A Series"), `${at}: down goes through every line to the last: ${met}`);
  for (let i = 0; i < 12; i++) await press("up");
  hold((await focus()) === "Film E", `${at}: and back up`);
  await press("down");
  for (let i = 0; i < 9; i++) await press("right");
  hold((await focus()) === "Film K", `${at}: right to the end of a line, not past it (${await focus()})`);
  await good("end-of-line");
  // a newer list: the focus stays on its film
  await p.run("window.__titles = window.__titles.filter((t) => t.id !== 'f9'), window.__say({ state: 'in', name: 'ann', number: 4 })");
  await p.until("!document.querySelector('[aria-label=\"Film J\"]')", `${at}: a newer list is drawn`);
  hold((await focus()) === "Film K", `${at}: the focus outlives a newer list (${await focus()})`);

  // ---- a series: the next episode, and the seasons
  for (let i = 0; i < 12; i++) await press("down");
  await press("ok");
  await has("the next episode", ".tv-acts button", "Play S1 E3");
  await good("series");
  await press("down", "right", "right", "right", "right", "right");
  hold((await focus()).startsWith("E6"), `${at}: along a season (${await focus()})`);
  await good("episode");
  await press("down");
  await good("season-2");
  hold((await p.run("document.activeElement.closest('.tv-line').textContent")).startsWith("Season 2"), `${at}: down to the next season`);
  hold((await back()) === true && (await focus()).startsWith("A Series"), `${at}: Back goes to the films, on the same title`);

  // ---- a film: played, paused, moved in, with subtitles
  await p.run("document.querySelector('[data-key=\"Films/f0\"]').focus()");
  await press("ok");
  await has("Play", ".tv-acts button", "Play");
  await good("film");
  await press("ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 0.3", `${at}: the film plays`);
  await good("playing");
  await press("ok");
  await p.until("document.querySelector('.tv-video').paused", `${at}: OK pauses`);
  const stood = await time();
  await press("right", "right", "right");
  await p.until(`Math.abs(document.querySelector('.tv-video').currentTime - ${stood + 30}) < 1`, `${at}: three presses go 30 s on`);
  await press("left");
  await p.until(`Math.abs(document.querySelector('.tv-video').currentTime - ${stood + 20}) < 1`, `${at}: one goes 10 s back`);
  await p.until("document.querySelector('.tv-video').readyState >= 2", `${at}: a picture there`);
  await press("down");
  await good("subtitles-menu");
  hold((await focus()) === "Off", `${at}: the subtitles' menu starts at what is chosen`);
  await press("down", "down", "ok");
  await has("subtitles", ".tv-cue", "Hallo, sub-de");
  await good("subtitles");
  await press("down");
  hold((await back()) === true && (await p.run("Boolean(document.querySelector('.tv-player') && !document.querySelector('.tv-menu'))")), `${at}: Back closes the menu, not the film`);
  await press("ok");
  await p.until("document.querySelector('.tv-player.idle')", `${at}: the bar goes while it plays`);
  await good("bar-gone");
  for (let i = 0; i < 6; i++) await press("right");
  await p.until("document.querySelector('.tv-video').currentTime > 75", `${at}: past a minute`);
  await back();
  await has("where it was stopped", ".tv-acts button", "Resume at 1:");
  await good("resume");
  hold(await p.run("window.__places.at(-1)[1] > 74"), `${at}: closed, its place is told`);
  hold((await focus()).startsWith("Resume"), `${at}: after the film the focus is on Resume`);
  await press("ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 70", `${at}: it resumes there`);
  await has("the same subtitles", ".tv-cue", "Hallo, sub-de");
  await press("ok");
  await p.until("document.querySelector('.tv-video').paused", `${at}: paused`);
  // paused: where it stands is told at once, for the TV may be switched off
  // (the engine can stand at 0:00 for a moment first, until the player puts it back)
  await p.until("(() => { const v = document.querySelector('.tv-video'); return !v.seeking && v.currentTime > 70; })()", `${at}: paused, it stands where it was`);
  const told = await p.run("[window.__places.at(-1), Math.floor(document.querySelector('.tv-video').currentTime)].flat()");
  hold(told[0] === "v0" && Math.abs(told[1] - told[2]) <= 1, `${at}: a paused film's place is told: ${told}`);
  await press("right");
  await p.until(`window.__places.at(-1)[1] > ${told[2] + 8} && document.querySelector('.tv-video').currentTime > ${told[2] + 8}`, `${at}: and where it is moved to while paused`);
  await press("ok");
  // paused while it is still on its way to where it was stopped, the engine
  // may land at 0:00: it is brought there again
  await back();
  await has("closed", ".tv-acts button", "Resume at 1:");
  await p.run(`(() => { const t = Object.getOwnPropertyDescriptor(HTMLMediaElement.prototype, "currentTime"); let once = true;
    document.addEventListener("seeking", (e) => { if (once) { once = false; window.__dropped = true; t.set.call(e.target, 0); } }, { capture: true, once: true }); })()`);
  await press("ok");
  await p.until("window.__dropped && document.querySelector('.tv-video')?.currentTime > 70 && !document.querySelector('.tv-video').seeking", `${at}: it still resumes there`);
  // to its end: seen, so nothing to resume
  await p.run("document.querySelector('.tv-video').currentTime = 398");
  await p.until("!document.querySelector('.tv-player')", `${at}: a film that ended closes`);
  await has("seen", ".tv-acts button", "Play");
  hold(!(await p.run("document.querySelector('.tv-acts').textContent")).includes("Resume"), `${at}: a film seen to its end does not resume`);
  hold(await p.run("window.__places.at(-1)[1] > 398"), `${at}: that it was seen is told`);
  await back();

  // ---- a film this TV cannot play says so, and Back is there
  for (const id of ["f1", "f2"]) {
    await p.run(`document.querySelector('[data-key="Films/${id}"]').focus()`);
    await press("ok", "ok");
    await has("cannot play", ".tv-controls p", "cast it to this TV");
    await good(`cannot-play-${id}`);
    await press("ok");
    await p.until("!document.querySelector('.tv-player')", `${at}: its Back closes it`);
    await back();
  }

  // ---- a PIN: asked for once the TV was left, in the middle of a film too
  await p.run("document.querySelector('[data-key=\"Films/f0\"]').focus()");
  await press("ok", "ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 0.1", `${at}: plays before it is left`);
  await p.run("document.querySelector('.tv-video').currentTime = 90");
  await p.until("!document.querySelector('.tv-video').seeking && document.querySelector('.tv-video').currentTime > 89", `${at}: 90 s in`);
  await p.run("window.__pin = '204816', Object.defineProperty(document, 'hidden', { value: true, configurable: true }), document.dispatchEvent(new Event('visibilitychange'))");
  await has("the PIN", "h1", "This TV's PIN");
  await p.run("delete document.hidden");
  const lock = await p.run("window.__locks.at(-1)");
  hold(lock.file === "v0" && lock.at >= 89, `${at}: where the film was goes with the lock: ${JSON.stringify(lock)}`);
  hold(!/Film|Series|ann/.test(await p.run("document.body.innerText")) && !(await p.run("Boolean(document.querySelector('video, img'))")), `${at}: nothing of the films behind the PIN`);
  hold((await back()) === false, `${at}: Back leaves the PIN to the TV`);
  await good("pin");
  // by the arrows: the pad's keys in their places
  const pad = { 1: [0, 0], 2: [0, 1], 3: [0, 2], 4: [1, 0], 5: [1, 1], 6: [1, 2], 7: [2, 0], 8: [2, 1], 9: [2, 2] };
  let here = [0, 0];
  const digit = async (d) => {
    const [row, col] = pad[d];
    const go = [...Array(Math.abs(row - here[0])).fill(row > here[0] ? "down" : "up"), ...Array(Math.abs(col - here[1])).fill(col > here[1] ? "right" : "left")];
    await press(...go, "ok");
    here = [row, col];
    hold((await focus()) === String(d), `${at}: the pad's ${d} (${await focus()})`);
  };
  hold((await focus()) === "1", `${at}: the pad starts at 1`);
  for (const d of [5, 9, 1]) await digit(d);
  hold((await p.run("document.querySelectorAll('.tv-dots .on').length")) === 3, `${at}: three digits in`);
  await good("pin-part");
  await press("down", "down", "down", "right");
  hold((await focus()) === "Delete", `${at}: Delete (${await focus()})`);
  await press("ok");
  hold((await p.run("document.querySelectorAll('.tv-dots .on').length")) === 2, `${at}: one taken back`);
  // and with a remote's own digits
  const type = async (pin) => { for (const d of pin) await p.key(d, 48 + Number(d), d); };
  await type("1111");
  await has("wrong", ".tv-said", "not this TV's PIN");
  await good("pin-wrong");
  await type("222222");
  await has("too many", ".tv-said", "Try again in 2 minutes");
  await good("pin-wait");
  await type("2048");
  await p.run("window.__say({ state: 'locked', wait: 0 })");
  await p.until("!document.querySelector('.tv-pad').hidden", `${at}: the pad is there again`);
  hold((await p.run("document.querySelectorAll('.tv-dots .on').length")) === 0, `${at}: nothing is typed during a wait`);
  await good("pin-again");
  await type("204816");
  await has("the films again", "h2", "Films");
  // half an hour with no key pressed; a film that plays is watched
  const locks = () => p.run("window.__locks.length");
  await p.run("document.querySelector('[data-key=\"Films/f0\"]').focus()");
  await press("ok", "ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 0.1", `${at}: plays on`);
  const before = await locks();
  await p.run("window.__on = 31 * 60000");
  await new Promise((r) => setTimeout(r, 500));
  hold((await locks()) === before, `${at}: a film that plays is not locked away`);
  await press("ok");
  await p.until("document.querySelector('.tv-video').paused", `${at}: paused before it is left`);
  await p.run("window.__on = 62 * 60000");
  await has("the PIN after half an hour", "h1", "This TV's PIN");
  await type("204816");
  await has("the films once more", "h2", "Films");
  await p.run("window.__pin = null");
  await good("unlocked");

  // ---- photos, once an album was turned on for this TV
  hold(!(await p.run("Boolean(document.querySelector('.tv-tabs'))")), `${at}: no word of photos on a TV that has none`);
  await p.run("window.__albums = window.__all, window.__say({ state: 'in', name: 'ann', number: 7 })");
  await has("the tabs", ".tv-tab", "Photos");
  await good("tabs");
  for (let i = 0; i < 12; i++) await press("up");
  await press("right");
  hold((await focus()) === "Photos", `${at}: up from the films to the tabs (${await focus()})`);
  await good("tab-focus");
  await press("ok");
  await has("the albums", ".tv-name", "Lake");
  hold(!(await p.run("document.body.innerText")).includes("Nothing in it"), `${at}: an empty album is not shown`);
  await press("down");
  hold((await focus()).startsWith("Lake"), `${at}: down to the first album (${await focus()})`);
  await good("albums");
  await press("down");
  await good("albums-2");
  await press("up", "ok");
  await has("an album", "h1", "Lake");
  await good("album");
  await press("down", "down");
  await good("album-end");
  await press("up", "up", "ok");
  await p.until("document.querySelector('.tv-photo img[src$=\"s/pA0\"]')?.complete", `${at}: a photo on the whole glass`);
  await has("its day", ".tv-day", "1 of 14");
  await good("photo");
  await press("left");
  await has("nothing before the first", ".tv-day", "1 of 14");
  await press("right", "right");
  await has("a video", ".tv-photo button", "Play");
  await good("video");
  await press("ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 0.3", `${at}: the video plays`);
  const told2 = await p.run("window.__places.length");
  // far enough in that a film's place would be kept
  await p.run("document.querySelector('.tv-video').currentTime = 90");
  await p.until("document.querySelector('.tv-video').currentTime > 89 && !document.querySelector('.tv-video').seeking", `${at}: 90 s into the video`);
  await press("ok");
  await p.until("document.querySelector('.tv-video').paused", `${at}: the video paused`);
  hold((await p.run("window.__places.length")) === told2, `${at}: where a video stopped is kept nowhere`);
  await back();
  hold((await focus()) === "Play" && !(await p.run("Boolean(document.querySelector('.tv-player'))")), `${at}: Back to the video (${await focus()})`);
  await press("right", "ok");
  await has("one it cannot play", ".tv-controls p", "cannot play this video");
  await good("video-refused");
  await press("ok", "right");
  await p.until("!document.querySelector('.tv-day') || document.querySelector('.tv-day').hidden", `${at}: the day goes after a moment`);
  await back();
  hold((await p.run("document.activeElement.dataset.at")) === "4", `${at}: Back to the album, on the photo last seen`);
  // a newer list waits while an album is open
  await p.run("window.__albums = window.__all.slice(1), window.__say({ state: 'in', name: 'ann', number: 8 })");
  await new Promise((r) => setTimeout(r, 1300));
  hold((await p.run("Boolean(document.querySelector('.tv-album'))")), `${at}: an open album stays`);
  hold((await back()) === true, `${at}: Back to the albums`);
  await p.until("!document.body.innerText.includes('Lake')", `${at}: then the newer list is drawn`);
  await good("albums-newer");
  // locked with a photo open: none of it is left
  await press("down", "ok", "ok");
  await p.until("document.querySelector('.tv-photo')", `${at}: a photo open`);
  await p.run("window.__pin = '204816', window.__say({ state: 'locked', wait: 0 })");
  await has("the PIN over a photo", "h1", "This TV's PIN");
  hold(!(await p.run("Boolean(document.querySelector('img'))")), `${at}: nothing of the photos behind the PIN`);
  await type("204816");
  await has("the photos again", ".tv-name", "Winter");
  // photos alone, and then films alone
  await p.run("window.__films = window.__titles, window.__titles = [], window.__say({ state: 'in', name: 'ann', number: 9 })");
  await has("photos alone", "h1", "Photos");
  await good("photos-alone");
  await p.run("window.__titles = window.__films, window.__albums = [], window.__pin = null, window.__say({ state: 'in', name: 'ann', number: 10 })");
  await has("films alone", "h2", "Films");

  // ---- removed while a film plays: nothing of the person's is left
  await p.run("document.querySelector('[data-key=\"Films/f0\"]').focus()");
  await press("ok", "ok");
  await p.until("document.querySelector('.tv-video')?.currentTime > 0.1", `${at}: plays before it is removed`);
  await p.run("window.__say({ said: 'This TV was removed, and what it kept is gone.' })");
  await has("removed", "p", "This TV was removed");
  hold(!/Film|Series|ann/.test(await p.run("document.body.innerText")) && !(await p.run("Boolean(document.querySelector('video, img'))")), `${at}: nothing is left of the films`);
  await good("removed");
  const asked = await p.run("[...new Set(window.__asked)].sort().join()");
  hold(asked === "tv albums,tv films,tv lock,tv place,tv shows,tv step,tv stop,tv stopVideo,tv subtitles,tv unlock", `${at}: the page asks one command: ${asked}`);
  await p.close();
}
hold(!ranges.includes("v1"), "a film that cannot play is not asked for");
hold(!wholes.some((w) => w.startsWith("v") || w === "broken"), "a video has no whole picture to ask for");
hold(places.some((a) => a > 0), "the film was read in parts");
await b.close();
server.close();
if (failed.length) { console.error(`${failed.length} not so`); process.exit(1); }
console.log(`tv: ${held} things held`);
