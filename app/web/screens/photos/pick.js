// Putting photos in albums from anywhere (photos.md, A person's own
// albums): the list to choose one from, selecting in the timeline, and
// dragging onto an album
"use strict";

import "../../kit/button.js";
import "../../kit/field.js";
import "./parts.js";
import { iconButton } from "../../shared/photo/parts.js";
import { el, icon } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { invoke, toast, fail } from "../../app.js";
import { month, saidUnkept } from "./photos.js";
import { spaceList } from "../../space.js";

const ask = (action) => invoke("photos", { action });
export const UNTITLED = "New album";
export const newId = () => [...crypto.getRandomValues(new Uint8Array(16))].map((b) => b.toString(16).padStart(2, "0")).join("");

// the libraries of the person's families, their albums and the shared ones, as targets
async function targets() {
  const [mine, shared, libraries] = await Promise.all([ask({ do: "albums" }), ask({ do: "sharedList" }).catch(() => []), // no box in reach: your own albums are still offered
    Promise.all(spaceList().filter((s) => s.id && s.sections.includes("photos")).map((s) =>
      ask({ do: "sharedFamily", org: s.id }).then((l) => (l.view?.canAdd === false ? null : { key: l.album, name: `${s.title} library`, own: false }), () => null)))]); // a library this device cannot say anything of is not offered
  return [...libraries.filter(Boolean), ...mine.map((a) => ({ key: a.id, name: a.name, own: true })),
    ...shared.filter((a) => !a.family).map((a) => ({ key: a.album, name: a.name, own: false }))];
}

// Whether all of them are in the shared album now. Its members would see what
// is blurred here, so nothing is added before the person has said so. The
// album as it is then; false when the person said no
export async function addShared(album, ids) {
  let whole = false, said;
  for (let i = 0; i < ids.length; i += 1000) {
    const add = () => ask({ do: "sharedAdd", album, ids: ids.slice(i, i + 1000), ...(whole ? { whole } : {}) });
    said = await add();
    if (said?.blurred) {
      whole = await new Promise((answer) => confirmPopup({ title: "Add without the blur?", danger: false,
        text: said.blurred === 1 ? "One of these photos has a blur. The album would show the whole photo, without the blur." : `${said.blurred} of these photos have a blur. The album would show the whole photos, without the blur.`,
        yes: "Add without the blur", onyes: () => answer(true), onclose: () => answer(false) }));
      if (!whole) return false;
      said = await add();
    }
    saidUnkept(said);
  }
  return said;
}

// `to` null makes a new album
export async function addTo(to, ids, name = UNTITLED) {
  if (!to) {
    to = { key: newId(), name: name || UNTITLED, own: true };
    await ask({ do: "albumNew", album: to.key, name: to.name });
  }
  if (to.own) for (let i = 0; i < ids.length; i += 1000) await ask({ do: "albumAdd", album: to.key, ids: ids.slice(i, i + 1000) });
  else if (await addShared(to.key, ids) === false) return false;
  toast(`Added to ${to.name}`);
  return true;
}

export function chooseAlbum(ids, done) {
  let all = [];
  const list = el("div", { className: "ph-choose" });
  const search = el("c-field", { label: "Search or name a new album" });
  const put = async (to) => {
    try { if (await addTo(to, ids, search.value.trim())) { p.close(); done(); } } catch (e) { fail(e); }
  };
  const draw = () => {
    const typed = search.value.trim().toLowerCase();
    list.replaceChildren(
      el("c-button", { label: "New album", icon: "plus", variant: "secondary", full: true, onclick: () => put(null) }),
      ...all.filter((a) => a.name.toLowerCase().includes(typed)).map((a) =>
        el("c-button", { label: a.name, variant: "quiet", full: true, icon: a.own ? "photos" : "team", onclick: () => put(a) })));
  };
  search.addEventListener("input", draw);
  const p = popup({ title: "Add to album", className: "small", body: el("div", { className: "ph-choose-body" }, search, list) });
  draw();
  targets().then((t) => { all = t; draw(); }, fail);
}

export function edgeScroll(box, y) {
  const r = box.getBoundingClientRect();
  if (y < r.top + 56) box.scrollBy(0, -14);
  else if (y > r.bottom - 56) box.scrollBy(0, 14);
}

// the albums shown while photos are dragged; returns what was dropped on
function dropStrip() {
  const strip = el("div", { className: "ph-drop" });
  const chip = (to, text) => {
    const c = el("div", { className: "ph-drop-to" }, icon(to ? "photos" : "plus", 16), el("span", { text }));
    c.to = to;
    return c;
  };
  strip.append(chip(null, "New album"));
  targets().then((t) => strip.append(...t.map((a) => chip(a, a.name))), fail);
  const count = el("span", { className: "ph-drag-count" });
  (document.getElementById("view") ?? document.body).append(strip, count);
  let over = null;
  return {
    move(e, n) {
      count.textContent = String(n);
      count.style.translate = `${e.clientX + 12}px ${e.clientY + 12}px`;
      over = document.elementFromPoint(e.clientX, e.clientY)?.closest(".ph-drop-to") ?? null;
      for (const c of strip.children) c.classList.toggle("over", c === over);
    },
    end() { strip.remove(); count.remove(); return over; },
  };
}

