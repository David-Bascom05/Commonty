// Comparing photos (docs/design/photos.md, Similar photos and comparing): one
// large or up to four side by side, all looked at in the same place, one key
// or one swipe for each, group after group; and at the end what goes to Trash,
// which nothing does before it is approved there. It works for any photos:
// groups of them are handed in.
"use strict";

import "../../kit/button.js";
import "../../kit/tabs.js";
import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail, toast, when, size as bytes } from "../../app.js";
import { iconButton as act } from "../../shared/photo/parts.js";
import { look, deep, fitted, called, onPixel, whole, within } from "../../shared/photo/look.js";
import { ready, picture, fitAhead, deepUrl, editOf, noted, forgetMonths, squarePicture, ownThumbs, tileUrl } from "./photos.js";
import { approve as approved, giving, went } from "./approving.js";
import { approval, choosing, differences, freed, placeOf, spared, viewAt } from "./choices.js";
import { groupList } from "./grouplist.js";
import { addAct } from "./acts.js";
import { groupsOf } from "./leaves.js";

addAct({ title: "Compare", icon: "compare", bar: true, least: 2, views: ["timeline", "favourites", "search"],
  does: ({ entries, view, at }) => { go("photoCompare", { groups: groupsOf(entries), back: ["photos", { view, at }] }); } });

// a finger's way across a picture that is not zoomed: -1, 1, or 0 for none
function swiped(dx, dy, ms) {
  if (Math.abs(dx) < 48 || Math.abs(dx) < 1.5 * Math.abs(dy) || ms > 800) return 0;
  return dx < 0 ? 1 : -1;
}
const ask = (what, more = {}) => invoke("photos", { action: { do: what, ...more } });
// a press this long without moving shows the other one in the same place
const HOLD = 220;
// photos one request names (photos_compare.rs)
const AT_ONCE = 1000;
// photos made ready beside those shown
const READY = 4;

// the last ones gone through and not approved: opened again, they are as they
// were left. Gone at a lock, as all that names a photo
let left = null;
export const forgetChoices = () => { left = null; };
const same = (a, b) => a.length === b.length && a.every((g, n) => g.ids.join() === b[n].ids.join());

const words = {
  day: (f) => when(f.taken, false),
  clock: (f) => new Date(f.taken * 1000).toLocaleTimeString([], { hour: "numeric", minute: "2-digit", second: "2-digit" }),
  bytes,
  long: (ms) => `${Math.floor(ms / 60000)}:${String(Math.round(ms / 1000) % 60).padStart(2, "0")}`,
};
const many = (n, one, more) => `${n} ${n === 1 ? one : more}`;

