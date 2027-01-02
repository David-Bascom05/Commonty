// The editor (docs/design/photos.md, Editing): the photo, its tabs, the tab's
// tools and the ways out. How they stand is a layout's: a computer's
// (editordesk.js) or a phone's (editorphone.js); all else is here. What is
// done is a recipe; the original is never touched. Every step can be undone,
// Reset too, and nothing is kept until Save. Loaded by
// photos.js only.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";
import { popup } from "../../kit/popup.js";
import { hold, tell } from "../../leaving.js";
import { ready, screenUrl, decoded, deepUrl, lookUrl, forgetMonths, noted, nowIn, hiddenView, leftHidden } from "./photos.js";
import { iconButton } from "../../shared/photo/parts.js";
import { look, deep, fitted } from "../../shared/photo/look.js";
import { left, toSource, css, carried, keptMarks, placeIn, turnedPerspective, mirroredPerspective, seenEdit } from "./frame.js";
import { whole, turnedCrop, mirrored, kept } from "./crop.js";
import { cropper } from "./cropper.js";
import { corrector } from "./perspective.js";
import { filters, lookOf } from "./filters.js";
import { steps, plain, same } from "./steps.js";
import { markup } from "./markup.js";
import { TABS } from "./tabs.js";
import { looked } from "./looked.js";
import { pen } from "./pen.js";
import { deskView } from "./editordesk.js";
import { phoneView, card } from "./editorphone.js";
import { phonePages } from "./phone.js";

const PER_DEGREE = 20; // the angle dial's pixels to a degree

let open = null; // the editor on the page: what is unsaved, and the question about it