// Selecting in the timeline: a click takes a photo, shift a run from the
// last, a drag paints; a held finger starts it on a phone. Picked photos,
// or one dragged while not selecting, can be dropped on an album
export function librarySelect({ scroller, head, view, months }) {
  const chosen = new Set();
  let on = false, last = null, press = null, hold = 0, strip = null, swallow = false, asked = 0;
  const tiles = () => scroller.querySelectorAll(".ph-tile");
  const count = el("h2");
  const add = el("c-button", { label: "Add to album", size: "small", onclick: () => chooseAlbum([...chosen], () => start(false)) });
  const correct = { done: () => start(false) };
  const date = el("c-button", { label: "Details", size: "small", variant: "secondary", onclick: () => import("../../kit/menu.js").then(({ menu }) => menu(date, [
    { label: "Date", onpick: () => import("./dates.js").then((m) => m.correctDates([...chosen], correct), fail) },
    { label: "Place", onpick: () => import("./places.js").then((m) => m.correctPlaces([...chosen], correct), fail) }], { label: "Details" }), fail) });
  const bar = el("div", { className: "ph-head ph-pick-bar", hidden: true },
    iconButton("Done", "x", () => start(false), { className: "ph-plain" }), count, el("span", { className: "grow" }), date, add);
  const toggle = el("c-button", { label: "Select", size: "small", variant: "secondary", onclick: () => start(true) });
  head.after(bar);
  const mark = (t) => {
    const picked = chosen.has(t.dataset.id);
    t.classList.toggle("picked", picked);
    if (on) t.ariaPressed = String(picked); else t.removeAttribute("aria-pressed");
  };
  function show() {
    for (const t of tiles()) mark(t);
    count.textContent = `${chosen.size} selected`;
    add.disabled = date.disabled = !chosen.size;
  }
  function start(want) {
    on = want;
    if (!on) { chosen.clear(); last = null; asked++; }
    scroller.classList.toggle("ph-selecting", on);
    head.hidden = on;
    bar.hidden = !on;
    show();
  }
  // every id from one tile to another, months not on screen included
  async function between(a, b) {
    const all = months();
    const [x, y] = [all.findIndex((m) => m.month === a.month), all.findIndex((m) => m.month === b.month)].sort((p, q) => p - q);
    const ids = [];
    for (const m of all.slice(x, y + 1)) ids.push(...(await month(view, m.month, m.count)).map((e) => e.id));
    const [i, j] = [ids.indexOf(a.id), ids.indexOf(b.id)].sort((p, q) => p - q);
    return i < 0 ? [] : ids.slice(i, j + 1);
  }
  async function run(from, to, take, before) {
    const n = ++asked;
    const ids = await between(from, to);
    if (n !== asked) return;
    chosen.clear();
    for (const id of before) chosen.add(id);
    for (const id of ids) if (take) chosen.add(id); else chosen.delete(id);
    show();
  }
  const at = (t) => ({ id: t.dataset.id, month: Number(t.dataset.month) });
  const under = (e) => document.elementFromPoint(e.clientX, e.clientY)?.closest(".ph-tile");

  scroller.addEventListener("pointerdown", (e) => {
    const t = e.target.closest(".ph-tile");
    swallow = false;
    if (!t || e.button !== 0 || e.shiftKey) return;
    press = { from: at(t), x: e.clientX, y: e.clientY, touch: e.pointerType !== "mouse", paint: null, carry: null };
    if (press.touch) hold = setTimeout(() => {
      if (!press) return;
      if (!on) start(true);
      press.paint = { before: new Set(chosen), take: !chosen.has(press.from.id) };
      swallow = true;
      run(press.from, press.from, press.paint.take, press.paint.before);
    }, 350);
  });
  const move = (e) => {
    if (!press) return;
    const far = Math.hypot(e.clientX - press.x, e.clientY - press.y) > 8;
    if (!press.paint && !press.carry) {
      if (!far) return;
      if (press.touch) { clearTimeout(hold); press = null; return; }
      if (on && !chosen.has(press.from.id)) press.paint = { before: new Set(chosen), take: true };
      else {
        press.carry = on ? [...chosen] : [press.from.id];
        strip = dropStrip();
      }
      swallow = true;
    }
    if (press.carry) return strip.move(e, press.carry.length);
    edgeScroll(scroller, e.clientY);
    const t = under(e);
    if (t) { last = at(t); run(press.from, last, press.paint.take, press.paint.before); }
  };
  const end = (e) => {
    clearTimeout(hold);
    const was = press;
    press = null;
    if (!strip) return;
    const over = strip.end();
    strip = null;
    if (over && e.type === "pointerup") addTo(over.to, was.carry).then((all) => { if (all) start(false); }, fail);
  };
  document.addEventListener("pointermove", move);
  document.addEventListener("pointerup", end);
  document.addEventListener("pointercancel", end);
  scroller.addEventListener("touchmove", (e) => { if (press?.paint) e.preventDefault(); }, { passive: false });
  scroller.addEventListener("dragstart", (e) => e.preventDefault());

  return {
    button: toggle,
    // a tile as it comes into the page
    tile(t, m) { t.dataset.month = String(m); mark(t); },
    // true when the click was for selecting, not for opening the photo
    click(t, e) {
      if (swallow) { swallow = false; return true; }
      if (!on && !e.shiftKey && !e.ctrlKey && !e.metaKey) return false;
      const now = at(t);
      if (!on) start(true);
      if (e.shiftKey && last) run(last, now, true, new Set(chosen));
      else if (chosen.has(now.id)) chosen.delete(now.id);
      else chosen.add(now.id);
      last = now;
      show();
      return true;
    },
    leave() {
      clearTimeout(hold);
      strip?.end();
      document.removeEventListener("pointermove", move);
      document.removeEventListener("pointerup", end);
      document.removeEventListener("pointercancel", end);
    },
  };
}
