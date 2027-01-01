// The page a link opens (docs/design/links.md): what is shared, to see, play
// and save, for anyone, with no account. Everything shown came sealed and is
// opened here; what was shared is only ever text, a picture, a film, a sound
// or a PDF in the browser's own viewer, by the types below: never a page
"use strict";

import { el, icon } from "../kit/dom.js";
import "../kit/button.js";
import "../kit/iconbutton.js";
import { kindOf, iconOf, languageOf, endOf } from "../shared/kit/kinds.js";
import { read, wait, sound, base, Opened, Full, Gone, Locked, Later, Newer, TooLarge, SEGMENT } from "./opens.js";
import { taken } from "./ahead.js";

// what the first look does not need comes after it. A browser may remember that
// a script did not come: it is asked for once more under another address
let again = 0;
const script = (name) => import(name).catch(() => import([name, ++again].join("?")));
const saveOne = async (...a) => (await script("./save.js")).saveOne(...a);
const saveAll = async (...a) => (await script("./save.js")).saveAll(...a);
const add = async (...a) => (await script("./adds.js")).add(...a);

// the types a file is ever given, by its name's ending. An SVG can hold a
// script and has none: it is saved, not shown
const TYPES = {
  jpg: "image/jpeg", jpeg: "image/jpeg", png: "image/png", gif: "image/gif", webp: "image/webp", bmp: "image/bmp", avif: "image/avif", heic: "image/heic",
  mp4: "video/mp4", mov: "video/mp4", m4v: "video/mp4", mkv: "video/webm", webm: "video/webm",
  mp3: "audio/mpeg", m4a: "audio/mp4", flac: "audio/flac", wav: "audio/wav", ogg: "audio/ogg", opus: "audio/ogg", aac: "audio/aac",
  pdf: "application/pdf",
};
const MOST_SHOWN = 200 << 20, MOST_TEXT = 2 << 20;

const view = document.getElementById("view"), saving = document.getElementById("saving");
const size = (n) => { let i = 0; for (; n >= 1000 && i < 4; i++) n /= 1000; return `${i && n < 10 ? n.toFixed(1) : Math.round(n)} ${["B", "KB", "MB", "GB", "TB"][i]}`; };
const files = (n) => `${n} ${n === 1 ? "file" : "files"}`;

let opened = null, list = null, folder = "", close = null;

function draw(...what) { close?.(); close = null; view.replaceChildren(...what); scrollTo(0, 0); }
function card(title, ...rest) { draw(el("div", { className: "lk-mid" }, el("div", { className: "lk-card" }, el("h1", { text: title }), ...rest))); seen(); }

