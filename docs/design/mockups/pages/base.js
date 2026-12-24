// The mock's ground: elements, small menus in place, dragging by mouse or finger
"use strict";

const $ = (s, r = document) => r.querySelector(s);
const $$ = (s, r = document) => [...r.querySelectorAll(s)];
const uid = () => Math.random().toString(36).slice(2, 10);
const clamp = (n, a, b) => Math.max(a, Math.min(b, n));
const phone = () => innerWidth <= 720;
const MAC = /Mac|iPhone|iPad/.test(navigator.platform);
const mod = (e) => (MAC ? e.metaKey : e.ctrlKey);
const keyName = (t) => (MAC ? t.replace("Ctrl+", "⌘").replace("Shift+", "⇧").replace("Alt+", "⌥") : t);

// as the kit's own dom.js, which a page opened from the disk may not import
function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (v === undefined || v === null) continue;
    if (k === "text") e.textContent = v;
    else if (k === "style" && typeof v === "object") for (const [p, x] of Object.entries(v)) (p.startsWith("--") ? e.style.setProperty(p, x) : (e.style[p] = x));
    else if (k === "dataset") Object.assign(e.dataset, v);
    else if (k.startsWith("on") && typeof v === "function") e.addEventListener(k.slice(2), v);
    else e[k] = v;
  }
  for (const c of children.flat(3)) if (c !== null && c !== undefined && c !== false) e.append(c);
  return e;
}
const icon = (name, size) => el("span", { className: `icon i-${name}${size ? ` s${size}` : ""}`, ariaHidden: "true" });
const btn = (name, label, onclick, extra = {}) => el("button", { type: "button", className: "ib", ariaLabel: label, title: label, onclick, ...extra }, icon(name, 16));

// the nine colours for text, backgrounds and options
const COLORS = ["grey", "brown", "orange", "yellow", "green", "blue", "purple", "pink", "red"];
const cap = (s) => s[0].toUpperCase() + s.slice(1);

// ---- what floats: one stack, the newest on top. On a phone it comes from below ----
const pops = [];
function closePops(to = 0) { while (pops.length > to) pops.pop().shut(); }
function pop(anchor, body, { className = "", side = "below", width, onclose, label, passive = false, over = pops.length, sheet = true } = {}) {
  closePops(over);
  const had = document.activeElement;
  const asSheet = sheet && !passive && phone();
  const box = el("div", { className: `pop ${className}${asSheet ? " sheet" : ""}`, role: "dialog", ariaLabel: label ?? "Menu", style: width ? { "--w": `${width}px` } : {} }, asSheet ? el("div", { className: "sheet-bar", ariaHidden: "true" }) : null, body);
  const veil = asSheet ? el("div", { className: "sheet-veil", onpointerdown: (e) => { e.preventDefault(); closePops(over); } }) : null;
  if (veil) document.body.append(veil);
  document.body.append(box);
  const place = () => {
    if (asSheet) return;
    const r = typeof anchor === "function" ? anchor() : anchor instanceof Element ? anchor.getBoundingClientRect() : anchor;
    box.style.maxHeight = "";
    const w = box.offsetWidth, h = box.offsetHeight, H = innerHeight - 8, W = innerWidth - 8;
    let x, y;
    if (side === "right") { x = r.right + 2; if (x + w > W) x = Math.max(8, r.left - w - 2); y = Math.min(r.top - 6, H - h); }
    else {
      x = side === "end" ? r.right - w : r.left; y = r.bottom + 4;
      if (y + h > H) { if (r.top - 4 - h > 8) y = r.top - 4 - h; else if (H - r.bottom < 220 && r.top > H - r.bottom) { box.style.maxHeight = `${r.top - 12}px`; y = Math.max(8, r.top - 4 - box.offsetHeight); } else box.style.maxHeight = `${H - y}px`; }
    }
    box.style.left = `${clamp(x, 8, Math.max(8, W - w))}px`;
    box.style.top = `${Math.max(8, y)}px`;
  };
  const me = { box, place, passive, shut() { box.remove(); veil?.remove(); onclose?.(); if (!passive && had?.isConnected && (document.activeElement === document.body || !document.activeElement)) had.focus({ preventScroll: true }); } };
  me.close = () => { const i = pops.indexOf(me); if (i >= 0) closePops(i); };
  pops.push(me);
  place();
  if (asSheet) { box.tabIndex = -1; (box.querySelector(".menu") ?? box).focus({ preventScroll: true }); } else if (!passive) (box.querySelector("[data-first]") ?? box.querySelector("input, textarea, [tabindex='0']") ?? box).focus?.({ preventScroll: true });
  return me;
}
addEventListener("pointerdown", (e) => {
  if (!pops.length || e.target.closest?.(".sheet-veil")) return;
  const at = pops.findIndex((p) => p.box.contains(e.target));
  closePops(at + 1);
}, true);
addEventListener("resize", () => pops.forEach((p) => p.place()));