export const photoEdit = {
  frame: "app",
  service: "Photos",
  // a phone's header has its back arrow here
  sub: true,
  // it takes `p.handed` (below): whoever hands one asks first
  handed: true,
  // whether something done here is not saved, for a lock, a close or a quit
  holds: () => Boolean(open?.unsaved()),
  // before a lock, a close or a quit: what is not saved is with the app
  flush: () => open?.flush(),
  // the question about it: whether to go ahead, all saved or discarded
  settle: async () => !open || open.settle(),
  // leaving for another screen: `then` goes there once that is answered
  asks(then) {
    if (!photoEdit.holds()) return false;
    open.settle().then((ahead) => { if (ahead) then(); });
    return true;
  },
  // `p.handed`: a recipe that is not the photo's own, such as a photo's in a
  // collage. { recipe, give, back }: `give(recipe)` takes the new one (null for
  // none), when it is saved and before a lock; `back()` goes where it came
  // from. Nothing of the photo's own edits is read, changed or kept then
  render(p) {
    nowIn(hiddenView(p.view), p.view === "trash");
    let recipe = plain(), saved = plain(), history = steps(recipe);
    let src = null; // the original upright, its size
    // a video has the tabs that take one; what they made is a new video
    const film = p.media === 1, tabs = TABS.filter((t) => !film || t.film);
    let shown = null; // a tab's picture in place of the one as taken
    let part = tabs[0].name, sharp = null, asked = false, over = false;

    const act = (label, ic, f, key) => iconButton(label, ic, f, { key });
    const pieces = el("div", { className: "ph-deep" });
    const picture = el("div", { className: "ph-ed-src" });
    const blurred = el("div", { className: "ph-ed-blurs" });
    // all of the photo as it is turned; the frame shows the crop's part of it
    const all = el("div", { className: "ph-ed-whole" }, picture);
    const frame = el("div", { className: "ph-ed-frame" }, all, blurred, el("div", { className: "ph-ed-grid" }));
    const canvas = el("canvas", { className: "ph-mark" });
    const waits = el("div", { className: "ph-ed-waits", role: "status" });
    // held: the photo as it was taken, where it stands
    let comparingNow = false;
    const comparing = (on) => { if (comparingNow === on) return; comparingNow = on; compare.ariaPressed = String(on); draw(); };
    const compare = iconButton("Hold to compare", "compare", null, { className: "ph-compare" });
    compare.ariaPressed = "false";
    for (const t of ["pointerdown", "dblclick", "wheel"]) compare.addEventListener(t, (e) => { e.stopPropagation(); if (t === "pointerdown" && e.button === 0) { compare.setPointerCapture(e.pointerId); comparing(true); } });
    for (const t of ["pointerup", "pointercancel", "lostpointercapture", "blur"]) compare.addEventListener(t, () => comparing(false));
    for (const t of ["keydown", "keyup"]) compare.addEventListener(t, (e) => { if (e.key !== " " && e.key !== "Enter") return; e.preventDefault(); e.stopPropagation(); comparing(t === "keydown"); });
    compare.addEventListener("contextmenu", (e) => e.preventDefault());
    const stage = el("div", { className: "ph-ed-stage" }, frame, canvas, waits);
    let view = null; // the layout it has now

    const ed = {
      stage, id: p.id,
      get recipe() { return recipe; },
      get src() { return src; },
      shows(img) { shown = img; draw(); },
      // its corner on a whole pixel of the screen, so marks are drawn sharp
      get box() { if (held) return held; const v = eye.view, px = (n) => Math.round(n * devicePixelRatio) / devicePixelRatio; return { x: px(v.x), y: px(v.y), w: eye.pic.w * v.s, h: eye.pic.h * v.s }; },
      // a place on the page, in fractions of the edited picture
      at(e) { const r = stage.getBoundingClientRect(); return placeIn(ed.box, e.clientX - r.left, e.clientY - r.top); },
      paint: () => paint(),
      // its tab shows other tools
      again: () => controls(),
      // the strip under it has another height: the photo is fitted to what is left
      room: () => fit(),
      // its colours changed: the photo stays where it is looked at
      set(to) { recipe = { ...recipe, ...to }; draw(); },
      marking: () => part === "Markup" && !space && Boolean(src),
      // a step done: it can be undone from here
      done() { history.push(recipe); buttons(); },
      // words being typed: a change, a step once they are written
      typing() { buttons(); },
      // a note over the photo; with `was`, only in that one's place
      waits(text, was = waits.textContent) { if (waits.textContent === was) waits.textContent = text; },
      wrong: (e) => fail(e),
      // one of the edit's tools as it is set (photos-core, TOOLS), and set anew:
      // none of it with null. The device draws it; `done` makes it a step
      tool: (name) => recipe.tools?.[name] ?? null,
      use(name, settings, v = 1) { ed.useAll({ [name]: settings && { v, ...settings } }); },
      // more than one at once, each whole with its version
      useAll(more) {
        const tools = { ...recipe.tools, ...more };
        for (const n of Object.keys(more)) if (!more[n]) delete tools[n];
        ed.set({ tools });
      },
      // what the device lays over the photo while it is asked (photos_look.rs,
      // Over): { lost: true }, { mask: n }, or null
      over: null,
    };
    // the crop's frame as it is moved, before the photo is fitted to it anew
    let held = null, going = 0;
    const still = () => { cancelAnimationFrame(going); held = null; };
    Object.assign(ed, {
      cutting: () => part === "Crop" && Boolean(src),
      stepped: () => stepped(),
      // where the frame stands now, and stays until it is moved or settled
      hold() { const b = ed.box; cancelAnimationFrame(going); return (held = b); },
      // `crop` instead of `from`'s, its frame at `box`
      framed(crop, from, box) {
        const to = { ...from, crop };
        to.markup = carried(from.markup, src, from, to);
        recipe = to;
        held = box;
        draw();
      },
      // another edit in hand, its marks moved with the photo from `from`'s
      moved(to, from) { recipe = { ...to, markup: carried(from.markup, src, from, to) }; paint(); },
      // the device's answer: this edit, a step of its own
      take(r) { recipe = { ...plain(), ...r }; paint(); controls(); ed.done(); },
      tools: () => controls(),
      // and the frame brought to fill the room, smoothly
      settle() {
        const a = ed.hold(), l = left(src, recipe);
        eye.show(fitted(eye.box(), l), l);
        held = null;
        const b = ed.box, began = performance.now();
        if (matchMedia("(prefers-reduced-motion: reduce)").matches || Math.abs(a.x - b.x) + Math.abs(a.y - b.y) + Math.abs(a.w - b.w) + Math.abs(a.h - b.h) < 1) { draw(); return; }
        held = a;
        const step = (now) => {
          const t = Math.min(1, Math.max(0, (now - began) / 220)), e = 1 - (1 - t) ** 3, mix = (k) => a[k] + (b[k] - a[k]) * e;
          held = t < 1 ? { x: mix("x"), y: mix("y"), w: mix("w"), h: mix("h") } : null;
          draw();
          if (held) going = requestAnimationFrame(step);
        };
        going = requestAnimationFrame(step);
      },
    });
    const persp = corrector(ed, invoke); // first: it hears the hand before the crop's frame does
    const cut = cropper(ed);
    frame.append(cut.cut);
    const marks = markup(ed);
    // the tabs that are files of their own, by name (tabs.js)
    const own = Object.fromEntries(tabs.filter((t) => t.open).map((t) => [t.name, t.open(ed)]));
    // the photo through its tools, in the place of the one as taken
    let taken = null;
    const drawn = looked((seen, laid) => invoke("photos", { action: { do: "look", id: p.id, recipe: seen, ...laid } }).then((l) => lookUrl(p.id, l.n)),
      (img) => { if (over) return; picture.replaceChildren(img ?? taken, pieces); draw(); }, (e) => fail(e));

    let space = false;
    const eye = look(stage, {
      twice: false,
      room: () => view.room(part === "Crop"),
      mine: (e) => e.button === 1 || space || (part === "Markup" ? marks.idle(e) : own[part]?.idle?.(e) ?? true),
      drawn: () => draw(),
    });
    stage.addEventListener("dblclick", (e) => { if (part === "Adjust" || part === "Filters") eye.toggle(eye.point(e)); });

    const fit = () => {
      if (!src) return;
      still();
      eye.resize((box) => fitted(box, left(src, recipe)));
    };
    function paint() {
      if (!src) return;
      still();
      const to = left(src, recipe), was = eye.original;
      // another shape is fitted anew; the same one stays where it is looked at
      if (Math.abs(to.w - was.w) + Math.abs(to.h - was.h) > 1e-6) eye.show(fitted(eye.box(), to), to); else draw();
    }
    function draw() {
      if (!src || over) return;
      if (film) { const now = comparingNow || !shown ? taken : shown; if (picture.firstChild !== now) picture.replaceChildren(now, pieces); }
      else drawn.want(comparingNow ? null : seenEdit(recipe), comparingNow ? null : ed.over);
      const b = ed.box, k = b.w / left(src, recipe).w;
      frame.style.cssText = `left:${b.x}px;top:${b.y}px;width:${b.w}px;height:${b.h}px`;
      picture.style.width = `${src.w * k}px`;
      picture.style.height = `${src.h * k}px`;
      const c = recipe.crop ?? whole;
      all.style.cssText = `left:${(-c.x / c.w) * b.w}px;top:${(-c.y / c.h) * b.h}px;width:${b.w / c.w}px;height:${b.h / c.h}px`;
      picture.style.transform = css(src, { ...recipe, crop: null }, k);
      const filter = comparingNow ? "" : lookOf(recipe);
      picture.style.filter = filter;
      const { turns, flip, straighten, crop, trim } = recipe;
      compare.hidden = part === "Crop" || same(recipe, { ...plain(), turns, flip, straighten, crop, trim });
      marks.blurs(blurred, picture.firstChild, src, k, eye.view.s, filter);
      persp.draw();
      picture.classList.toggle("pixels", k * devicePixelRatio >= 2);
      closer(b, k);
      const [w, h] = [stage.clientWidth, stage.clientHeight];
      const [pw, ph] = [Math.round(w * devicePixelRatio), Math.round(h * devicePixelRatio)];
      if (canvas.width !== pw || canvas.height !== ph) { canvas.width = pw; canvas.height = ph; }
      const g = pen(canvas);
      g.setTransform(1, 0, 0, 1, 0, 0);
      g.clearRect(0, 0, pw, ph);
      const on = { x: b.x * devicePixelRatio, y: b.y * devicePixelRatio, w: b.w * devicePixelRatio, h: b.h * devicePixelRatio };
      blurred.hidden = comparingNow;
      if (comparingNow) return;
      marks.draw(g, on);
      own[part]?.draw?.(g, on);
    }
    // zoomed in, the original's own pixels, as in the viewer
    function closer(b, k) {
      // (or cropped to less than the screen's picture has pixels for)
      // (its pieces are as it was taken: not under a tool)
      pieces.hidden = film || drawn.on || eye.view.s === 1 && !(recipe.crop && src.w * k * devicePixelRatio > picture.firstChild.naturalWidth * 1.1);
      if (pieces.hidden) return;
      if (!asked) {
        asked = true;
        const late = setTimeout(() => ed.waits("Loading the original"), 150);
        invoke("photos", { action: { do: "deep", id: p.id } }).then((d) => {
          if (over || Math.abs(d.width / d.height - src.w / src.h) > 0.01) return;
          sharp = { d: deep(pieces, (level, c, r) => deepUrl(p.id, level, c, r)), size: { w: d.width, h: d.height } };
          draw();
        }, () => { /* no original this device can draw: the screen's picture stays */ }).finally(() => { clearTimeout(late); ed.waits(""); });
      }
      if (!sharp) return;
      // what of the original is in sight, as if it stood unturned
      const [w, h] = [stage.clientWidth, stage.clientHeight];
      const seen = [[0, 0], [w, 0], [0, h], [w, h]].map(([x, y]) => toSource({ x: Math.min(1, Math.max(0, (x - b.x) / b.w)), y: Math.min(1, Math.max(0, (y - b.y) / b.h)) }, src, recipe));
      const [x0, x1] = [Math.min(...seen.map((q) => q.x)), Math.max(...seen.map((q) => q.x))];
      const [y0, y1] = [Math.min(...seen.map((q) => q.y)), Math.max(...seen.map((q) => q.y))];
      const pic = { w: src.w * k, h: src.h * k };
      sharp.d.show({ s: 1, x: -x0 * pic.w, y: -y0 * pic.h }, { w: Math.max(1, (x1 - x0) * pic.w), h: Math.max(1, (y1 - y0) * pic.h) }, pic, sharp.size);
    }

    // turned, flipped or straightened: the marks go with the photo
    const turnTo = (next, from = recipe) => {
      const to = { ...recipe, ...next };
      to.markup = carried(from.markup, src, from, to);
      recipe = to;
      paint();
      controls();
    };
    // turned by the dial and not a step yet: it is one now
    let turning = null;
    const stepped = () => { turning?.(); cut.let(); persp.let(); own[part]?.let?.(); };
    const quarter = (way) => { stepped(); cut.forget(); turnTo({ ...turnedPerspective(recipe, way), turns: (recipe.turns + way + 4) % 4, crop: turnedCrop(recipe.crop, way) }); ed.done(); };

    // the free angle: a dial dragged under its needle, or typed
    function angle() {
      const number = el("c-field", { type: "number", bare: true, min: -45, max: 45, step: 0.1, value: String(recipe.straighten), label: "Straighten, in degrees",
        onchange: () => { stepped(); const straighten = Math.min(45, Math.max(-45, Math.round((Number(number.value) || 0) * 10) / 10)); turnTo({ straighten, crop: kept(src, recipe, { ...recipe, straighten }) }); ed.done(); } });
      const dial = el("div", { className: "ph-dial", tabIndex: 0, role: "slider", ariaLabel: "Straighten", ariaValueMin: "-45", ariaValueMax: "45" }, el("i"));
      const show = () => { const said = String(Math.round(recipe.straighten * 10) / 10); dial.style.setProperty("--at", `${-recipe.straighten * PER_DEGREE}px`); dial.ariaValueNow = said; dial.ariaValueText = `${said}°`; number.value = said; };
      const set = (v, from) => {
        const to = { ...recipe, straighten: Math.min(45, Math.max(-45, Math.round(v * 10) / 10)) };
        to.crop = kept(src, from, to);
        to.markup = carried(from.markup, src, from, to);
        recipe = to;
        paint();
        show();
      };
      let from = null;
      dial.addEventListener("pointerdown", (e) => { stepped(); turning = end; from = { x: e.clientX, recipe }; dial.setPointerCapture(e.pointerId); stage.classList.add("turning"); });
      dial.addEventListener("pointermove", (e) => { if (from) set(from.recipe.straighten - (e.clientX - from.x) / PER_DEGREE, from.recipe); });
      const end = () => { if (!from) return; from = turning = null; stage.classList.remove("turning"); ed.done(); };
      dial.addEventListener("pointerup", end);
      dial.addEventListener("pointercancel", end);
      let resting = 0;
      dial.addEventListener("keydown", (e) => {
        const by = { ArrowLeft: -0.1, ArrowRight: 0.1, PageDown: -5, PageUp: 5 }[e.key];
        if (!by && e.key !== "Home") return;
        e.preventDefault();
        set(by ? recipe.straighten + by : 0, recipe);
        stage.classList.add("turning");
        clearTimeout(resting);
        turning = () => { clearTimeout(resting); turning = null; stage.classList.remove("turning"); ed.done(); };
        resting = setTimeout(turning, 500);
      });
      show();
      return el("div", { className: "ph-angle" }, el("span", { text: "Straighten" }), dial, number, el("span", { className: "ph-degrees", text: "°" }));
    }
    function controls() {
      stage.classList.toggle("marking", part === "Markup");
      stage.classList.toggle("cutting", part === "Crop");
      if (part === "Crop") {
        // the dial stays where it is while it is in hand
        if (stage.classList.contains("turning")) return;
        if (persp.open) { if (!persp.tools.isConnected) view.put([persp.tools], "Perspective"); persp.show(); fit(); return; }
        const turns = [act("Turn left", "turn-left", () => quarter(-1)), act("Turn right", "turn-right", () => quarter(1)),
          act("Mirror", "flip", () => { stepped(); cut.forget(); turnTo({ ...mirroredPerspective(recipe), flip: !recipe.flip, turns: (4 - recipe.turns) % 4, straighten: -recipe.straighten, crop: mirrored(recipe.crop) }); ed.done(); })];
        const more = [act("Straighten by itself", "level", () => persp.auto("straighten")), persp.button, el("i", { className: "ph-ed-line" }), cut.tools];
        if (view.phone) card(cut.swap, "Turn");
        view.put(view.phone ? [[angle()], [...turns.map((b) => card(b)), card(more[0], "Auto"), card(more[1]), more[2], more[3]]] : [...turns, angle(), ...more], part);
        cut.show();
        persp.show();
      } else if (part === "Filters") {
        if (src) { const all = filters(ed, invoke); view.put(view.phone ? [[all.at(-1)], all[0], all.slice(1, -1).map((b) => card(b))] : all, part); }
      } else if (own[part]) { if (src) view.put(view.phone && own[part].phone ? own[part].phone() : own[part].tools(), part); }
      else { if (view.phone) marks.picks.forEach((b) => card(b)); view.put([marks.tools], part); }
      fit();
    }

    // where the person is in what they did
    // (what is in hand is put down first: words being typed are a step too)
    const to = (way) => { stepped(); marks.let(); const r = history[way](); if (!r) return; recipe = r; paint(); controls(); buttons(); };
    const undo = act("Undo", "undo", () => to("undo"), "Ctrl+Z"), redo = act("Redo", "redo", () => to("redo"), "Ctrl+Shift+Z");
    const reset = act("Reset", "reset", () => { stepped(); marks.let(); recipe = plain(); paint(); controls(); ed.done(); });
    const save = el("c-button", { label: p.handed ? "Done" : "Save", size: "tiny", onclick: () => done() });
    const another = act("Save as another", "copy", () => done(true));
    // (edits on their way to be saved are as good as saved)
    // a copy in no album is changed itself; one in an album stays there as it
    // is, and what is made of it is one more
    const itself = () => Boolean(p.handed) || copied && !albums.length;
    // (a copy of nothing is none: with its edits gone there is nothing to save)
    const unsaved = () => Boolean(src) && (marks.typed() || !same(recipe, sending ?? saved)) && (itself() || !copied || marks.typed() || sendable(recipe) !== null);
    function buttons() {
      undo.disabled = !history.canUndo && !marks.typed();
      redo.disabled = !history.canRedo;
      reset.disabled = !src || (!marks.typed() && same(recipe, plain()));
      save.disabled = !unsaved();
      another.hidden = Boolean(p.handed) || !copied || !sendable(recipe);
      tell(invoke, fail);
      drafted();
    }
    // what is not saved is kept on this device half a second after each
    // change, sealed: a lock that comes by itself takes nothing
    let due = null, drafts = Promise.resolve(), inDraft = null;
    const met = []; // every edit of this photo the person was shown
    // where it is saved: the photo that was opened, where it is a copy
    // already, or the copy made of it here
    let at = p.id, copied = false, albums = [], into = [];
    let fresh = false; // a save on its way makes a copy
    let sending = null; // the edits a save on its way is saving
    let spare = false; // the draft kept is one only Redo brings: it stays until there is another
    const sendable = (r) => (same(r, plain()) ? null : { ...r, markup: keptMarks(r.markup, r.crop) });
    function drafted() {
      clearTimeout(due);
      if (p.handed) return;
      // while a save runs, at once: the app may stop before the save is done
      if (sending) draft();
      else due = src ? setTimeout(draft, 500) : null;
    }
    function draft() {
      clearTimeout(due);
      due = null;
      // over what will be saved by then, unless they are those very edits
      const newer = sending && unsaved();
      const now = sending || unsaved() ? JSON.stringify({ recipe: { ...marks.whole, markup: keptMarks(marks.whole.markup, marks.whole.crop) }, over: sendable(newer && !fresh ? sending : saved) }) : null;
      if (now === inDraft || (!now && spare)) return;
      spare = false;
      inDraft = now;
      const of = at;
      drafts = drafts.then(() => invoke("photos", { action: { do: "draft", id: of, recipe: null, ...JSON.parse(now) } })).catch((e) => { if (!over && String(e) !== "locked") fail(e); });
    }
    // (a copy may not be where the photo it was made of was opened)
    const there = () => at === p.id || (p.from?.album && into.includes(p.from.album));
    const back = () => p.handed ? p.handed.back() : go("photo", there() ? { id: at, ...(film ? { media: 1 } : {}), view: p.view, month: p.month, from: p.from } : { id: at, ...(film ? { media: 1 } : {}), view: p.view === "hidden" ? "hidden" : "timeline", month: p.month });
    // a phone's back arrow
    photoEdit.back = () => { back(); return true; };
    // saved, one save at a time: whether it was
    let saving = null;
    const keep = (to, more) => (saving ??= doKeep(to, more).finally(() => { saving = sending = null; }));
    // and the newest: after the one on its way, what was done since
    async function newest(to, more) {
      while (saving) await saving;
      return over || !(unsaved() || more) || keep(to, more);
    }
    // a video with its edits is made anew, beside the one it is from
    async function filmed() {
      const sent = recipe;
      save.label = "Saving";
      try {
        const made = await own[part].save(sendable(sent));
        if (made) {
          at = made.id;
          saved = sent;
          draft();
          forgetMonths();
          if (!over) toast("Saved as a new video");
        }
        return Boolean(made);
      } catch (e) { fail(e); return false; } finally { save.label = "Save"; if (!over) buttons(); }
    }
    // `to`: the albums a copy goes into too; `more`: one more copy
    async function doKeep(to = [], more = false) {
      stepped();
      marks.let();
      if (p.handed) {
        p.handed.give(sendable(recipe));
        saved = recipe;
        buttons();
        return true;
      }
      save.disabled = true;
      if (film) return filmed();
      // (and lines on their way to the device)
      if (persp.rest()) { await persp.rest(); if (over) return false; }
      const sent = recipe;
      // the photo that was opened stays as it was: what was made of it is a
      // copy, and a copy that is in no album is changed itself. (A photo whose edits are its own is
      // as it was taken again once they are gone)
      const was = at;
      fresh = (!itself() || more) && sendable(sent) !== null;
      // kept first: the save may take long, or not be made. And no draft may
      // come after the save it went into
      draft();
      sending = sent;
      await drafts;
      // nothing left of the edits: the photo has none, on every device
      const instead = []; // another device's, which one's own were chosen over
      const send = (more) => invoke("photos", { action: fresh ? { do: "copy", id: at, recipe: sendable(sent), albums: to } : { do: "edit", id: at, recipe: sendable(sent), over: sendable(saved), seen: met, instead, ...more } });
      let answer;
      try {
        answer = await send();
        // another device saved this photo's edits while they were open here:
        // `there` is stored now, `unseen` is every one not shown yet
        while (answer.changed) {
          const { there, unseen } = answer, choice = await chosen();
          if (over) return false;
          if (choice === "mine") {
            met.push(...unseen);
            instead.push(...unseen);
            answer = await send({ over: there });
            continue;
          }
          if (choice === "theirs") {
            // the stored one, or one that a save here took the place of
            const moved = !same({ ...plain(), ...(there ?? {}) }, saved), theirs = moved ? there : unseen[0];
            const others = unseen.filter((r) => !same(r, theirs ?? plain()));
            met.push(...unseen);
            if (!moved) {
              answer = await send({ recipe: theirs, over: there, instead: [...others, ...(there ? [there] : [])] });
              if (answer.changed) continue;
              inDraft = null; // it went with that save
            }
            // these stay one Undo away, and are kept as a draft
            sending = null;
            draft();
            spare = true;
            for (const r of others) history.push({ ...plain(), ...r });
            saved = { ...plain(), ...(theirs ?? {}) };
            recipe = structuredClone(saved);
            history.push(recipe);
            paint();
            controls();
          }
          sending = null;
          buttons();
          return false;
        }
      } catch (e) { sending = null; fresh = false; if (!over) buttons(); fail(e); return false; }
      if (fresh) {
        // what was done since is the copy's now
        await drafts;
        if (inDraft && unsaved()) drafts = invoke("photos", { action: { do: "draft", id: was, recipe: null } }).catch(fail);
        [at, copied, into, inDraft, fresh] = [answer.id, true, answer.unfiled ? [] : to, null, false];
        albums = albums.filter((a) => into.includes(a.id));
        met.length = 0;
        if (answer.unfiled) fail(answer.unfiled);
      }
      saved = sent;
      noted([{ id: at, edit: answer.edit }]);
      sending = null;
      spare = false;
      if (over) { forgetMonths(); return true; } // left, or locked: nothing here is newer
      if (!unsaved()) inDraft = null; // it went with the save
      buttons();
      if (unsaved()) draft(); // done since: kept already, or now
      forgetMonths();
      // hidden here is not hidden there
      if (sent.markup.some((m) => m.kind === "blur" || m.kind === "cover")) toast("Saved. Shared albums still show the whole photo, with what is hidden here.", "long");
      else toast("Saved");
      return true;
    }
    // more done while it was saved, and not asked to be saved too: they are
    // still at it, so the editor stays
    const done = async (more = false) => {
      stepped();
      const to = !p.handed && !film && (more || !itself()) ? await where(more ? another : save) : [];
      if (to && await newest(to, more) && !over && !saving && !unsaved()) back();
    };
    // the albums a new copy goes into, asked where the photo is in one; none
    // when the question is closed
    const where = (button) => new Promise((answered, failed) => {
      if (!albums.length || !sendable(recipe)) { answered([]); return; }
      const to = (label, list) => ({ label, onpick: () => answered(list.map((a) => a.id)) });
      import("../../kit/menu.js").then(({ menu }) => over ? answered(null) : menu(button, [{ heading: "Save the copy" },
        ...(albums.length > 1 ? [to("In all its albums", albums)] : []), ...albums.map((a) => to(`In ${a.name}`, [a])),
        to("Only in my library", [])], { label: "Save the copy", align: "end", onclose: () => setTimeout(() => answered(null)) }))
        .catch((e) => { fail(e); answered(null); });
    });
    // asked once at a time; closing the question is Keep editing
    let asking = null;
    const ask = (title, text, choices) => (asking ??= new Promise((answered) => {
      const end = (answer) => { if (!asking) return; asking = null; box.close(); answered(answer); };
      const box = popup({ title, className: "small", body: el("p", { className: "c-popup-text", text }), onclose: () => end("keep"),
        foot: choices.map(([label, answer, variant]) => el("c-button", { label, variant, onclick: () => end(answer) })) });
    }));
    const question = () => ask(`Save this ${film ? "video" : "photo"}'s edits?`, "They are not saved yet.", [["Save", "save", "primary"], ["Discard", "discard", "secondary"], ["Keep editing", "keep", "secondary"]]);
    const chosen = () => ask("Another device edited this photo", "Its edits were saved while these were open. The ones you do not choose can be brought back in the editor with Undo.", [["Use mine", "mine", "primary"], ["Keep theirs", "theirs", "secondary"]]);
    open = {
      unsaved,
      // (who was handed the edit may take a moment to keep it: a lock waits for that)
      flush() { const given = p.handed && src && unsaved() ? p.handed.give(sendable(recipe)) : null; if (!p.handed) draft(); return Promise.all([drafts, given]); },
      async settle() {
        stepped();
        if (!unsaved()) return true;
        const answer = await question();
        if (answer === "save") {
          // locked, or left, meanwhile: the newest is the draft, and nothing goes on from here
          while (!over && unsaved()) if (!(await newest())) return false;
          return !over;
        }
        if (answer === "discard") { marks.drop(); recipe = sending ?? saved; paint(); controls(); ed.done(); }
        return answer === "discard";
      },
    };
    const parts = el("c-tabs", { className: "ph-ed-parts", tabs: tabs.map(({ name, icon }) => ({ key: name, label: name, icon })), active: part, onchange: (e) => {
      stepped();
      persp.close();
      part = e.detail;
      marks.let();
      // the whole frame in sight
      if (part === "Crop") eye.fit();
      controls();
      draw();
    } });

    const keys = (e) => {
      if (asking || document.querySelector(".c-veil")) return;
      if (e.key === " " && !e.target.closest?.("button, input, textarea")) { space = e.type === "keydown"; stage.classList.toggle("moving", space); e.preventDefault(); return; }
      if (e.type === "keyup" || e.target.closest?.("textarea, input:not([type=range])")) return;
      const k = e.key.toLowerCase();
      const hit = (f) => { e.preventDefault(); f(); };
      if (e.ctrlKey || e.metaKey) {
        if (k === "z") hit(() => to(e.shiftKey ? "redo" : "undo"));
        else if (k === "y") hit(() => to("redo"));
        else if (k === "s") hit(() => { stepped(); if (!save.disabled) done(); });
        return;
      }
      if (part === "Markup" ? marks.key(e) : own[part]?.key?.(e)) { e.preventDefault(); return; }
      const nearer = (by) => (part === "Crop" ? cut.by(by) : eye.by(by));
      if (k === "+" || k === "=") hit(() => nearer(1.5));
      else if (k === "-") hit(() => nearer(1 / 1.5));
      else if (k === "0") hit(() => eye.fit());
      // nothing in hand to put down first: the way out, as Cancel
      else if (k === "escape" && !e.defaultPrevented) hit(back);
    };
    document.addEventListener("keydown", keys);
    document.addEventListener("keyup", keys);
    const seen = new ResizeObserver(fit);
    seen.observe(stage);
    photoEdit.leave = () => {
      stepped();
      if (due) draft();
      still();
      over = true;
      open = null;
      tell(invoke, fail);
      document.removeEventListener("keydown", keys);
      document.removeEventListener("keyup", keys);
      seen.disconnect();
      phonePages.removeEventListener("change", arrange);
      marks.leave();
      for (const t of Object.values(own)) t.leave?.();
      drawn.leave();
      sharp?.d.clear();
      // the eyedropper reads the original too
      if (src) invoke("photos", { action: { do: "deepDone", id: p.id } }).catch(() => {}); // only tells the app its tiles may go
      leftHidden();
    };

    // the layout for the window as it is now, with the same photo and tools in it
    const page = el("div"), cancel = act("Cancel", "x", back, "Esc");
    function arrange() {
      view = (phonePages.matches ? phoneView : deskView)({ stage, tabs: parts, cancel, compare, steps: [undo, redo, reset, another], save });
      page.className = `ph-edit c-dark${view.phone ? " phone" : ""}`;
      page.replaceChildren(...view.nodes);
      if (view.grows) seen.observe(view.grows); // tools that come later take their room too
      if (src) controls();
    }
    arrange();
    phonePages.addEventListener("change", arrange);

    // the photo and what was saved of its edits, both from this device
    ready().then(() => Promise.all([decoded(screenUrl(p.id)), invoke("photos", { action: { do: "details", id: p.id } }), p.handed ? { edits: p.handed.recipe } : invoke("photos", { action: { do: "edits", id: p.id } })])).then(([img, d, was]) => {
      if (over) return;
      if (!img) { ed.waits("This photo has no picture on this device yet"); return; }
      const shape = { w: img.naturalWidth, h: img.naturalHeight };
      src = Math.abs(d.width / d.height - shape.w / shape.h) < 0.01 ? { w: d.width, h: d.height } : shape;
      saved = { ...plain(), ...(was.edits ?? {}) };
      copied = Boolean(was.of);
      albums = was.albums ?? [];
      recipe = structuredClone(saved);
      // another version saved over what was done here: that is one step back
      history = steps(was.made ? { ...plain(), ...was.made } : recipe);
      met.push(...[was.edits, was.made, ...(was.apart ?? [])].filter(Boolean));
      if (was.apart?.length) {
        // chosen over, or saved later, than another device's: those are a step back too
        const [first, ...more] = was.apart.map((r) => ({ ...plain(), ...r }));
        history = steps(first);
        for (const r of more) history.push(r);
        if (was.made) history.push({ ...plain(), ...was.made });
        history.push(recipe);
        toast("Another device edited this photo too. Undo brings its edits back.", "long");
      }
      if (was.made) { history.push(recipe); toast("An older version of Commonty changed or removed this photo's edits. Undo brings the earlier ones back.", "long"); }
      if (was.unread) fail(was.unread);
      if (was.draft) {
        // not saved when the app locked or stopped: one step further
        const { recipe: mine, over: from } = was.draft;
        inDraft = JSON.stringify({ recipe: mine, over: from });
        history.push({ ...plain(), ...mine });
        if (same(from ?? plain(), saved)) {
          recipe = { ...plain(), ...mine };
          toast("Your unsaved edits are back. Undo takes them away.", "long");
        } else {
          recipe = history.undo();
          spare = true;
          toast("This photo's edits were changed since. Redo brings back the ones you had not saved.", "long");
        }
      }
      img.alt = "";
      img.draggable = false;
      taken = img;
      picture.replaceChildren(img, pieces);
      fit();
      paint();
      controls();
      buttons();
    }, fail);
    buttons();
    return page;
  },
};
hold("photos", photoEdit.holds);