const at = (seconds) => new Date(Date.now() + seconds * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
const why = (e) => (e instanceof Gone ? "This link has ended." : e instanceof Later ? `This link has been opened too often. It opens again at ${at(e.seconds)}.` : "This could not be fetched.");
function failed(e) {
  if (e instanceof Gone) card("This link has ended");
  else if (e instanceof Later) card("Opened too often", el("p", { text: `It opens again at ${at(e.seconds)}.` }));
  else card("This could not be opened", el("c-button", { label: "Try again", variant: "secondary", onclick: () => start() }));
}

async function asks(wrong) {
  const mine = opened;
  try { await script("../kit/field.js"); } catch (e) { if (mine === opened) failed(e); return; }
  if (mine !== opened) return;
  const field = el("c-field", { id: "password", label: "Password", type: "password", error: wrong ? "That is not the password." : "" });
  const button = el("c-button", { label: "Open", type: "submit", full: true });
  card("This link has a password", el("form", { className: "lk-ask", onsubmit: async (e) => {
    e.preventDefault();
    const typed = field.value;
    if (!typed) return;
    button.busy = true;
    try { shown(await opened.list(typed)); } catch (err) { if (err instanceof Locked) asks(true); else failed(err); }
  } }, field, button));
  field.focus();
}

// the first is seen: now what it did not need, and would have waited for
let after = false;
function seen() {
  if (after) return;
  after = true;
  document.head.append(el("link", { rel: "stylesheet", href: new URL("./letters.css", import.meta.url).href }));
  for (const s of ["./save.js", ...(list?.adds ? ["./adds.js"] : [])]) script(s).catch(() => {}); // asked for again when it is pressed
}

// ---- where one is: the browser's own Back goes from a photo to the list and
// from a folder to the one above, and only then out of the link

let first = null, of = null; // what the link opens with, and which link that is
history.scrollRestoration = "manual";
const kept = () => history.replaceState({ ...history.state, y: scrollY }, "");
// `folder`, and the `name` of what is open in it
function to(state) { kept(); history.pushState(state, ""); place(); }
const back = () => (history.state ? history.back() : to({ folder: "" }));
function place() {
  const at = history.state, among = at?.name ? inside(at.folder).here : [], n = among.findIndex((i) => i.name === at.name);
  folder = list.items.some((i) => i.name.startsWith(at?.folder ?? "")) ? at?.folder ?? "" : "";
  if (n >= 0) one(among, n); else if (typeof at?.folder === "string") all(); else first();
  scrollTo(0, at?.y ?? 0);
}
addEventListener("popstate", () => { if (list && !list.opens && of === location.hash) place(); });

function shown(got) {
  list = { title: String(got.title ?? ""), items: (got.items ?? []).filter((i) => typeof i.name === "string" && sound(i.parts?.whole)) };
  // photos are shown by their pictures, in the order they were taken
  list.photos = got.kind === "photos";
  for (const i of list.items) for (const small of ["tile", "screen", "songs", "lines", "rows"]) if (!sound(i.parts[small])) delete i.parts[small];
  // a film, or the episodes of a season; their subtitles are offered with them
  list.films = got.kind === "movies" ? list.items.filter((i) => kindOf(i.name) === "video") : [];
  list.coming = Number.isSafeInteger(got.coming) && got.coming > 0 ? got.coming : 0;
  const adds = got.adds;
  list.adds = adds && /^04[0-9a-f]{128}$/.test(adds.to) && Number.isSafeInteger(adds.most) ? { to: adds.to, most: adds.most } : null;
  list.opens = Number.isSafeInteger(got.opens) && got.opens > 0 ? got.opens : 0;
  document.title = list.title || "Commonty";
  // looking at what it is costs nothing: only the button opens it. (what a
  // program that follows links fetches has no key, and is not this)
  if (list.opens && list.items.length && !list.coming) { once(); return; }
  if (got.kind === "passwords" && list.items[0]?.parts.rows && !list.coming) first = () => told(list.items[0]);
  else if (got.kind === "music" && list.items[0]?.parts.songs) first = () => songs(list.items[0]);
  else if (got.kind === "pages" && list.items[0]?.parts.lines) first = () => written(list.items[0]);
  else if (list.films.length === 1 && !list.coming && !list.adds) first = () => one(list.films, 0);
  else if (list.items.length === 1 && !list.coming && !list.adds) first = () => one(list.items, 0); else first = all;
  place();
  setTimeout(seen, 3000); // or its pictures take long
  if (list.coming) more(opened);
}

// what is still being sent is shown once it is there, and not over something being looked at
const AGAIN = 15_000;
function more(mine) {
  setTimeout(async () => {
    if (mine !== opened) return;
    if (document.hidden || !view.querySelector(".lk")) { more(mine); return; }
    try {
      const got = await mine.again();
      if (mine !== opened) return;
      if (!view.querySelector(".lk") || got.coming === list.coming && got.items?.length === list.items.length && Boolean(got.adds) === Boolean(list.adds)) { more(mine); return; }
      kept();
      shown(got);
    } catch (e) { if (mine === opened) { if (e instanceof Gone || e instanceof Locked) start(); else more(mine); } }
  }, AGAIN);
}

// ---- the list

const order = (a, b) => a.localeCompare(b, undefined, { numeric: true });
const called = (i) => (list.films.includes(i) ? base(i.name).replace(/\.[^.]+$/, "") : base(i.name));
// how long a film or an episode is, else how large
const long = (i) => (list.films.includes(i) && Number.isFinite(i.about?.length) && i.about.length > 0 ? clock(i.about.length) : size(i.parts.whole.size));
// what a folder holds, in the order it is shown
function inside(folder) {
  const under = list.items.filter((i) => i.name.startsWith(folder));
  const folders = new Map();
  let here = [];
  for (const i of under) {
    const rest = i.name.slice(folder.length), cut = rest.indexOf("/");
    if (cut < 0) here.push(i);
    else { const f = rest.slice(0, cut); folders.set(f, (folders.get(f) ?? 0) + i.parts.whole.size); }
  }
  if (list.films.length > 1) here = here.filter((i) => list.films.includes(i));
  if (!list.photos) here.sort((a, b) => order(a.name, b.name));
  return { under, folders, here };
}
function all() {
  const { under, folders, here } = inside(folder);
  const go = (f) => to({ folder: f });
  const row = (ic, name, said, onclick, end) => el("div", { className: "lk-row" },
    el("button", { type: "button", className: "lk-open", onclick }, icon(ic, 20), el("b", { text: name, title: name }), el("span", { text: said })), end); // a row of the list, not a button's look
  const parts = folder.split("/").filter(Boolean);
  const total = under.reduce((n, i) => n + i.parts.whole.size, 0);
  const photos = list.photos ? grid(here) : null;
  draw(el("div", { className: "lk" },
    el("div", { className: "lk-top" },
      el("div", {}, el("h1", { text: list.title }), el("div", { className: "said", text: !under.length ? (list.coming ? `${files(list.coming)} still being sent` : "Nothing is in it") : `${list.photos ? `${under.length} ${under.length === 1 ? "photo" : "photos"}` : list.films.length > 1 ? `${here.length} episodes` : files(under.length)}, ${size(total)}${list.coming ? `. ${list.coming} more ${list.coming === 1 ? "is" : "are"} still being sent` : ""}` })),
      list.adds ? el("c-button", { label: "Add files", icon: "upload", variant: "secondary", onclick: () => picker().click() }) : null,
      under.length ? el("c-button", { label: "Download all", icon: "download", onclick: () => save(`${parts.at(-1) ?? list.title}.zip`, total, (s, t) => saveAll(opened, parts.at(-1) ?? list.title, under, s, t)) }) : null),
    list.adds ? el("p", { className: "lk-adds", text: "Only whoever made this link sees what you add." }) : null,
    parts.length ? el("nav", { className: "lk-path", ariaLabel: "Folders" }, el("button", { type: "button", text: list.title, onclick: () => go("") }), // a word of the path, not a button's look
      parts.flatMap((p, n) => [el("span", { text: "/" }), el("button", { type: "button", text: p, onclick: () => go(`${parts.slice(0, n + 1).join("/")}/`) })])) : null, // as the first
    !under.length ? null : photos ? photos.shown : el("div", { className: "lk-list" },
      [...folders].sort(([a], [b]) => order(a, b)).map(([f, n]) => row("folder", f, size(n), () => go(`${folder}${f}/`),
        el("c-iconbutton", { icon: "download", label: `Download ${f}`, onclick: () => save(`${f}.zip`, n, (s, t) => saveAll(opened, f, under.filter((i) => i.name.startsWith(`${folder}${f}/`)), s, t)) }))),
      here.map((i) => row(iconOf(i.name), called(i), long(i), () => to({ folder, name: i.name }),
        el("c-iconbutton", { icon: "download", label: `Download ${called(i)}`, onclick: () => saveThis(i) }))))));
  close = photos?.end ?? null;
  if (!here.some((i) => list.photos && i.parts.tile)) seen();
}

// a playlist: what its songs are called, and no sound
const clock = (ms) => { const s = Math.floor(ms / 1000), m = Math.floor(s / 60), two = (n) => String(n).padStart(2, "0"); return m < 60 ? `${m}:${two(s % 60)}` : `${Math.floor(m / 60)}:${two(m % 60)}:${two(s % 60)}`; };
async function songs(item) {
  const left = new AbortController();
  draw(el("div", { className: "lk-mid" }, el("span", { className: "c-spin" })));
  close = () => left.abort();
  let all;
  try {
    all = JSON.parse(await new Blob(await opened.whole(item.parts.songs, left.signal)).text());
  } catch (e) { if (!left.signal.aborted) failed(e); return; }
  if (left.signal.aborted) return;
  const word = (s) => (typeof s === "string" ? s : "");
  const ms = all.reduce((n, s) => n + (Number.isFinite(s.ms) ? s.ms : 0), 0), minutes = Math.round(ms / 60000);
  const long = minutes >= 60 ? `, ${Math.floor(minutes / 60)} h ${minutes % 60} min` : minutes ? `, ${minutes} min` : "";
  draw(el("div", { className: "lk" },
    el("div", { className: "lk-top" },
      el("div", {}, el("h1", { text: list.title }), el("div", { className: "said", text: `${all.length} ${all.length === 1 ? "song" : "songs"}${long}` })),
      list.adds ? el("c-button", { label: "Add files", icon: "upload", variant: "secondary", onclick: () => picker().click() }) : null,
      el("c-button", { label: "Download list", icon: "download", onclick: () => saveThis(item) })),
    list.adds ? el("p", { className: "lk-adds", text: "Only whoever made this link sees what you add." }) : null,
    el("ol", { className: "lk-list lk-songs" }, all.map((s, n) => el("li", {},
      el("span", { className: "n", text: String(n + 1) }),
      el("div", {}, el("b", { text: word(s.title) }), el("span", { text: [word(s.artist), word(s.album)].filter(Boolean).join(" · ") })),
      el("span", { className: "n", text: Number.isFinite(s.ms) ? clock(s.ms) : "" }))))));
  seen();
}

// what an entry or a text says, line by line
const rowsOf = async (item, mine) => JSON.parse(await new Blob(await mine.whole(item.parts.rows)).text());
async function told(item) {
  const mine = opened;
  draw(el("div", { className: "lk-mid" }, el("span", { className: "c-spin" })));
  try {
    const [rows] = await Promise.all([rowsOf(item, mine), script("../kit/copyfield.js")]);
    if (mine === opened) entry(item, rows);
  } catch (e) { if (mine === opened) failed(e); }
}

// what opens so many times: said before it is, and then shown for as long as the page is open
function once() {
  const button = el("c-button", { label: "Open it", full: true, onclick: async () => {
    const mine = opened, item = list.items[0];
    button.busy = true;
    try {
      await script("../kit/copyfield.js"); // before it is opened, which is once
      mine.open();
      const rows = item.parts.rows ? await rowsOf(item, mine) : null;
      if (mine === opened) entry(item, rows);
    } catch (e) { if (mine === opened) failed(e); }
  } });
  card(list.title, el("p", { text: `This opens ${list.opens === 1 ? "once" : `${list.opens} times in all, whoever opens it`}. Have somewhere ready to keep it.` }), button);
}
function entry(item, rows) {
  if (!Array.isArray(rows)) { one(list.items, 0); return; }
  const row = ({ label, value, secret }) => {
    if (typeof label !== "string" || typeof value !== "string") return null;
    const f = el("c-copyfield", { label, value, secret: secret === true, mono: secret === true });
    f.addEventListener("copy", () => navigator.clipboard.writeText(value).then(() => { f.copy = "Copied"; setTimeout(() => { f.copy = "Copy"; }, 2000); }, () => { f.copy = "Select it"; }));
    return f;
  };
  card(list.title, el("div", { className: "lk-entry" }, rows.map(row)), list.opens ? el("p", { text: list.opens === 1 ? "Close this page and it is gone." : "Close this page and it takes another opening to see it." }) : null);
  view.querySelector(".lk-card").classList.add("wide");
}

// a page: its lines, with the pictures put into it, and its other files to save
async function written(item) {
  const left = new AbortController(), urls = [];
  draw(el("div", { className: "lk-mid" }, el("span", { className: "c-spin" })));
  close = () => left.abort();
  let blocks, lines;
  try {
    [{ lines }, blocks] = await Promise.all([script("./lines.js"), opened.whole(item.parts.lines, left.signal).then((b) => new Blob(b).text()).then(JSON.parse)]);
  } catch (e) { if (!left.signal.aborted) failed(e); return; }
  if (left.signal.aborted) return;
  const near = new IntersectionObserver((seen) => { for (const s of seen) if (s.isIntersecting) { near.unobserve(s.target); s.target.fetch(); } }, { rootMargin: "800px" });
  const file = (name) => {
    const it = list.items.find((i) => i.name === `files/${name}`);
    if (!it) return el("p", { className: "lk-file", text: list.coming ? `${name} is still being sent` : name });
    const row = el("button", { type: "button", className: "lk-file", onclick: () => saveThis(it) }, icon(iconOf(name), 20), el("b", { text: name }), el("span", { text: size(it.parts.whole.size) })); // a file's row, not a button's look
    const type = TYPES[endOf(name)];
    if (kindOf(name) !== "picture" || !type || it.parts.whole.size > MOST_SHOWN) return row;
    const img = el("img", { alt: name });
    // (what cannot be shown is there to save)
    const box = el("div", { className: "lk-picture" }, el("span", { className: "c-spin" }));
    img.onload = () => box.replaceChildren(img);
    img.onerror = () => box.replaceWith(row);
    box.fetch = () => blob(it.parts.whole, type, left.signal).then((u) => { urls.push(u); img.src = u; }).catch(() => { if (!left.signal.aborted) box.replaceWith(row); });
    near.observe(box);
    return box;
  };
  const others = list.items.length > 1;
  close = null; // the reading above is done, and what follows is this page's own
  draw(el("div", { className: "lk lk-page" },
    el("div", { className: "lk-top" }, el("div", {}, el("h1", { text: list.title })),
      list.adds ? el("c-button", { label: "Add files", icon: "upload", variant: "secondary", onclick: () => picker().click() }) : null,
      el("c-button", { label: "Download", icon: "download", variant: "secondary", onclick: () => (others ? save(`${list.title}.zip`, list.items.reduce((n, i) => n + i.parts.whole.size, 0), (s, t) => saveAll(opened, list.title, list.items, s, t)) : saveThis(item)) })),
    list.adds ? el("p", { className: "lk-adds", text: "Only whoever made this link sees what you add." }) : null,
    el("article", { className: "lk-lines" }, lines(Array.isArray(blocks) ? blocks : [], file))));
  seen();
  close = () => { left.abort(); near.disconnect(); urls.forEach((u) => URL.revokeObjectURL(u)); };
}

// photos as a grid of squares: each picture is fetched as it comes near, a few at a time
// (the first by itself, or on a poor line none is seen until all are here)
const FETCHES = 6;
function grid(items) {
  const left = new AbortController(), urls = [], waits = new Set();
  let busy = 0, came = 0;
  const next = async () => {
    const [cell] = waits;
    if (!cell || busy >= (came ? FETCHES : 1) || left.signal.aborted) return;
    waits.delete(cell);
    busy++;
    next();
    const item = items[cell.dataset.n];
    try {
      const url = await picture(item.parts.tile, left.signal);
      if (left.signal.aborted) { URL.revokeObjectURL(url); return; }
      urls.push(url);
      const img = el("img", { alt: "", src: url });
      await img.decode();
      cell.querySelector(".icon")?.replaceWith(img);
    } catch { /* its sign stays, and it still opens */ } finally { busy--; came++; seen(); next(); }
  };
  const near = new IntersectionObserver((seen) => {
    for (const s of seen) if (s.isIntersecting) { near.unobserve(s.target); waits.add(s.target); }
    next();
  }, { rootMargin: "600px" });
  const cells = items.map((i, n) => {
    const long = i.about?.length, film = kindOf(i.name) === "video";
    const cell = el("button", { type: "button", className: "lk-photo", ariaLabel: base(i.name), title: base(i.name), dataset: { n }, onclick: () => to({ folder, name: i.name }) }, // a photo, not a button's look
      icon(iconOf(i.name), 28), film ? el("span", { className: "long", text: Number.isFinite(long) && long > 0 ? clock(long) : "Video" }) : null);
    if (i.parts.tile) near.observe(cell);
    return cell;
  });
  return { shown: el("div", { className: "lk-photos" }, cells), end: () => { left.abort(); near.disconnect(); urls.forEach((u) => URL.revokeObjectURL(u)); } };
}

// ---- one thing

const playing = new Map();
let worker = null;
// the player's questions (play.js), answered by whoever has the key
function plays() {
  const w = navigator.serviceWorker;
  if (!w) return Promise.resolve(false);
  return worker ??= (async () => {
    w.addEventListener("message", async ({ data, ports }) => {
      const t = playing.get(data.token);
      if (!t) { ports[0]?.postMessage(null); return; }
      const { part, type, signal } = t, { from } = data, to = Math.min(part.size, data.to ?? part.size);
      // little at first, so that it starts soon on a slow line, and twice as
      // much each time it goes on from there
      t.step = from === t.next ? Math.min(8, t.step * 2) : 1;
      let bytes = null;
      try { if (from < to) bytes = (await opened.bytes(part, from, Math.min(to, (Math.floor(from / SEGMENT) + t.step) * SEGMENT), signal)).slice(); } catch { ports[0].postMessage(null); return; }
      t.next = from + (bytes?.length ?? 0);
      ports[0].postMessage({ from, size: part.size, type, bytes }, bytes ? [bytes.buffer] : []);
    });
    w.startMessages();
    await w.register(new URL("./play.js", import.meta.url), { scope: "/" });
    if (!w.controller) await new Promise((done) => { w.addEventListener("controllerchange", done, { once: true }); });
    return true;
  })().catch(() => false);
}

const blob = async (part, type, signal, told) => URL.createObjectURL(new Blob(await opened.whole(part, signal, told), { type }));

// the small pictures, kept while the page is open: a photo is shown by its
// tile at once, and one that was seen is not fetched again
const KEEP = 48 << 20, pictures = new Map();
let held = 0;
async function picture(part, signal) {
  const got = pictures.get(part.key) ?? new Blob(await opened.whole(part, signal), { type: "image/jpeg" });
  if (pictures.delete(part.key)) held -= got.size;
  pictures.set(part.key, got);
  held += got.size;
  for (const [key, b] of pictures) { if (held <= KEEP || b === got) break; pictures.delete(key); held -= b.size; }
  return URL.createObjectURL(got);
}

// a language's own name in the reader's, or its letters as they came
const language = (l) => { try { return new Intl.DisplayNames(undefined, { type: "language" }).of(l); } catch { return l; } };

function one(among, n) {
  const item = among[n], part = item.parts.whole, kind = kindOf(item.name), type = TYPES[endOf(item.name)];
  const left = new AbortController(), { signal } = left;
  let url = null, token = null;
  const urls = [];
  const stage = el("div", { className: "lk-stage c-dark" }, el("span", { className: "c-spin" }));
  // how far it is, for what takes a while
  const told = (n) => { let p = stage.querySelector(".lk-far"); if (!p) stage.querySelector(".c-spin")?.after(p = el("p", { className: "lk-far" })); if (p) p.textContent = `${size(n)} of ${size(part.size)}`; };
  // not shown here: what it is, and what to do about it
  const none = (said, button = el("c-button", { label: "Download", icon: "download", onclick: () => saveThis(item) })) => { if (!signal.aborted) stage.replaceChildren(el("div", { className: "lk-none" }, icon(iconOf(item.name), 40), el("b", { text: base(item.name) }), el("span", { text: said ?? size(part.size) }), button)); };
  const act = (label, ic, onclick, cls = "") => el("c-iconbutton", { icon: ic, label, onclick, className: cls });
  const step = (d) => { if (!among[n + d]) return; history.replaceState({ ...history.state, name: among[n + d].name }, ""); one(among, n + d); };
  const keys = (e) => {
    if (e.target.closest?.("video, audio, input")) return;
    if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === "Escape" && list.items.length > 1) back();
  };
  draw(el("div", { className: "lk-one" },
    el("div", { className: "lk-bar c-dark" },
      list.items.length > 1 ? act("Back", "back", back) : null,
      el("span", { className: "name", text: called(item), title: item.name }),
      among.length > 1 ? el("span", { className: "count", text: `${n + 1} of ${among.length}` }) : null,
      n > 0 ? act("Previous", "back", () => step(-1)) : null, n < among.length - 1 ? act("Next", "back", () => step(1), "fwd") : null,
      el("c-button", { className: "lk-wide", label: "Download", icon: "download", size: "small", variant: "secondary", onclick: () => saveThis(item) }),
      act("Download", "download", () => saveThis(item), "lk-narrow")),
    stage));
  addEventListener("keydown", keys);
  // a swipe, but not over a player's own controls
  let from = null;
  stage.addEventListener("touchstart", (e) => { from = e.touches.length === 1 && !e.target.closest("video, audio, iframe, .lk-text") ? e.touches[0] : null; }, { passive: true });
  stage.addEventListener("touchend", (e) => {
    const to = e.changedTouches[0], x = from ? to.clientX - from.clientX : 0, y = from ? to.clientY - from.clientY : 0;
    from = null;
    if (Math.abs(x) > 60 && Math.abs(x) > 2 * Math.abs(y) && (window.visualViewport?.scale ?? 1) < 1.05) step(x < 0 ? 1 : -1);
  }, { passive: true });
  close = () => { left.abort(); removeEventListener("keydown", keys); playing.delete(token); for (const u of url ? [url, ...urls] : urls) URL.revokeObjectURL(u); };

  // a film: its subtitles, a picture before it plays, and what this browser cannot do with it
  const film = async (e) => {
    const { about, parts: { tile } } = item, codec = typeof about?.sound === "string" && /^[\w.-]{1,40}$/.test(about.sound) ? about.sound : "";
    const silent = typeof about?.sound === "string" && !["mp4", "webm"].some((c) => codec && e.canPlayType(`audio/${c}; codecs="${codec}"`));
    // "S02E03 Low Tide.de.vtt", or "… (2).vtt" for a second one
    const mine = ({ name, about: { language } }) => name.endsWith(".vtt") && [".", " ("].some((x) => name.startsWith(`${called(item)}.${language}${x}`));
    const words = list.items.filter((i) => typeof i.about?.language === "string" && mine(i) && i.parts.whole.size <= MOST_TEXT);
    e.addEventListener("loadedmetadata", () => { if (!e.videoWidth) none("This browser can't play it. Download it to watch it."); }, { once: true });
    const says = el("p", { className: "lk-silent", role: "status" });
    const say = (what) => { says.textContent = [says.textContent, what].filter(Boolean).join(" "); if (!says.isConnected) stage.append(says); };
    if (silent) say("This browser plays it without sound. Download it to hear it.");
    const own = (u) => { if (signal.aborted) URL.revokeObjectURL(u); else urls.push(u); return u; };
    for (const w of words) blob(w.parts.whole, "text/vtt", signal).then((u) => { e.append(el("track", { kind: "subtitles", src: own(u), srclang: w.about.language, label: language(w.about.language) })); })
      .catch(() => { if (!signal.aborted) say(`The subtitles (${language(w.about.language)}) could not be loaded.`); });
    // its picture first, which is small; the film takes the line for longer
    if (tile) await Promise.race([picture(tile, signal).then((u) => { e.poster = own(u); }).catch(() => {}), wait(4000, signal)]); // only the picture before it plays
  };
  const put = (e, src) => { if (src) e.src = src; e.onerror = () => none("This browser can't show it."); stage.replaceChildren(kind === "audio" ? el("div", { className: "lk-sound" }, icon(iconOf(item.name), 40), el("b", { text: base(item.name) }), e) : e); seen(); return e; };
  // a photo by its tile at once, then as it is to be looked at, and the next one after it
  const photo = async () => {
    const { about, parts: { tile, screen } } = item, whole = (x) => Number.isSafeInteger(x) && x > 0;
    const own = (u) => { if (signal.aborted) URL.revokeObjectURL(u); else urls.push(u); return u; };
    const img = el("img", { alt: base(item.name) });
    if (tile && whole(about?.w) && whole(about?.h)) {
      // in the photo's own shape, so that nothing moves when it comes
      const { w, h } = about;
      Object.assign(img.style, { width: `min(100cqw, calc(100cqh * ${w} / ${h}), ${w}px)`, aspectRatio: `${w} / ${h}` });
      picture(tile, signal).then((u) => { own(u); if (!signal.aborted && !img.src) { img.className = "small"; put(img, u); } }).catch(() => {}); // the photo itself is on its way
    }
    const large = new Image();
    large.src = own(await picture(screen, signal));
    await large.decode();
    if (signal.aborted) return;
    img.className = "";
    put(img, large.src);
    const next = among[n + 1]?.parts;
    for (const p of [next?.tile, next?.screen]) if (p) await picture(p, signal).then(own, () => {}); // asked for again if it is gone to
  };
  const text = async () => {
    const got = new TextDecoder("utf-8", { fatal: true });
    let all = "";
    for (const piece of await opened.whole(part, signal, told)) all += got.decode(piece, { stream: true });
    return all + got.decode();
  };
  (async () => {
    if ((kind === "video" || kind === "audio") && type) {
      // a film or someone's video has pictures: without them here, that is said (HEVC)
      const watched = kind === "video" && (list.photos || list.films.includes(item) || Boolean(item.parts.tile));
      const e = el(kind, { controls: true, autoplay: false, playsInline: true, preload: "metadata" });
      if (await plays()) {
        if (signal.aborted) return;
        token = crypto.randomUUID();
        playing.set(token, { part, type, signal });
        put(e);
        if (watched) await film(e);
        if (!signal.aborted) e.src = `/_/play/${token}`;
      } else if (part.size <= MOST_SHOWN) {
        url = await blob(part, type, signal, told);
        put(e, url);
        if (watched) film(e);
      } else none();
    } else if (kind === "picture" && item.parts.screen) {
      // made to be looked at, and shown where the browser has no HEIC
      await photo().catch((e) => { if (signal.aborted || !stage.querySelector("img")) throw e; stage.append(el("p", { className: "lk-silent", role: "status", text: "This is only a small picture of it. The large one could not be fetched." })); });
    } else if ((kind === "picture" || (kind === "pdf" && navigator.pdfViewerEnabled)) && type && part.size <= MOST_SHOWN) {
      url = await blob(part, type, signal, told);
      put(kind === "pdf" ? el("iframe", { title: base(item.name) }) : el("img", { alt: base(item.name) }), url);
    } else if (["text", "code", "markdown", "table"].includes(kind) && part.size <= MOST_TEXT) {
      const said = await text().catch((e) => { if (e instanceof TypeError) return null; throw e; });
      if (signal.aborted) return;
      if (said === null) { none(); return; }
      stage.classList.remove("c-dark"); // read as on paper
      if (kind === "markdown") {
        const { markdown } = await import("../kit/markdown.js");
        stage.replaceChildren(el("article", { className: "lk-text md" }, markdown(said)));
        for (const a of stage.querySelectorAll("a")) Object.assign(a, { target: "_blank", rel: "noopener noreferrer" });
      } else if (kind === "code") {
        await import("../kit/code.js");
        stage.replaceChildren(el("c-code", { className: "lk-text", text: said, language: languageOf(item.name) }));
      } else stage.replaceChildren(el("div", { className: "lk-text plain", text: said }));
    } else none();
  })().catch((e) => { if (!signal.aborted) none(why(e), e instanceof Gone || e instanceof Later ? null : el("c-button", { label: "Try again", variant: "secondary", onclick: () => one(among, n) })); }).finally(() => { seen(); if (signal.aborted && url) URL.revokeObjectURL(url); });
}