// A menu: { label, icon, hint, words, sub, on, check, danger, run, stay, head, line, node, color }.
// `items` is a list or a function of what is typed. Arrows, Enter, Right for a
// submenu, Escape; typing finds, where there is a field
function menu(anchor, items, { find, width = 240, passive = false, label = "Menu", side, className = "", onclose, over, base, foot, value = "" } = {}) {
  let q = value, at = 0, shown = [], rows = [], sub = null;
  const listEl = el("div", { className: "mlist", role: "menu" });
  const field = find ? el("input", { type: "text", className: "mfind", placeholder: find, ariaLabel: find, value, autocomplete: "off", spellcheck: false, dataset: { first: "1" }, oninput: () => { q = field.value; at = 0; draw(); } }) : null;
  const hit = (it) => { const w = `${it.label} ${it.words ?? ""}`.toLowerCase(); return q.toLowerCase().split(/\s+/).every((x) => w.includes(x)); };
  function list() {
    if (typeof items === "function") return items(q).filter(Boolean);
    const all = items.filter(Boolean);
    if (!q.trim()) return all;
    const found = all.filter((i) => i.label && !i.head && hit(i));
    return found.sort((a, b) => Number(b.label.toLowerCase().startsWith(q.toLowerCase())) - Number(a.label.toLowerCase().startsWith(q.toLowerCase())));
  }
  const pickable = (i) => !i.head && !i.line && !i.node && !i.off;
  function draw() {
    shown = list();
    const can = shown.filter(pickable);
    at = clamp(at, 0, Math.max(0, can.length - 1));
    rows = [];
    listEl.replaceChildren(...shown.map((it) => {
      if (it.head) return el("div", { className: "mhead", text: it.head });
      if (it.line) return el("div", { className: "mline", role: "separator" });
      if (it.node) return it.node;
      const n = rows.length;
      const row = el("button", { type: "button", className: `mi${it.danger ? " danger" : ""}`, role: it.on !== undefined ? "menuitemcheckbox" : "menuitem", tabIndex: -1, disabled: it.off, ariaChecked: it.on !== undefined ? String(Boolean(it.on)) : undefined, ariaHasPopup: it.sub ? "menu" : undefined, title: it.why,
        onpointermove: (e) => { if (e.pointerType === "mouse" && can.indexOf(it) >= 0 && at !== can.indexOf(it)) { at = can.indexOf(it); mark(); if (it.sub && !phone()) openSub(it, row); else closeSub(); } },
        onmousedown: (e) => e.preventDefault(),
        onclick: (e) => { e.stopPropagation(); pick(it, row); } },
      it.glyph ? el("span", { className: "mglyph", text: it.glyph }) : it.swatch ? el("span", { className: `swatch ${it.swatch}`, text: it.letter ?? "" }) : it.icon ? icon(it.icon, 16) : null,
      el("span", { className: "ml" }, it.chip ? el("span", { className: `chip c-${it.chip}`, text: it.label }) : it.label, it.note ? el("small", { text: it.note }) : null),
      it.hint ? el("kbd", { text: keyName(it.hint) }) : null, it.value ? el("span", { className: "mval", text: it.value }) : null,
      it.on !== undefined ? el("span", { className: `sw${it.on ? " on" : ""}` }) : null, it.check ? icon("check", 16) : null,
      it.more ? el("span", { className: "mmore", role: "button", ariaLabel: `Edit ${it.label}`, title: "Edit", onclick: (e) => { e.stopPropagation(); it.more(e.currentTarget, draw); } }, icon("more", 16)) : null,
      it.sub ? el("span", { className: "msub" }, icon("back", 12)) : null);
      if (!it.off) rows.push(row);
      if (n < 0) return null;
      return row;
    }), ...(can.length || shown.some((i) => i.node) ? [] : [el("div", { className: "mnone", text: "Nothing found" })]));
    mark();
    me?.place();
  }
  function mark() { rows.forEach((r, i) => r.classList.toggle("at", i === at)); rows[at]?.scrollIntoView?.({ block: "nearest" }); }
  function closeSub() { if (sub) { sub.p.close(); sub = null; } }
  function openSub(it, row) {
    if (sub?.it === it) return;
    closeSub();
    const mine = pops.indexOf(me.p);
    if (typeof it.sub === "function" && it.sub.custom) { sub = { it, p: it.sub(row, mine + 1) }; return; }
    sub = { it, p: menu(row, it.sub, { side: "right", over: mine + 1, base: base ?? over ?? 0, find: it.find, label: it.label, width: it.width ?? 220, passive: false, onclose: () => { if (sub?.it === it) sub = null; } }).p };
  }
  function pick(it, row) {
    if (it.off) return;
    if (it.sub) { openSub(it, row); return; }
    if (it.stay || it.on !== undefined) { it.run?.(row); draw(); return; }
    closePops(base ?? over ?? 0);
    it.run?.(row);
  }
  function key(e) {
    const can = shown.filter(pickable);
    if (e.key === "ArrowDown" || e.key === "ArrowUp") { at = (at + (e.key === "ArrowDown" ? 1 : -1) + can.length) % Math.max(1, can.length); mark(); }
    else if (e.key === "Enter" || (e.key === "Tab" && passive)) { if (can[at]) pick(can[at], rows[at]); else return false; }
    else if (e.key === "ArrowRight" && can[at]?.sub && !(field && field.selectionStart < field.value.length)) openSub(can[at], rows[at]);
    else if (e.key === "ArrowLeft" && side === "right" && !(field && field.value)) me.p.close();
    else if (e.key === "Escape") me.p.close();
    else return false;
    e.preventDefault(); e.stopPropagation();
    return true;
  }
  const wrap = el("div", { className: "menu", tabIndex: 0, onkeydown: key }, field, listEl, foot ?? null);
  let me = null;
  draw();
  const p = pop(anchor, wrap, { className: `pmenu ${className}`, width, passive, label, side, onclose, over });
  me = { p, key, place: p.place, draw, close: p.close, find(t) { q = t; at = 0; draw(); return shown.some(pickable); } };
  p.place();
  return me;
}

