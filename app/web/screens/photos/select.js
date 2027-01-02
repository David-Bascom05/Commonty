// Selecting in the grid (docs/design/photos-everyday.md). The ring at a
// tile's corner takes it, shift a run from the last, a drag paints, Ctrl and
// A takes all, Space the tile with the focus; a held finger starts it on a
// phone. Picked photos, or one dragged while not selecting, can be dropped on
// an album. What can be done with them stands in the head, on a phone at the
// foot.
"use strict";

import { handheld } from "../../kit/handheld.js";
import "../../kit/button.js";
import { iconButton } from "../../shared/photo/parts.js";
import { adopt } from "../../kit/style.js";
import { el } from "../../kit/dom.js";
import { fail } from "../../app.js";
import { month, hiddenView, again } from "./photos.js";
import { every, stays } from "./leaves.js";
import { share, shares } from "./share.js";
import { chooseAlbum, addTo, dropStrip, edgeScroll } from "./pick.js";
import { many } from "./many.js";
import { onPhone } from "./phone.js";
import { SURE } from "./said.js";
import { actsFor, fits, said } from "./acts.js";
import { opensMenu } from "./rightclick.js";

adopt("photos-select", `
/* as high as the head it stands in for: the grid stays where it is */
.ph-many { position: relative; margin: -6px 28px -6px 0; padding: 4px 6px 4px 8px; border-radius: var(--r-md); background: var(--navy); }
.ph-main .ph-many .ph-act { color: #fff; } .ph-main .ph-many .ph-act:hover { background: rgba(255, 255, 255, .12); }
.ph-many h2 { font-size: 16px; font-weight: 600; font-variant-numeric: tabular-nums; }
.ph-many-acts { display: flex; align-items: center; gap: 4px; }
/* the ring of a tile the mouse is on (a phone's finger is on none: select.js) */
.ph-mouse .ph-tile:not(.none, .picked):hover::after, .ph-tile:not(.picked):focus-visible::after { content: ""; position: absolute; left: 8px; top: 8px; width: 24px; height: 24px; border: 2px solid #fff; border-radius: 50%; background: rgba(15, 31, 51, .3); box-sizing: border-box; }
.ph-day-ring { position: absolute; z-index: 1; left: 0; top: 50%; translate: 0 -50%; width: 20px; height: 20px; margin: 0; padding: 0; border: 2px solid var(--ink-4); border-radius: 50%; background: none; color: #fff; font-weight: 700; font-size: 12px; line-height: 1; cursor: pointer; opacity: 0; }
/* the heading moves over for its ring */
.ph-date > span { transition: translate .12s; }
.ph-day-ring:focus-visible, .ph-selecting .ph-day-ring, .ph-mouse .ph-date:hover .ph-day-ring { opacity: 1; }
/* (no sibling or universal selectors here: each slowed every tile's styling) */
.ph-date:focus-within > span, .ph-selecting .ph-date > span, .ph-mouse .ph-date:hover > span { translate: 28px 0; }
.ph-day-ring[aria-pressed=true] { border-color: var(--green); background: var(--green); } .ph-day-ring[aria-pressed=true]::after { content: "✓"; }
@media (prefers-reduced-motion: reduce) { .ph-date > span { transition: none; } }
/* picked: the photo a little smaller in its place */
.ph-selecting .ph-tile.picked { background: var(--picked); }
.ph-selecting .ph-tile.picked > :is(canvas, img) { transform: scale(.88); border-radius: 4px; }
@media (max-width: 720px) { .ph-main .ph-many.ph-head { margin-right: 0; flex-wrap: wrap; } }
@media (pointer: coarse) and (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px) {
  .ph-many-acts { position: fixed; inset: auto 0 0; z-index: 20; justify-content: space-around; gap: 0; padding: 8px 12px calc(8px + env(safe-area-inset-bottom, 0px)); background: var(--navy); }
  .ph-page:has(.ph-many:not([hidden])) .ph-box { margin-bottom: 60px; } /* the page itself ends above the safe area */
}
`);

// so near a tile's top left corner is on its ring
const RING = 42;