// ---- adding: one file after another, with how far it is and a way to stop

const adding = document.getElementById("adding");
const queue = [];
let added = 0, failures = [], sending = null;
const whyNot = (e) => (e instanceof TooLarge ? `it is larger than ${size(list.adds?.most ?? 0)}` : e instanceof Full ? "there is no room for more now" : e instanceof Gone ? "this link takes no more files" : e?.name === "NotReadableError" || e?.name === "NotFoundError" ? "it could not be read, or it is a folder" : "it could not be sent");

function picker() {
  return el("input", { type: "file", multiple: true, onchange: (e) => take([...e.target.files]) }); // opens the browser's own dialog, never seen
}
function take(files) {
  if (!list?.adds || !files.length) return;
  if (!sending) { added = 0; failures = []; }
  queue.push(...files);
  if (!sending) send();
}
function adds(name, end, ...rest) {
  adding.replaceChildren(el("div", { className: "lk-saving" }, icon("upload"), el("span", { className: "name", text: name }), ...rest, end));
}
async function send() {
  const mine = sending = new AbortController(), from = opened;
  for (let file = queue.shift(); file && !mine.signal.aborted; file = queue.shift()) {
    const part = el("span", { className: "count" });
    const all = added + failures.length + 1 + queue.length;
    const told = (n) => { part.textContent = `${file.size ? Math.floor((100 * n) / file.size) : 0}%${all > 1 ? `, ${added + failures.length + 1} of ${all}` : ""}`; };
    adds(file.name, el("c-iconbutton", { icon: "x", label: "Stop adding", size: "small", onclick: () => mine.abort() }), part);
    told(0);
    try { await add(from, list.adds ?? { to: "", most: -1 }, file, mine.signal, told); added++; } catch (e) {
      if (mine.signal.aborted) break;
      failures.push(`${file.name}: ${whyNot(e)}`);
      // the next ones would fail alike
      if (e instanceof Full || e instanceof Gone || e instanceof Locked || e instanceof Later) { failures.push(...queue.splice(0).map((f) => `${f.name}: ${whyNot(e)}`)); }
    }
  }
  queue.length = 0;
  if (sending === mine) sending = null;
  const said = added ? `${files(added)} added` : failures.length ? "Nothing was added" : "Stopped";
  adds(said, el("c-iconbutton", { icon: "x", label: "Close", size: "small", onclick: () => adding.replaceChildren() }),
    failures.length ? el("ul", { className: "lk-not" }, failures.slice(0, 50).map((f) => el("li", { text: f }))) : null);
}
addEventListener("beforeunload", (e) => { if (sending) e.preventDefault(); });
addEventListener("dragover", (e) => { if (e.dataTransfer?.types.includes("Files")) { e.preventDefault(); e.dataTransfer.dropEffect = list?.adds ? "copy" : "none"; } });
// what is dropped is added or nothing: the browser does not open it here
addEventListener("drop", (e) => { if (e.dataTransfer?.types.includes("Files")) { e.preventDefault(); take([...e.dataTransfer.files]); } });