// ---- dragging: a mouse after 4 px, a finger after resting a moment ----
let justDragged = false;
function drag(e, { start, move, end, cancel, scroller, hold = 320 }) {
  if (e.button > 0) return;
  const touch = e.pointerType === "touch";
  const from = { x: e.clientX, y: e.clientY };
  let on = false, last = e, timer = null, loop = 0;
  const begin = () => {
    if (start && start(last, from) === false) { stop(); return; }
    on = true;
    document.body.classList.add("dragging");
    getSelection().removeAllRanges();
    const tick = () => {
      if (!on) return;
      const s = typeof scroller === "function" ? scroller() : scroller;
      if (s) {
        const r = s.getBoundingClientRect(), y = last.clientY, x = last.clientX;
        const dy = y < r.top + 50 ? (y - r.top - 50) / 4 : y > r.bottom - 50 ? (y - r.bottom + 50) / 4 : 0;
        const dx = x < r.left + 30 ? -6 : x > r.right - 30 ? 6 : 0;
        if (dy || dx) { s.scrollBy(dx, dy); move?.(last, from); }
      }
      loop = requestAnimationFrame(tick);
    };
    tick();
  };
  const onmove = (m) => {
    last = m;
    if (!on) {
      const far = Math.hypot(m.clientX - from.x, m.clientY - from.y);
      if (touch) { if (far > 8) stop(); return; }
      if (far < 4) return;
      begin();
    }
    if (on) { m.preventDefault(); move?.(m, from); }
  };
  const onup = (u) => { const was = on; stop(); if (was) { justDragged = true; setTimeout(() => { justDragged = false; }, 0); end?.(u, from); } };
  const onkey = (k) => { if (k.key === "Escape" && on) { k.preventDefault(); k.stopPropagation(); stop(); cancel?.(); } };
  const oncancel = () => { const was = on; stop(); if (was) cancel?.(); };
  const still = (t) => { if (on) t.preventDefault(); };
  function stop() {
    on = false; clearTimeout(timer); cancelAnimationFrame(loop);
    document.body.classList.remove("dragging");
    removeEventListener("pointermove", onmove); removeEventListener("pointerup", onup); removeEventListener("pointercancel", oncancel);
    removeEventListener("keydown", onkey, true); removeEventListener("touchmove", still);
  }
  addEventListener("pointermove", onmove); addEventListener("pointerup", onup); addEventListener("pointercancel", oncancel);
  addEventListener("keydown", onkey, true); addEventListener("touchmove", still, { passive: false });
  if (touch) timer = setTimeout(() => { navigator.vibrate?.(8); begin(); }, hold);
}
addEventListener("click", (e) => { if (justDragged) { e.preventDefault(); e.stopPropagation(); } }, true);
function ghost(text, e) {
  const g = el("div", { className: "ghost", text });
  document.body.append(g);
  const to = (m) => { g.style.transform = `translate(${m.clientX + 12}px, ${m.clientY + 8}px)`; };
  to(e);
  return { to, gone: () => g.remove() };
}