// `view()` and `months()` as the grid has them now; `save(ids)` saves
// them; `leave(entries)` takes them out of the grid at once
export function selecting({ scroller, head, view, months, save, leave }) {
  const chosen = new Map(); // id -> its entry, in the order they were taken
  let on = false, last = null, press = null, hold = 0, strip = null, swallow = false, asked = 0, finger = false, busy = false;
  const tiles = () => scroller.querySelectorAll(".ph-tile");
  const count = el("h2", { role: "status" });
  const acts = el("span", { className: "ph-many-acts", role: "toolbar", ariaLabel: "Selected photos" });
  const bar = el("div", { className: "ph-head ph-pick-bar ph-many c-dark", hidden: true },
    iconButton("Done", "x", () => start(false), { key: "Esc" }), count,
    el("c-button", { label: "Select all", size: "small", variant: "quiet", onclick: () => all() }), el("span", { className: "grow" }), acts);
  const toggle = el("c-button", { label: "Select", size: "small", variant: "secondary", onclick: () => start(true) });
  head.after(bar);

  // (a closed series is all of its photos)
  const ids = () => every([...chosen.values()]);
  // done to all of them, and the selecting ends with it
  const does = async (what, more = {}) => { if (!busy && chosen.size) await put(what, more); };
  const put = async (what, more) => {
    const these = ids(), v = view();
    busy = true;
    draw();
    // those that are not in this view any more are gone with the press
    let gone;
    const taken = () => { gone?.done(); again(); };
    if (!stays(what, v, more.on)) {
      try { gone = await leave([...chosen.values()]); } catch (e) { busy = false; fail(e); draw(); return; }
      start(false);
    }
    const did = await many(what, these, { ...more, undoing: () => gone?.back(), undone: taken, still: taken, told: (n) => { if (n) count.textContent = `${n.toLocaleString()} of ${these.length.toLocaleString()}`; } });
    busy = false;
    gone?.done();
    if (!gone) start(false); else draw();
    // as the device has it, and what it could not do there again
    if (did.length || gone) again();
  };
  const loved = () => chosen.size > 0 && [...chosen.values()].every((e) => e.flags & 1);
  const act = (label, icon, onclick, keys) => el("c-iconbutton", { label, icon, size: "large", keys, onclick });
  // what the other parts of Photos add (acts.js): buttons of their own, and More
  async function added(a) {
    if (busy || !fits(a, ids().length)) return;
    busy = true;
    draw();
    let done = false;
    try { done = await a.does({ ids: ids(), entries: [...chosen.values()], view: view(), at: scroller.scrollTop, move: async (what, more = {}) => { await put(what, more); return false; }, done: () => start(false) }) !== false; } catch (e) { fail(e); }
    busy = false;
    if (done) start(false); else draw();
  }
  // `less`: our own that are under More too. Where the page is narrow the
  // others' are there as well: Move to Trash stood outside the bar
  function others(less = []) {
    const all = actsFor(view()), own = all.filter((a) => a.bar && !handheld() && scroller.clientWidth > 540), rest = all.filter((a) => !own.includes(a));
    const buttons = own.map((a) => Object.assign(act("", "more", () => added(a)), { act: a }));
    if (!rest.length && !less.length) return buttons;
    const more = act("More", "more", async () => {
      const { menu } = await import("../../kit/menu.js"), of = [...chosen.values()];
      menu(more, [...less, ...rest.map((a) => ({ label: said(a.title, of), icon: said(a.icon, of), disabled: !fits(a, ids().length), onpick: () => added(a) }))], { label: "More" });
    });
    return [...buttons, more];
  }
  // what can be done where these are
  function offered() {
    const v = view();
    if (v === "trash" || v === "hiddenTrash") return [el("c-button", { label: "Restore", icon: "undo", size: "small", onclick: () => does("restore") }), ...others()];
    const saves = onPhone() ? [] : [act("Download", "download", async () => { if (await save(ids())) start(false); })];
    const trash = act("Move to Trash", "trash", () => does("trash"), "Delete");
    if (hiddenView(v)) return [...saves, el("c-button", { label: "Unhide", icon: "lock", size: "small", onclick: () => does("hide", { on: false }) }), ...others(), trash];
    const narrow = handheld(); // no room for them all
    const add = () => chooseAlbum(ids(), () => start(false)), these = () => ({ ids: ids(), entries: [...chosen.values()] });
    return [narrow ? act("Add to album", "plus", add) : el("c-button", { label: "Add to album", icon: "plus", size: "small", onclick: add }),
      ...(shares(these()) ? [act("Share", "invite", () => share(these(), () => start(false)))] : []),
      act("Favourite", "heart", () => does("favourite", { on: !loved() })), ...saves, ...(narrow ? others([{ label: "Hide", icon: "lock", onpick: () => does("hide") }]) : [act("Hide", "lock", () => does("hide")), ...others()]), trash];
  }

  // the right click on a tile: what the bar offers, for it alone, or for all
  // that are taken when it is one of them
  function lines(t) {
    const mine = on && chosen.has(t.entry.id), of = mine ? [...chosen.values()] : [t.entry], them = of.map((e) => e.id), v = view();
    const then = () => { if (mine) start(false); };
    const put = async (what, more = {}) => { const did = await many(what, them, { ...more, undone: again }); if (!did.length) return; then(); again(); };
    const line = (label, icon, onpick) => ({ label, icon, onpick: () => Promise.resolve(onpick()).catch(fail) });
    const open = on ? [] : [line("Open", "photos", () => t.click())];
    const rest = actsFor(v).filter((a) => fits(a, of.length)).map((a) => line(said(a.title, of), said(a.icon, of), async () => { if (await a.does({ ids: them, entries: of, view: v, at: scroller.scrollTop }) !== false) then(); }));
    if (v === "trash" || v === "hiddenTrash") return [...open, line("Restore", "undo", () => put("restore")), ...rest];
    const saves = onPhone() ? [] : [line("Download", "download", async () => { if (await save(them)) then(); })];
    const trash = line("Move to Trash", "trash", () => put("trash"));
    if (hiddenView(v)) return [...open, ...saves, line("Unhide", "lock", () => put("hide", { on: false })), ...rest, trash];
    const these = { ids: them, entries: of }, all = of.every((e) => e.flags & 1);
    return [...open, line("Add to album", "plus", () => chooseAlbum(them, then)), ...(shares(these) ? [line("Share", "invite", () => share(these, then))] : []),
      line(all ? "Take out of Favourites" : "Favourite", "heart", () => put("favourite", { on: !all })), ...saves, line("Hide", "lock", () => put("hide")), ...rest, trash];
  }
  // (a finger that is held selects: no menu then, the window's own neither)
  scroller.addEventListener("contextmenu", (e) => {
    const t = e.target.closest(".ph-tile");
    if (!t?.entry || busy) return;
    if (!finger) press = null;
    opensMenu(e, t, finger ? [] : lines(t));
  });

  // a day's ring: pressed once all of the day is taken
  // (the ring is made as the mouse comes to a day, or as selecting starts: a
  // grid that only scrolls carries none)
  const dayOf = (e) => { if (e.sure > SURE.month) return ""; const d = new Date((e.taken + (e.offset ?? 0) * 60) * 1000); return `${d.getUTCFullYear() * 100 + d.getUTCMonth() + 1}/${e.sure === SURE.month ? 0 : d.getUTCDate()}`; };
  function markDays() {
    const taken = new Map();
    for (const e of chosen.values()) { const d = dayOf(e); taken.set(d, (taken.get(d) ?? 0) + 1); }
    for (const e of scroller.querySelectorAll(".ph-date")) {
      if (on) ring(e);
      const b = e.querySelector(".ph-day-ring");
      if (b) b.ariaPressed = String(on && (taken.get(`${e.day.month}/${e.day.day}`) ?? 0) >= e.day.n);
    }
  }
  function ring(e) {
    if (e.querySelector(".ph-day-ring")) return;
    e.prepend(el("button", { type: "button", className: "ph-day-ring", tabIndex: -1, ariaPressed: "false", ariaLabel: `Select ${e.day.label}`, onclick: () => day(e.day) })); // a tile's ring, for a day: the kit has none
  }
  // the day a tile's photo is of, by the key d
  function dayWith(t) {
    const m = months().find((x) => x.month === Number(t.dataset.month)), is = dayOf(t.entry).split("/")[1];
    let start = 0;
    for (const [d, n] of m?.days ?? []) { if (d && String(d) === is) { day({ month: m.month, count: m.count, start, n }); return; } start += n; }
  }
  // all of a day taken, or let go when it was
  async function day({ month: m, count: n, start: from, n: size }) {
    if (busy) return;
    try {
      const of = (await month(view(), m, n)).slice(from, from + size);
      const whole = of.every((e) => chosen.has(e.id));
      if (!on) start(true);
      for (const e of of) if (whole) chosen.delete(e.id); else chosen.set(e.id, e);
      if (of.length) last = { entry: of.at(-1), month: m };
      draw();
    } catch (e) { fail(e); }
  }
  const mark = (t) => {
    const picked = chosen.has(t.dataset.id);
    t.classList.toggle("picked", picked);
    if (on) t.ariaPressed = String(picked); else t.removeAttribute("aria-pressed");
  };
  function draw() {
    for (const t of tiles()) mark(t);
    markDays();
    const n = ids().length;
    if (!busy) count.textContent = `${n.toLocaleString()} selected`;
    for (const b of acts.children) {
      b.disabled = busy || (b.act ? !fits(b.act, n) : !chosen.size);
      if (b.act) { b.label = said(b.act.title, [...chosen.values()]); b.icon = said(b.act.icon, [...chosen.values()]); }
    }
    const heart = [...acts.children].find((b) => b.icon === "heart" || b.icon === "heart-full");
    if (heart) heart.icon = loved() ? "heart-full" : "heart";
  }
  function start(want) {
    if (want !== on) {
      on = want;
      if (on) acts.replaceChildren(...offered()); else { chosen.clear(); last = null; asked++; }
      scroller.classList.toggle("ph-selecting", on);
      head.hidden = on;
      bar.hidden = !on;
      // the foot is theirs on a phone
      document.documentElement.classList.toggle("monty-away", on && handheld());
    }
    draw();
  }
  const read = async (list) => (await Promise.all(list.map((m) => month(view(), m.month, m.count)))).flat();
  // everything there is in this view
  async function all() {
    const n = ++asked;
    start(true);
    try {
      const every = await read(months());
      if (n !== asked || !on) return;
      for (const e of every) chosen.set(e.id, e);
      draw();
    } catch (e) { fail(e); }
  }
  // every photo from one tile to another, months not on screen included
  async function between(a, b) {
    const list = months();
    const [x, y] = [list.findIndex((m) => m.month === a.month), list.findIndex((m) => m.month === b.month)].sort((p, q) => p - q);
    const entries = x < 0 ? [] : await read(list.slice(x, y + 1));
    const [i, j] = [a, b].map((o) => entries.findIndex((e) => e.id === o.entry.id)).sort((p, q) => p - q);
    return i < 0 ? [] : entries.slice(i, j + 1);
  }
  async function run(from, to, take, before) {
    const n = ++asked;
    let some;
    try { some = await between(from, to); } catch (e) { fail(e); return; }
    if (n !== asked) return;
    chosen.clear();
    for (const [id, e] of before) chosen.set(id, e);
    for (const e of some) if (take) chosen.set(e.id, e); else chosen.delete(e.id);
    draw();
  }
  const at = (t) => ({ entry: t.entry, month: Number(t.dataset.month) });
  const under = (x, y) => { const t = document.elementFromPoint(x, y)?.closest(".ph-tile"); return t?.entry && scroller.contains(t) ? t : null; };

  scroller.addEventListener("pointerdown", (e) => {
    // a second finger: a pinch, which takes nothing
    if (!e.isPrimary) { clearTimeout(hold); if (!press?.paint) press = null; return; }
    const t = e.target.closest(".ph-tile");
    swallow = false;
    finger = e.pointerType === "touch";
    if (!t?.entry || e.button !== 0 || e.shiftKey || busy) return;
    press = { from: at(t), x: e.clientX, y: e.clientY, touch: e.pointerType !== "mouse", ring: !finger && onRing(t, e), paint: null, carry: null };
    if (press.touch) hold = setTimeout(() => {
      if (!press) return;
      if (!on) start(true);
      paints(!chosen.has(press.from.entry.id));
      run(press.from, press.from, press.paint.take, press.paint.before);
    }, 350);
  });
  const onRing = (t, e) => { const r = t.getBoundingClientRect(); return e.clientX - r.left < RING && e.clientY - r.top < RING; };
  // the mouse over the grid: its tiles have rings
  scroller.addEventListener("pointerover", (e) => { if (e.pointerType !== "mouse") return; scroller.classList.add("ph-mouse"); const d = e.target.closest(".ph-date"); if (d) ring(d); });
  // a drag paints; held near an edge it goes on by itself
  let edge = 0;
  const paints = (take) => {
    press.paint = { before: new Map(chosen), take };
    swallow = true;
    const on = () => { if (!press?.paint) return; const was = scroller.scrollTop; edgeScroll(scroller, press.y); if (scroller.scrollTop !== was) to(press.x, press.y); edge = requestAnimationFrame(on); };
    edge = requestAnimationFrame(on);
  };
  const to = (x, y) => {
    const t = under(x, y);
    if (!t || t.entry.id === press.over) return;
    press.over = t.entry.id;
    last = at(t);
    run(press.from, last, press.paint.take, press.paint.before);
  };
  const move = (e) => {
    if (!press) return;
    if (!press.paint && !press.carry) {
      if (Math.hypot(e.clientX - press.x, e.clientY - press.y) <= 8) return;
      if (press.touch) { clearTimeout(hold); press = null; return; }
      // from a ring, or from one not picked while selecting: a run
      if (press.ring || (on && !chosen.has(press.from.entry.id))) { if (!on) start(true); paints(!chosen.has(press.from.entry.id)); }
      else {
        press.carry = on ? ids() : every([press.from.entry]);
        strip = dropStrip();
        swallow = true;
      }
    }
    if (press.carry) return strip.move(e, press.carry.length);
    [press.x, press.y] = [e.clientX, e.clientY];
    to(e.clientX, e.clientY);
  };
  const end = (e) => {
    clearTimeout(hold);
    cancelAnimationFrame(edge);
    const was = press;
    press = null;
    if (!strip) return;
    const over = strip.end();
    strip = null;
    if (over && e.type === "pointerup") addTo(over.to, was.carry).then((done) => { if (done) start(false); }, fail);
  };
  const take = (t, run1) => {
    const now = at(t);
    if (!on) start(true);
    if (run1 && last) run(last, now, true, new Map(chosen));
    else if (chosen.has(now.entry.id)) chosen.delete(now.entry.id);
    else chosen.set(now.entry.id, now.entry);
    last = now;
    draw();
  };
  const keys = (e) => {
    if (e.target.closest?.("input, textarea, select, [contenteditable], .c-veil, [role=menu]") || document.querySelector(".c-veil, [role=menu]:not([hidden])")) return;
    const t = e.target.closest?.(".ph-tile");
    if ((e.ctrlKey || e.metaKey) && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "a") all();
    else if (e.ctrlKey || e.metaKey || e.altKey) return;
    else if (e.key === " " && t?.entry) take(t, e.shiftKey);
    else if (e.key.toLowerCase() === "d" && t?.entry) dayWith(t);
    else if (on && e.key === "Escape") start(false);
    else if (on && e.key === "Delete" && !e.repeat && !["trash", "hiddenTrash"].includes(view())) does("trash");
    else return;
    e.preventDefault();
  };
  document.addEventListener("keydown", keys);
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", end);
  document.addEventListener("pointercancel", end);
  scroller.addEventListener("touchmove", (e) => { if (press?.paint) e.preventDefault(); }, { passive: false });
  scroller.addEventListener("dragstart", (e) => e.preventDefault());

  return {
    button: toggle,
    // a tile as it comes into the page
    tile(t, m, entry) { t.dataset.month = String(m); t.entry = entry; mark(t); },
    // a day's heading as it comes into the page; `d`: its day, where it starts in the month, how many
    date(e, m, count, d, label) { e.day = { month: m, count, label, ...d }; if (on) queueMicrotask(markDays); },
    // true when the click was for selecting, not for opening the photo
    click(t, e) {
      if (swallow) { swallow = false; return true; }
      // a key's click has no place, and a finger sees no ring
      if (!on && !e.shiftKey && !e.ctrlKey && !e.metaKey && !(e.detail && !finger && onRing(t, e))) return false;
      if (!busy) take(t, e.shiftKey);
      return true;
    },
    // another view on this page
    stop: () => start(false),
    leave() {
      clearTimeout(hold);
      cancelAnimationFrame(edge);
      strip?.end();
      document.documentElement.classList.remove("monty-away");
      document.removeEventListener("keydown", keys);
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", end);
      document.removeEventListener("pointercancel", end);
    },
  };
}