// `groups`: [{ ids, best }]; `back`: [screen, its parameters]
export const photoCompare = {
  frame: "app",
  service: "Photos",
  sub: true,
  render(p) {
    const asIs = left && same(left.was, p.groups) ? left : { was: p.groups, groups: p.groups.map((g) => ({ ...g, ids: [...g.ids] })), facts: new Map(), sharp: new Map(), offs: new Map() };
    left = asIs;
    const { groups, facts, sharp, offs } = asIs;
    const narrow = matchMedia("(max-width: 720px)");
    asIs.choices ??= choosing(groups, p.shows ? p.shows : groups.every((g) => g.ids.length > 2) && narrow.matches ? 1 : 2);
    const { choices } = asIs;
    const close = () => go(...(p.back ?? ["photos", {}]));
    this.back = () => { if (listed) { list(false); return true; } close(); return true; };

    // ---- the page
    const title = el("h2", { className: "ph-cmp-title" });
    const sides = el("c-tabs", { className: "ph-cmp-sides", onchange: (e) => { choices.show(Number(e.detail)); draw(); } });
    const much = el("button", { type: "button", className: "ph-much", title: "100 % (Z)", onclick: () => toggle() }); // the viewer's own, over a picture
    const alone = act("Move together", "link", () => { one = !one; drawBar(); }, { key: "M", className: "ph-cmp-wide" });
    const undo = act("Undo", "undo", () => back(), { key: "U" });
    const small = (label, key, f) => el("c-button", { className: "ph-cmp-wide", label, title: key, size: "small", variant: "secondary", onclick: f });
    const wise = [
      ["Keep best", "B", () => did(() => choices.best((id) => spared(facts.get(id))))],
      ["Keep only this", "Enter", () => did(() => choices.only())],
      ["Keep all", "A", () => did(() => choices.all())],
      ["Later", "L", () => did(() => choices.later())],
    ];
    const buttons = wise.map(([label, key, f]) => small(label, key, f));
    const hasBest = () => choices.group.ids.includes(choices.group.best);
    const more = act("More", "more", () => import("../../kit/menu.js").then(({ menu }) => more.isConnected && menu(more, [
      ...wise.filter((_, n) => n || hasBest()).map(([label, , onpick]) => ({ label, onpick })),
      ...[1, 2].filter((n) => n !== choices.shows).map((n) => ({ label: n === 1 ? "One at a time" : "Two together", onpick: () => { choices.show(n); draw(); } })),
      { label: one ? "Move together" : "Move one alone", onpick: () => { one = !one; drawBar(); } },
    ], { label: "More" }), fail), { className: "ph-cmp-more" });
    const done = el("c-button", { label: "Done", size: "small", onclick: () => finish() });
    const bar = el("div", { className: "ph-cmp-bar" }, act("Back", "back", close, { key: "Esc", className: "ph-cmp-back" }), title, el("span", { className: "grow" }), sides, much, alone, undo, ...buttons, more, done);
    const panes = el("div", { className: "ph-cmp-panes" });
    const strip = el("div", { className: "ph-cmp-strip", role: "listbox", ariaLabel: "Photos of this group" });
    const main = el("div", { className: "ph-cmp-main" }, bar, panes, strip);
    const root = el("div", { className: "ph-cmp c-dark" }, main);

    // ---- where all of them are looked at
    let place = { s: 1, cx: 0.5, cy: 0.5 }, one = false, alt = false, quiet = false, listed = null, gone = false, shownAt = -1;
    const none = { x: 0, y: 0 };
    const off = (id) => offs.get(id) ?? none;

    // ---- the photos: each a picture and its own pixels, there before it is
    // shown, and moved from one place to another without being read again
    const shots = new Map(); // id -> { id, box, img, layer, sharp, original, pic, asked, pane }
    let box = { w: 1, h: 1 };
    const wide = (id) => { const f = facts.get(id); return f?.w ? { w: f.w, h: f.h } : null; };
    function shot(id) {
      let s = shots.get(id);
      if (s) return s;
      const layer = el("div", { className: "ph-deep" });
      s = { id, layer, box: el("div", { className: "ph-pic" }, layer), img: null, sharp: null, original: wide(id), pic: null, asked: false, pane: null };
      shots.set(id, s);
      s.came = picture(id).then((img) => {
        if (shots.get(id) !== s) return;
        if (!img) { s.none = true; draw(); return; }
        img.draggable = false;
        s.img = img;
        s.original ??= { w: img.naturalWidth, h: img.naturalHeight };
        s.pic = fitted(box, s.original);
        s.box.prepend(img);
        lay(s);
        if (s.pane && s.pane.shot === s) s.pane.settle();
        deepen();
      });
      return s;
    }
    const drop = (s) => { s.sharp?.clear(); s.box.remove(); shots.delete(s.id); };
    // where it is in its box now; its own pixels where the picture has fewer
    function lay(s) {
      if (!s.pic) return;
      const v = within(viewAt(place, off(s.id), box, s.pic), box, s.pic), w = s.pic.w * v.s;
      s.box.style.cssText = `left:${onPixel(v.x, devicePixelRatio)}px;top:${onPixel(v.y, devicePixelRatio)}px;width:${w}px;height:${s.pic.h * v.s}px`;
      s.box.classList.toggle("pixels", w * devicePixelRatio >= 2 * s.original.w);
      const few = w * devicePixelRatio > s.img.naturalWidth * 1.02;
      s.layer.hidden = !few;
      if (few) s.sharp?.show(v, box, s.pic, s.original);
    }
    // the ones not shown follow once the hand rests
    let rest = 0;
    function layAll() {
      for (const pane of sets) if (pane.shot) lay(pane.shot);
      clearTimeout(rest);
      rest = setTimeout(() => { for (const s of shots.values()) if (s.pane?.shot !== s) lay(s); }, 90);
    }

    // the originals the device holds decoded: of those shown first
    let order = [], asking = "", at = 0;
    const named = (id) => (editOf(id) ? `${id}.${editOf(id)}` : id);
    function deepen() {
      const ids = order.filter((id) => facts.get(id)?.media !== 1).map(named), key = ids.join();
      if (key !== asking) {
        asking = key;
        ask("compareWant", { ids }).then(({ held }) => {
          if (gone || asking !== key) return;
          // one the device had no more room for is asked for again
          for (const s of shots.values()) if (s.sharp && !held.includes(named(s.id))) { s.sharp.clear(); s.sharp = null; s.asked = false; }
          else if (s.full) { s.full = false; s.asked = false; }
          read();
        }, fail);
      } else read();
    }
    function read() {
      for (const id of order) {
        if (at >= 2) return;
        const s = shots.get(id);
        if (!s?.img || s.asked || facts.get(id)?.media === 1) continue;
        s.asked = true;
        at++;
        const edit = editOf(id);
        ask("compareDeep", { id, edit }).then((d) => {
          if (shots.get(id) !== s) return;
          if (d.full) { s.full = true; return; }
          s.original = { w: d.width, h: d.height };
          s.pic = fitted(box, s.original);
          s.sharp = deep(s.layer, (level, c, r) => deepUrl(id, level, c, r, edit));
          lay(s);
          if (s.pane?.shot === s) s.pane.settle();
        }, () => { /* no original this device can draw: the picture stays */ }).finally(() => { at--; if (!gone) read(); });
      }
    }

    // ---- the places side by side
    const sets = [];
    function pane(slot) {
      const stage = el("div", { className: "ph-stage" });
      const said = el("div", { className: "ph-cmp-facts" });
      const no = act("Move to Trash", "trash", () => say("go", slot), { key: "X", className: "ph-cmp-no" });
      const yes = act("Keep", "check", () => say("keep", slot), { key: "K", className: "ph-cmp-yes" });
      const root = el("section", { className: "ph-cmp-pane" }, stage, el("div", { className: "ph-cmp-foot" }, no, said, yes));
      const me = { root, stage, said, no, yes, shot: null, settle };
      const eye = look(stage, {
        there: () => Boolean(me.shot?.pic),
        drawn(l) {
          const s = me.shot;
          if (quiet || !s?.pic) return;
          const now = placeOf(l.view, l.box(), s.pic);
          if (one || alt) {
            // as far as the edge lets it go
            offs.set(s.id, { x: now.cx - place.cx, y: now.cy - place.cy });
            place = { ...place, s: now.s };
          } else place = { s: now.s, cx: now.cx - off(s.id).x, cy: now.cy - off(s.id).y };
          for (const other of sets) if (other !== me) other.settle();
          layAll();
          drawMuch();
        },
      });
      // its hands hold what it shows now, where all are looked at
      function settle() {
        const s = me.shot;
        quiet = true;
        eye.resize();
        if (s?.pic) { eye.show(s.pic, s.original); eye.to(viewAt(place, off(s.id), box, s.pic)); }
        quiet = false;
      }
      me.eye = eye;
      hands(me, slot);
      return me;
    }

    // a finger's swipe is an answer, a press held shows the other one
    function hands(me, slot) {
      const { stage } = me;
      let from = null, held = 0, fingers = 0;
      const away = () => { stage.style.removeProperty("--by"); stage.classList.remove("to-keep", "to-go"); };
      const end = () => { clearTimeout(held); held = 0; if (blinking) blink(false); };
      stage.addEventListener("pointerdown", (e) => {
        if (e.button) return;
        if (choices.focus !== slot) { choices.look(slot); drawMarks(); }
        fingers++;
        if (fingers > 1) { end(); from = null; away(); return; }
        from = { x: e.clientX, y: e.clientY, at: performance.now(), touch: e.pointerType === "touch" };
        held = setTimeout(() => { held = 0; from = null; blink(true); }, HOLD);
      });
      stage.addEventListener("pointermove", (e) => {
        if (!from) return;
        const dx = e.clientX - from.x, dy = e.clientY - from.y;
        if (Math.hypot(dx, dy) > 4) clearTimeout(held);
        if (!from.touch || place.s > 1 || Math.abs(dx) < 12 || Math.abs(dx) < Math.abs(dy)) return;
        stage.style.setProperty("--by", `${dx}px`);
        stage.classList.toggle("to-keep", dx > 48);
        stage.classList.toggle("to-go", dx < -48);
      });
      const up = (e) => {
        fingers = Math.max(0, fingers - 1);
        end();
        const was = from;
        from = null;
        away();
        if (!was?.touch || place.s > 1 || e.type !== "pointerup") return;
        const way = swiped(e.clientX - was.x, e.clientY - was.y, performance.now() - was.at);
        if (way) say(way < 0 ? "keep" : "go", slot);
      };
      stage.addEventListener("pointerup", up);
      stage.addEventListener("pointercancel", up);
      stage.addEventListener("contextmenu", (e) => e.preventDefault());
    }

    // The other one, here: the one beside it, or the one looked at before
    let blinking = null, before = null;
    function other() {
      const now = choices.focused;
      if (choices.slots.length > 1) return choices.slots[(choices.focus + 1) % choices.slots.length];
      const { ids } = choices.group, i = ids.indexOf(now);
      return before !== now && ids.includes(before) ? before : ids[i + 1] ?? ids[i - 1];
    }
    function blink(on) {
      if (on === Boolean(blinking)) return;
      const me = sets[choices.focus];
      if (!on) { const { shot: s } = blinking; blinking = null; me.stage.classList.remove("blink"); put(me, s); draw(); return; }
      const s = shots.get(other());
      if (!s?.pic || !me?.shot) return;
      blinking = { shot: me.shot };
      // the two change places: nothing of either is made again
      const there = sets.find((x) => x !== me && x.shot === s);
      const mine = me.shot;
      put(me, s);
      if (there) put(there, mine);
      me.stage.classList.add("blink");
      layAll();
    }
    function put(me, s) {
      for (const x of me.stage.querySelectorAll(":scope > .ph-pic")) x.classList.add("aside");
      if (s.pane !== me) { me.stage.append(s.box); s.pane = me; }
      s.box.classList.remove("aside");
      me.shot = s;
    }

    // ---- what is known of a group: read before it is shown
    const loads = new Map();
    function load(n) {
      if (!groups[n]) return Promise.resolve();
      if (!loads.has(n)) loads.set(n, (async () => {
        await ready();
        const { ids } = groups[n], got = [];
        for (let i = 0; i < ids.length; i += AT_ONCE) got.push(...await ask("compare", { ids: ids.slice(i, i + AT_ONCE) }));
        noted(got);
        for (const f of got) facts.set(f.id, f);
        const there = new Set(got.map((f) => f.id)), missing = ids.filter((id) => !there.has(id));
        if (missing.length) choices.drop(n, missing);
        groups[n].known = true;
        measure(n);
      })().catch((e) => { loads.delete(n); fail(e); throw e; }));
      return loads.get(n);
    }
    async function measure(n) {
      const { ids } = groups[n];
      // a few at a time, so that none of what is pressed waits behind them
      for (let i = 0; i < ids.length && !gone; i += 7) {
        const first = ids[0], some = [first, ...ids.slice(Math.max(1, i), i + 7)];
        const got = await ask("compareMeasure", { ids: some }).catch(() => []); // what is sharper is then not said
        for (const m of got) {
          sharp.set(m.id, m.sharp);
          if (m.by && !offs.has(m.id)) offs.set(m.id, { x: m.by[0], y: m.by[1] });
        }
        if (!gone && choices.at === n) { drawFacts(); if (!sets.some((x) => x.eye.moving)) { for (const x of sets) x.settle(); layAll(); } }
      }
    }

    // ---- drawing
    let drawn = "", group = -1;
    function draw() {
      if (gone || blinking) return;
      if (choices.over) { finish(); return; }
      const n = choices.at;
      // a whole group gone meanwhile, or one of which one photo is left
      if (groups[n].known && groups[n].ids.length < (groups[n].least ?? 2)) { if (!choices.go(n + 1)) choices.finish(); draw(); return; }
      if (!groups[n].known) { title.textContent = "Loading"; load(n).then(draw, () => {}); return; } // load said why
      if (group !== n) { group = n; before = null; place = { s: 1, cx: 0.5, cy: 0.5 }; strip.scrollLeft = 0; }
      for (const next of [n + 1, n + 2]) if (groups[next] && !groups[next].known) load(next).then(() => { if (choices.at === n) soon(); }, () => {}); // load said why
      const { slots } = choices;
      if (sets.length !== slots.length) {
        for (const s of shots.values()) s.pane = null;
        sets.splice(0).forEach((x) => x.root.remove());
        for (let i = 0; i < slots.length; i++) sets.push(pane(i));
        panes.append(...sets.map((x) => x.root));
        panes.dataset.n = String(slots.length);
        measureBox();
      }
      slots.forEach((id, i) => {
        const s = shot(id), me = sets[i];
        if (me.shot?.id !== id) { if (i === choices.focus && me.shot) before = me.shot.id; put(me, s); me.settle(); }
      });
      layAll();
      soon();
      drawBar(); drawMarks(); drawFacts(); drawStrip();
      const key = slots.join();
      if (key !== drawn) { drawn = key; const began = shownAt; if (began >= 0 && slots.every((id) => shots.get(id)?.pic)) requestAnimationFrame(() => setTimeout(() => { root.dataset.took = String(Math.round(performance.now() - began)); })); }
      shownAt = -1;
    }
    // what comes next is read and decoded, out of sight, in the place it will take
    function soon() {
      const next = choices.next().filter((id) => facts.has(id)).slice(0, READY);
      if (before && !next.includes(before) && choices.group.ids.includes(before)) next.push(before);
      order = [...new Set([choices.focused, ...choices.slots, ...next])];
      for (const s of [...shots.values()]) if (!order.includes(s.id)) drop(s);
      const mine = sets[choices.focus];
      for (const id of next) { const s = shot(id); if (!s.pane || !s.box.isConnected) { s.pane = mine; s.box.classList.add("aside"); mine.stage.append(s.box); } }
      fitAhead(next);
      deepen();
    }
    const drawMuch = () => {
      const s = sets[choices.focus]?.shot;
      much.textContent = s?.pic ? called(place.s, Math.round((100 * place.s * s.pic.w * devicePixelRatio) / s.original.w)) : "Fit";
      main.classList.toggle("zoomed", place.s > 1);
    };
    function drawBar() {
      title.textContent = groups.length > 1 ? `${choices.at + 1} of ${groups.length}` : many(choices.group.ids.length, "photo", "photos");
      const most = Math.min(4, choices.group.ids.length);
      const tabs = Array.from({ length: most }, (_, i) => ({ key: String(i + 1), label: String(i + 1) }));
      if (sides.dataset.most !== String(most)) { sides.tabs = tabs; sides.dataset.most = String(most); }
      sides.active = String(Math.min(choices.shows, most));
      alone.ariaPressed = String(!one);
      undo.disabled = !choices.marked;
      buttons[0].hidden = !hasBest();
      const going = choices.decided().reduce((n, g) => n + choices.going(g).length, 0);
      const label = going ? `Done · ${going}` : "Done";
      if (done.label !== label) done.label = label;
      drawMuch();
    }
    function drawMarks() {
      sets.forEach((x, i) => {
        const mark = choices.mark(choices.slots[i]);
        x.root.classList.toggle("focus", i === choices.focus && sets.length > 1);
        x.root.classList.toggle("go", mark === "go");
        x.yes.ariaPressed = String(mark === "keep");
        x.no.ariaPressed = String(mark === "go");
        x.stage.classList.toggle("none", Boolean(x.shot?.none));
      });
      for (const b of strip.querySelectorAll("button")) markCell(b);
    }
    function drawFacts() {
      const list = choices.slots.map((id) => facts.get(id)).filter(Boolean);
      // beside the others shown, or alone beside its group
      const all = list.length > 1 ? list : choices.group.ids.map((id) => facts.get(id)).filter(Boolean);
      const told = differences(all, sharp, words);
      sets.forEach((x, i) => {
        const mine = told[all.findIndex((f) => f.id === choices.slots[i])] ?? [];
        x.said.replaceChildren(...(choices.slots[i] === choices.group.best ? [el("span", { className: "good", text: "Best" })] : []), ...mine.map((t) => el("span", { className: t.good ? "good" : "", text: t.text })));
      });
    }
    // the group's photos in a row: as many as are in sight are in the page
    const CELL = 64;
    const cells = new Map();
    const markCell = (b) => {
      const mark = choices.mark(b.dataset.id);
      b.classList.toggle("go", mark === "go");
      b.classList.toggle("keep", mark === "keep");
      b.ariaSelected = String(choices.slots.includes(b.dataset.id));
      b.classList.toggle("focus", choices.focused === b.dataset.id);
    };
    const run = el("div", { className: "ph-cmp-run" });
    strip.append(run);
    function drawStrip(follow = true) {
      const { ids } = choices.group, i = ids.indexOf(choices.focused);
      run.style.width = `${ids.length * CELL}px`;
      if (follow && (i * CELL < strip.scrollLeft || (i + 1) * CELL > strip.scrollLeft + strip.clientWidth)) strip.scrollLeft = (i + 0.5) * CELL - strip.clientWidth / 2;
      const a = Math.max(0, Math.floor(strip.scrollLeft / CELL) - 4), b = Math.min(ids.length, Math.ceil((strip.scrollLeft + strip.clientWidth) / CELL) + 4);
      const want = new Set(ids.slice(a, b));
      for (const [id, cell] of cells) if (!want.has(id)) { cell.remove(); cells.delete(id); }
      for (let n = a; n < b; n++) {
        const id = ids[n];
        let cell = cells.get(id);
        if (!cell) {
          cell = el("button", { type: "button", role: "option", className: "ph-cmp-cell", ariaLabel: `Photo ${n + 1}`, dataset: { id }, onclick: () => { choices.to(id); draw(); } }); // a photo, not a button of words
          cells.set(id, cell);
          run.append(cell);
          squarePicture(ownThumbs, cell, tileUrl(id), (img) => cell.replaceChildren(img.cloneNode()));
        }
        cell.style.left = `${n * CELL}px`;
        markCell(cell);
      }
    }
    strip.addEventListener("scroll", () => drawStrip(false));

    // ---- answers
    function did(f) { if (listed || !groups[choices.at]?.known) return; shownAt = performance.now(); f(); draw(); }
    const say = (what, slot) => did(() => choices.say(what, slot));
    function back() { if (choices.undo()) { if (listed && !choices.over) list(false); else if (listed) listed.draw(); else draw(); } }
    const toggle = () => {
      const s = sets[choices.focus]?.shot;
      if (!s?.pic) return;
      const to = whole(s.pic, s.original, devicePixelRatio);
      place = place.s > 1 ? { s: 1, cx: 0.5, cy: 0.5 } : { s: to > 1.05 ? to : 2, cx: 0.5, cy: 0.5 };
      for (const x of sets) x.settle();
      layAll(); drawMuch();
    };
    const grow = (k) => sets[choices.focus]?.eye.by(k);

    // ---- what goes, and the approval of it
    // groups of Clean up of which every photo has its mark are not offered again
    const kept = (but = []) => groups.flatMap((g, n) => (g.clean && !but.includes(n) && g.ids.every((id) => choices.mark(id, n)) ? [g.ids.filter((id) => choices.mark(id, n) === "keep")] : []));
    const through = (but) => went(kept(but));
    function finish() {
      const which = choices.decided();
      if (!which.length) { if (choices.over) toast("All kept"); through().catch(fail); left = null; close(); return; }
      list(true);
    }
    function list(on) {
      if (!on) { listed?.root.remove(); listed = null; main.hidden = false; if (choices.over) choices.go(groups.length - 1); measureBox(); draw(); return; }
      if (listed) { listed.draw(); return; }
      blink(false);
      main.hidden = true;
      listed = summary();
      root.append(listed.root);
      listed.draw();
    }
    function summary() {
      const head = el("h2"), button = el("c-button", { label: "", onclick: () => approve() });
      const again = act("Undo", "undo", () => back(), { key: "U" });
      const rows = groupList({
        groups, choices, facts, which: choices.decided(), changed: () => mine.draw(),
        open: (n) => { choices.go(n); list(false); },
      });
      const gives = giving(), lacking = () => choices.decided().filter((n) => groups[n].clean);
      const mine = {
        root: el("div", { className: "ph-cmp-list" }, el("div", { className: "ph-cmp-bar" }, act("Back", "back", () => list(false), { key: "Esc", className: "ph-cmp-back" }), head, el("span", { className: "grow" }), again, button), gives.root, rows.root),
        draw() {
          const which = choices.decided(), ids = which.flatMap((n) => choices.going(n));
          head.textContent = many(which.length, "group", "groups");
          again.disabled = !choices.marked;
          button.label = ids.length ? `Move ${ids.length} to Trash · ${bytes(freed(ids, facts))}` : "Nothing to Trash";
          button.disabled = !ids.length;
          gives.draw(choices, groups, facts, lacking());
          rows.draw();
        },
      };
      async function approve() {
        const which = choices.decided(), said = approval(choices, groups, facts, which, gives.wanted);
        button.busy = true;
        try {
          const r = await approved(said), all = r.stopped ? [] : kept(r.changed);
          await went(all);
          forgetMonths();
          if (r.went.length) toast(`${many(r.went.length, "photo", "photos")} in Trash`, "long", () => r.undo().then(() => went(all, false)).then(() => { forgetMonths(); toast("Back from Trash"); if (!gone) close(); }, fail));
          if (r.stopped) fail(r.stopped);
          if (!r.changed.length && !r.stopped) { left = null; if (!gone) close(); return; }
          // what is another by now was left as it is: shown again as it is now
          if (r.changed.length) toast(`${many(r.changed.length, "group", "groups")} changed meanwhile. Look again`, "long");
          left = null;
          const again = r.stopped ? which : r.changed;
          if (!gone) go("photoCompare", { ...p, groups: again.map((n) => ({ ...groups[n], known: false, ids: groups[n].ids.filter((id) => !r.went.includes(id)) })) });
        } catch (e) { fail(e); } finally { button.busy = false; }
      }
      mine.approve = approve;
      return mine;
    }

    // ---- keys
    const keys = (k) => {
      if (k.target.closest?.("input, textarea, [contenteditable], .c-veil") || document.querySelector(".c-veil, [role=menu]:not([hidden])")) return;
      if (k.key === "Alt") { alt = true; return; }
      const undoes = (k.ctrlKey || k.metaKey) && !k.shiftKey && k.key.toLowerCase() === "z";
      if (!undoes && (k.ctrlKey || k.metaKey || k.altKey)) return;
      const key = undoes ? "u" : k.key.length === 1 ? k.key.toLowerCase() : k.key;
      const f = listed ? { Escape: () => list(false), u: back, Backspace: back }[key] : {
        ArrowRight: () => did(() => choices.move(1)), ArrowLeft: () => did(() => choices.move(-1)),
        k: () => say("keep"), ArrowUp: () => say("keep"), x: () => say("go"), ArrowDown: () => say("go"), Delete: () => say("go"),
        Enter: wise[1][2], b: wise[0][2], a: wise[2][2], l: wise[3][2], u: back, Backspace: back,
        " ": () => blink(true), z: toggle, 0: () => { if (place.s > 1) toggle(); }, "+": () => grow(1.5), "=": () => grow(1.5), "-": () => grow(1 / 1.5),
        m: () => { one = !one; drawBar(); }, Escape: close,
        ...Object.fromEntries([1, 2, 3, 4].map((n) => [n, () => { choices.show(n); draw(); }])),
      }[key];
      // Enter and the space bar are a focused button's own
      if (!f || (["Enter", " "].includes(key) && k.target.closest?.("button, [role=tab]") && !k.target.closest(".ph-cmp-pane, .ph-cmp-strip"))) return;
      k.preventDefault();
      // held down, a key answers for no photo nobody saw
      if (k.repeat && !["ArrowRight", "ArrowLeft", "+", "=", "-"].includes(key)) return;
      f();
    };
    const keyUp = (k) => { if (k.key === "Alt") alt = false; if (k.key === " " && blinking) { k.preventDefault(); blink(false); } };
    const blur = () => { alt = false; blink(false); };
    document.addEventListener("keydown", keys);
    document.addEventListener("keyup", keyUp);
    window.addEventListener("blur", blur);

    function measureBox() {
      const stage = sets[0]?.stage;
      if (!stage?.clientWidth) return;
      box = { w: stage.clientWidth, h: stage.clientHeight };
      for (const s of shots.values()) if (s.original) s.pic = fitted(box, s.original);
    }
    const seen = new ResizeObserver(() => { if (gone || listed) return; measureBox(); for (const x of sets) x.settle(); layAll(); drawMuch(); if (groups[choices.at]?.known) drawStrip(); });
    seen.observe(panes);

    photoCompare.leave = () => {
      gone = true;
      seen.disconnect();
      clearTimeout(rest);
      document.removeEventListener("keydown", keys);
      document.removeEventListener("keyup", keyUp);
      window.removeEventListener("blur", blur);
      for (const s of [...shots.values()]) drop(s);
      ask("compareWant", { ids: [] }).catch(() => {}); // only tells the app their memory may go
    };
    if (!groups.length) { queueMicrotask(close); return root; }
    if (choices.over) choices.go(choices.at);
    draw();
    return root;
  },
};