let toastTimer = 0;
function toast(text, act, run) {
  $(".toast")?.remove();
  clearTimeout(toastTimer);
  document.body.append(el("div", { className: "toast", role: "status" }, el("span", { text }), act ? el("button", { type: "button", text: act, onclick: () => { $(".toast")?.remove(); run(); } }) : null));
  toastTimer = setTimeout(() => $(".toast")?.remove(), 6000);
}

// ---- undo: every change says how it is taken back ----
const undoStack = [], redoStack = [];
function did(undo, redo, tag) {
  const last = undoStack.at(-1), now = Date.now();
  if (tag && last?.tag === tag && now - last.at < 700) { last.redo = redo; last.at = now; return; }
  undoStack.push({ undo, redo, tag, at: now });
  if (undoStack.length > 300) undoStack.shift();
  redoStack.length = 0;
}
function undoLast() { const u = undoStack.pop(); if (!u) return; u.undo(); redoStack.push(u); }
function redoLast() { const u = redoStack.pop(); if (!u) return; u.redo(); undoStack.push({ ...u, tag: null }); }

// ---- days: "2026-12-24", never a time zone ----
const DAY = 864e5;
const TODAY = "2026-12-24";
const toMs = (d) => Date.parse(`${d}T00:00:00Z`);
const toDay = (ms) => new Date(ms).toISOString().slice(0, 10);
const addDays = (d, n) => toDay(toMs(d) + n * DAY);
const daysTo = (a, b) => Math.round((toMs(b) - toMs(a)) / DAY);
function sayDay(d, { near = true, year } = {}) {
  if (near) { const n = daysTo(TODAY, d); if (n === 0) return "Today"; if (n === 1) return "Tomorrow"; if (n === -1) return "Yesterday"; }
  return new Date(toMs(d)).toLocaleDateString("en-GB", { day: "numeric", month: "short", year: year || d.slice(0, 4) !== TODAY.slice(0, 4) ? "numeric" : undefined, timeZone: "UTC" });
}
const sayDate = (v, o) => (!v?.a ? "" : `${v.b && v.b !== v.a && v.b.slice(0, 4) === v.a.slice(0, 4) ? sayDay(v.a, o).replace(/ \d{4}$/, "") : sayDay(v.a, o)}${v.t ? ` ${v.t}` : ""}${v.b && v.b !== v.a ? ` → ${sayDay(v.b, o)}` : ""}`);
const ago = (min) => (min < 1 ? "just now" : min < 60 ? `${Math.round(min)} min ago` : min < 1440 ? `${Math.round(min / 60)} h ago` : `${Math.round(min / 1440)} d ago`);
// "tomorrow", "next friday", "12 jan", "3/1", "2027-01-04"
function readDay(t) {
  t = t.trim().toLowerCase();
  if (!t) return null;
  if ("today".startsWith(t) && t.length > 1) return TODAY;
  if ("tomorrow".startsWith(t) && t.length > 2) return addDays(TODAY, 1);
  if ("yesterday".startsWith(t) && t.length > 1) return addDays(TODAY, -1);
  if (/^\d{4}-\d\d-\d\d$/.test(t) && !Number.isNaN(toMs(t))) return t;
  const wd = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
  const w = /^(next )?([a-z]{3,})$/.exec(t);
  const i = w ? wd.findIndex((x) => x.startsWith(w[2])) : -1;
  if (i >= 0) return addDays(TODAY, ((i - new Date(toMs(TODAY)).getUTCDay() + 6) % 7) + 1);
  const m = /^(\d{1,2})[ ./]([a-z]{3,}|\d{1,2})\.?(?:[ ./](\d{4}))?$/.exec(t);
  if (m) {
    const mo = /\d/.test(m[2]) ? Number(m[2]) : ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"].indexOf(m[2].slice(0, 3)) + 1;
    if (mo < 1 || mo > 12) return null;
    const of = (y) => `${y}-${String(mo).padStart(2, "0")}-${m[1].padStart(2, "0")}`;
    let d = of(m[3] ?? TODAY.slice(0, 4));
    if (Number.isNaN(toMs(d)) || toDay(toMs(d)) !== d) return null;
    if (!m[3] && d < addDays(TODAY, -30)) d = of(Number(TODAY.slice(0, 4)) + 1);
    return d;
  }
  return null;
}