// ---- saving: one at a time, with how far it is and a way to stop

let stop = null;
const saveThis = (item) => save(base(item.name), item.parts.whole.size, (s, t) => saveOne(opened, item, s, t));
async function save(name, total, run) {
  stop?.abort();
  const mine = stop = new AbortController();
  const part = el("span", { className: "count" });
  const end = () => { if (stop === mine) { stop = null; saving.replaceChildren(); } };
  const said = el("span", { className: "name", text: name });
  const line = el("div", { className: "lk-saving" }, icon("download"), said, part, el("c-iconbutton", { icon: "x", label: "Stop", size: "small", onclick: () => { mine.abort(); end(); } }));
  saving.replaceChildren(line);
  const told = (n) => { part.textContent = `${size(Math.min(total, n))} of ${size(total)}`; };
  told(0);
  try { await run(mine.signal, told); end(); } catch (e) {
    if (mine.signal.aborted || e?.name === "AbortError") { end(); return; } // stopped, or no place chosen
    part.textContent = "";
    said.textContent = `${name}: ${why(e)}`;
  }
}

async function start() {
  stop?.abort();
  sending?.abort();
  saving.replaceChildren();
  adding.replaceChildren();
  list = null;
  of = location.hash;
  pictures.clear();
  held = 0;
  let link;
  try { link = read(location.hash); } catch (e) { if (!(e instanceof Newer)) throw e; card("This page is older than the link", el("c-button", { label: "Load it again", variant: "secondary", onclick: () => location.reload() })); return; }
  if (!link) { card("Part of this link is missing", el("p", { text: "Copy all of it, to its last letter." })); return; }
  // begun while this script was still on its way (ahead.js)
  const begun = taken();
  opened = begun?.opened ?? new Opened(link);
  draw(el("div", { className: "lk-mid" }, el("span", { className: "c-spin" })));
  const mine = opened;
  try { const got = await (begun?.list ?? mine.list()); if (mine === opened) shown(got); } catch (e) { if (mine === opened) { if (e instanceof Locked) asks(false); else failed(e); } }
}
addEventListener("hashchange", start);
start();