// a month to pick a day from; a second day makes a stretch
function dayPicker(anchor, value, put, opts = {}) {
  let v = { ...(value ?? {}) }, month = (v.a ?? TODAY).slice(0, 7), span = Boolean(v.b);
  const box = el("div", { className: "dpick" });
  const set = (n) => { v = n; put(v.a ? v : null); draw(); };
  const field = (k) => el("input", { type: "text", value: v[k] ? sayDay(v[k], { near: false, year: true }) : "", placeholder: k === "a" ? "Date" : "End", ariaLabel: k === "a" ? "Date" : "End date", dataset: k === "a" ? { first: "1" } : {},
    onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); const d = readDay(e.target.value); if (d) { month = d.slice(0, 7); set({ ...v, [k]: d }); closePops(pops.indexOf(p)); opts.done?.(); } } } });
  const time = () => el("input", { type: "text", className: "ttime", value: v.t ?? "", placeholder: "09:00", ariaLabel: "Time", onchange: (e) => { const m = /^(\d{1,2})[:.]?(\d\d)?$/.exec(e.target.value.trim()); set({ ...v, t: m && m[1] < 24 ? `${m[1].padStart(2, "0")}:${m[2] ?? "00"}` : undefined }); } });
  function draw() {
    const [y, m] = month.split("-").map(Number);
    const first = `${month}-01`, lead = (new Date(toMs(first)).getUTCDay() + 6) % 7;
    const step = (n) => () => { month = toDay(Date.UTC(y, m - 1 + n, 1)).slice(0, 7); draw(); };
    const start = addDays(first, -lead);
    box.replaceChildren(
      el("div", { className: "dfields" }, field("a"), span ? field("b") : null, v.t !== undefined ? time() : null),
      el("div", { className: "dhead" }, el("b", { text: new Date(toMs(first)).toLocaleDateString("en-GB", { month: "long", year: "numeric", timeZone: "UTC" }) }),
        el("button", { type: "button", className: "tbtn", text: "Today", onclick: () => { month = TODAY.slice(0, 7); draw(); } }), btn("back", "Previous month", step(-1)), btn("back", "Next month", step(1), { className: "ib flip" })),
      el("div", { className: "dgrid" }, ...["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"].map((d) => el("i", { text: d })),
        ...Array.from({ length: 42 }, (_, i) => addDays(start, i)).map((d) => el("button", { type: "button", text: String(Number(d.slice(8))), ariaLabel: d,
          className: [d.slice(0, 7) !== month ? "out" : "", d === TODAY ? "now" : "", d === v.a || d === v.b ? "on" : "", v.b && d > v.a && d < v.b ? "in" : ""].join(" "),
          onclick: () => {
            if (span && v.a && !v.b && d > v.a) set({ ...v, b: d });
            else if (span) set({ ...v, a: d, b: undefined });
            else { set({ ...v, a: d }); closePops(pops.indexOf(p)); opts.done?.(); }
          } }))),
      el("div", { className: "mline" }),
      el("button", { type: "button", className: "mi", onclick: () => { span = !span; set({ ...v, b: span && v.a ? addDays(v.a, 1) : undefined }); } }, el("span", { className: "ml", text: "End date" }), el("span", { className: `sw${span ? " on" : ""}` })),
      el("button", { type: "button", className: "mi", onclick: () => set({ ...v, a: v.a ?? TODAY, t: v.t === undefined ? "09:00" : undefined }) }, el("span", { className: "ml", text: "Time" }), el("span", { className: `sw${v.t !== undefined ? " on" : ""}` })),
      el("button", { type: "button", className: "mi", onclick: () => { v = {}; put(null); closePops(pops.indexOf(p)); } }, el("span", { className: "ml", text: "Clear" })));
  }
  draw();
  const p = pop(anchor, box, { width: 268, label: "Date", over: opts.over ?? pops.length, onclose: opts.onclose });
  return p;
}

const EMOJI = `😀 grin smile happy|😂 laugh joy|🙂 smile|😍 love eyes|🤔 think|😴 sleep|😎 cool sun|🥳 party|😢 sad cry|👍 yes thumb good|👎 no thumb bad|👏 clap|🙏 thanks please|💪 strong|👋 hello wave|❤️ heart love red|💙 heart blue|💚 heart green|⭐ star|✨ sparkle new|🔥 fire hot|💡 idea light bulb|⚠️ warning careful|❗ important|❓ question|✅ done check|❌ no cross|📌 pin|📎 clip|🔗 link|📝 note memo write|📄 page document|📚 books reading library|📖 book open|📅 calendar date|🗓️ calendar plan|⏰ alarm clock time|⏳ wait hourglass|📦 box parcel inventory|🧾 receipt bill|💰 money cost budget|💳 card pay|📈 chart up|📊 chart bars|🔍 search find|🔒 lock|🔑 key|🛠️ tools build repair|🔨 hammer|🪚 saw|🧰 toolbox|🪛 screwdriver|🎨 paint art colour|🖌️ brush paint|🧱 brick wall|🪟 window|🚪 door|🛋️ sofa living|🛏️ bed bedroom|🚿 shower bath|🛁 bath|🚽 toilet|🍳 kitchen cook egg|🍽️ dinner plate|🥘 stew food|🍝 pasta|🍞 bread|🥗 salad|🍕 pizza|🍰 cake|☕ coffee|🍵 tea|🍷 wine|🍎 apple fruit|🥕 carrot|🌱 plant seedling garden|🌳 tree|🌻 flower sun|🌧️ rain|☀️ sun|❄️ snow winter|🌍 earth world|🏠 home house|🏡 house garden|🏢 office work|🏫 school|🏥 hospital health|✈️ plane trip travel|🚆 train|🚗 car|🚲 bike|⛵ boat sail|🏖️ beach holiday|⛰️ mountain hike|🏕️ camp tent|🗺️ map|🧳 luggage trip|🎒 bag school|🎁 gift present|🎂 birthday cake|🎉 party celebrate|🎄 christmas tree|🎬 film movie|🎵 music|🎸 guitar|🎮 game|🎲 dice game|⚽ football|🏃 run|🧘 yoga calm|🐶 dog|🐱 cat|🐟 fish|🐝 bee|👶 baby|👨‍👩‍👧 family|💻 laptop computer|📱 phone|🖨️ printer|📷 camera photo|🔋 battery|💾 save disk|🚀 rocket launch|🏁 finish|🎯 target goal|🧠 brain|💊 medicine`.split("|").map((x) => { const i = x.indexOf(" "); return [x.slice(0, i), x.slice(i + 1)]; });
function emojiPicker(anchor, put, { remove, over } = {}) {
  const grid = el("div", { className: "egrid" });
  const draw = (q = "") => { const hits = EMOJI.filter(([, w]) => w.includes(q.toLowerCase().trim())); grid.replaceChildren(...(hits.length ? hits.map(([g, w]) => el("button", { type: "button", text: g, title: w, ariaLabel: w, onclick: () => { p.close(); put(g); } })) : [el("div", { className: "mnone", text: "Nothing found" })])); };
  const f = el("input", { type: "text", className: "mfind", placeholder: "Find an emoji", ariaLabel: "Find an emoji", dataset: { first: "1" }, oninput: () => draw(f.value), onkeydown: (e) => { if (e.key === "Enter") { e.preventDefault(); grid.querySelector("button")?.click(); } } });
  draw();
  const p = pop(anchor, el("div", { className: "epick" }, el("div", { className: "erow" }, f,
    btn("turn", "Any", () => { p.close(); put(EMOJI[Math.floor(Math.random() * EMOJI.length)][0]); }), remove ? btn("trash", "Remove", () => { p.close(); remove(); }) : null), grid), { width: 324, label: "Emoji", over });
  return p;
}
