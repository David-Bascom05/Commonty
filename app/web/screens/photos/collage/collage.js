// A collage being made (docs/design/photos.md, Collages): its page over the
// window, what it can have above it, one strip of tools under it. Kept by
// itself as it changes; its picture in the library is made when it is left.
"use strict";

import { el } from "../../../kit/dom.js";
import { adopt } from "../../../kit/style.js";
import { go, fail, toast, invoke } from "../../../app.js";
import { forgetMonths, nowIn, leftHidden } from "../photos.js";
import { iconButton } from "../../../shared/photo/parts.js";
import { forgetPieces, forgetStickers, newPieceId, pickStyle, pieceTools, plainWords, stickerStrip, stickerTools, wordsTools } from "../pieces.js";
import { asks, within } from "./ask.js";
import { held } from "./model.js";
import { moving } from "./moving.js";
import { photoEdit } from "../editor.js";
import { stage as makeStage, forgetPhotos } from "./stage.js";
import { layout, looks, pages, photoTools, shape } from "./strips.js";

adopt("ph-collage", `
.co-edit .ph-ed-strip { flex-wrap: nowrap; }
.co-edit .ph-ed-strip > * { flex: none; }
.co-stage { position: absolute; inset: 0; isolation: isolate; overflow: hidden; outline: 0; touch-action: none; user-select: none; -webkit-user-select: none; -webkit-touch-callout: none; }
.co-page { position: absolute; background: #fff; box-shadow: 0 4px 30px rgba(0, 0, 0, .35); } /* paper, whatever the app's colours */
.co-page::after { content: ""; position: absolute; inset: -100vmax; border: 100vmax solid var(--navy-deep); opacity: .72; pointer-events: none; z-index: 3; } /* what hangs over its edge is dimmed */
.co-ground { position: absolute; inset: 0; width: 100%; height: 100%; display: block; }
.co-layer { position: absolute; inset: 0; isolation: isolate; }
.co-tile { position: absolute; left: 0; top: 0; overflow: hidden; }
.co-tile > div { position: absolute; overflow: hidden; }
.co-tile img, .co-thing img { position: absolute; left: 0; top: 0; max-width: none; display: block; transform-origin: 0 0; }
.co-tile > i { position: absolute; inset: 0; }
.co-tile.waits > div { background: rgba(120, 130, 140, .25); }
.co-tile.away { opacity: .25; }
.co-tile.takes::after { content: ""; position: absolute; inset: 0; box-shadow: inset 0 0 0 4px var(--amber); border-radius: inherit; }
.co-ghost { z-index: 9999 !important; opacity: .92; pointer-events: none; box-shadow: var(--shadow-pop) !important; }
.co-thing { position: absolute; left: 0; top: 0; width: 0; height: 0; transform-origin: 0 0; }
.co-marks { position: absolute; inset: 0; z-index: 4; pointer-events: none; }
.co-picked { position: absolute; box-shadow: 0 0 0 2px var(--amber), 0 0 0 3px rgba(0, 0, 0, .3); }
.co-handle { position: absolute; right: -9px; bottom: -9px; width: 18px; height: 18px; box-sizing: border-box; border: 3px solid var(--amber); border-radius: 50%; background: #fff; box-shadow: 0 1px 4px rgba(0, 0, 0, .4); } /* on a photo of any colour */
@media (pointer: coarse) { .co-handle { right: -13px; bottom: -13px; width: 26px; height: 26px; } }
.co-line { position: absolute; border-radius: 2px; background: var(--amber); }
.co-guide { position: absolute; background: var(--amber); }
.co-empty { position: absolute; inset: 0; display: none; place-items: center; z-index: 5; }
.co-list { display: flex; align-items: center; gap: 6px; min-width: 0; max-width: 100%; overflow-x: auto; scrollbar-width: none; }
.co-list h3 { margin: 0 2px 0 8px; font: 600 var(--t-xs) var(--sans); color: var(--ink-3); }
.co-card, .co-shape { flex: none; display: flex; flex-direction: column; align-items: center; gap: 4px; width: 72px; padding: 5px 2px; border: 0; border-radius: var(--r-sm); background: none; color: var(--ink-2, var(--ink)); cursor: pointer; }
.co-card > span, .co-shape > span { display: grid; place-items: center; height: 60px; }
.co-card img { display: block; max-width: 60px; max-height: 60px; min-width: 12px; min-height: 40px; border-radius: 3px; background: var(--panel); }
.co-card.lost img { visibility: hidden; }
.co-card b, .co-shape b { max-width: 100%; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font: 500 var(--t-xs)/1.2 var(--sans); }
.co-shape b { white-space: normal; text-align: center; height: 2.4em; }
.co-shape > span { height: 40px; }
.co-shape i { box-sizing: border-box; border: 2px solid currentColor; border-radius: 3px; }
:is(.co-card, .co-shape):hover { background: var(--panel); } :is(.co-card, .co-shape)[aria-pressed="true"] { background: var(--picked); }
.co-card[aria-pressed="true"] img { outline: 2px solid var(--amber); outline-offset: 1px; }
.co-sheet { width: 64px; }
.co-two { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
.co-dots { display: flex; align-items: center; gap: 6px; }
.co-dot { width: 28px; height: 28px; flex: none; padding: 0; border: 1px solid var(--edge); border-radius: 50%; cursor: pointer; background: #fff; }
.co-dot[aria-pressed="true"] { outline: 2px solid var(--amber); outline-offset: 2px; }
.co-dot.p-plain { background: #FAF7F0; } .co-dot.p-kraft { background: #C8A47A; } .co-dot.p-dots { background: radial-gradient(#9AA8B5 1.3px, #fff 1.5px) 0 0 / 7px 7px; }
.co-dot.p-lines { background: repeating-linear-gradient(#fff 0 6px, #9CBBDD 6px 7px); } .co-dot.p-squares { background: linear-gradient(#9CBBDD 1px, transparent 1px) 0 0 / 7px 7px, linear-gradient(90deg, #9CBBDD 1px, #fff 1px) 0 0 / 7px 7px; } /* the papers as they are drawn */
.pc-chip.any { margin: 0; width: 28px; height: 28px; border: 3px solid; border-color: #E5484D #F5B700 #3BA55D #3B82F6; } /* every colour */
.co-border { display: flex; align-items: flex-end; gap: 4px; } .co-border c-slider { flex: 1; }
.co-edit .ph-ed-strip c-slider { width: 150px; } .co-edit .ph-ed-strip .pc-clear { width: 96px; }
.co-edit .ph-ed-strip .pc-stickers { flex: 0 1 auto; } .co-edit .ph-ed-strip .co-list { flex: 0 1 auto; }
.co-chooser { --wide: 860px; } .co-choose .ph-sq-grid { grid-template-columns: repeat(auto-fill, minmax(112px, 1fr)); }
@media (max-width: 720px) {
  .co-edit .ph-ed-strip { flex-wrap: wrap; justify-content: center; max-height: 168px; overflow-y: auto; }
  .co-edit .ph-ed-strip :is(.co-list, .pc-stickers) { flex: 1 1 100%; order: 9; }
  .co-edit .ph-ed-strip c-slider { width: 120px; } .co-edit .ph-ed-strip .co-dots { flex: 0 1 auto; max-width: 100%; flex-wrap: wrap; justify-content: center; }
  .co-edit .ph-ed-strip .pc-clear { width: 60px; }
  .co-edit .pc-text { width: 100%; }
  .co-edit .ph-ed-top .ph-ed-parts { overflow-x: auto; scrollbar-width: none; }
  .co-edit .ph-ed-parts button { flex: 1 0 auto; flex-direction: column; gap: 2px; padding: 0 9px; font-size: var(--t-xs); }
}
`);

const PARTS = [["Layout", "grid"], ["Shape", "rect"], ["Look", "fill"], ["Text", "text"], ["Stickers", "smile"], ["Photos", "photos"]];
const act = (label, ic, f, key) => iconButton(label, ic, f, { key });
let open = null; // the collage on the page
// the one whose photo is in the photo editor: as it was left, with its steps.
// { it, page, tile, given } (`given`: the edit made there, on its way in)
let away = null;

export const photoCollage = {
  frame: "app",
  service: "Photos",
  sub: true,
  // what was done is kept as it is done: a lock waits for the last of it
  flush: () => open?.flush(),
  // { id } one that is kept; { ids, template, size, title } a new one; `hidden`:
  // from Hidden; `together`: the shared album it is made in, by all who may add there
  render(p) {
    nowIn(Boolean(p.hidden));
    const ask = asks(p.together);
    within(p.together);
    let others = 0, it = null, at = null, part = "Layout", st = null, over = false, tools = false;
    const page = () => it.now.pages.find((x) => x.id === at) ?? it.now.pages[0];
    const wrong = (e) => { if (!over) fail(e); };
    const waits = el("div", { className: "ph-ed-waits", role: "status" });
    const strip = el("div", { className: "ph-ed-strip" }), middle = el("div", { className: "ph-ed-stage" }, waits);
    const undo = act("Undo", "undo", () => step(-1), "Ctrl+Z"), redo = act("Redo", "redo", () => step(1), "Ctrl+Shift+Z");
    const play = act("Play", "play", () => film?.play());
    play.hidden = true;
    let film = null;
    const out = el("c-button", { label: "Save as", size: "tiny", variant: "secondary", onclick: () => saveAs() });
    const done = el("c-button", { label: "Done", size: "tiny", onclick: () => back() });
    const buttons = () => { undo.disabled = !it?.canUndo; redo.disabled = !it?.canRedo; out.disabled = done.disabled = !it; };
    const back = () => (p.back ? go(p.back.name, p.back.params) : p.together ? go("photoTogether", { album: p.together }) : go("photoCollages"));
    photoCollage.back = () => { back(); return true; };

    // drawn anew, and the strip where what it says has changed
    // (`joined`: with another's changes, which take no field from under a hand)
    const drawn = (joined) => { moved(); st.draw(); buttons(); if (!joined || !strip.contains(document.activeElement)) controls(); };
    // another collage than the one being played
    const moved = (done_) => { if (film?.playing) film.stop(); if (done_ !== false) film?.look(); };
    const step = (way) => { if (it?.go(way)) drawn(); };
    // `f` on this page; told apart from a step while something is in hand
    const set = (f, done_ = true) => { it.set((c) => f(c.pages.find((x) => x.id === page().id)), done_); moved(done_); st.draw(); buttons(); };
    const change = (what, ids) => it.change(what, ids).then(() => true, (e) => { wrong(e); return false; });

    const thing = (what) => { const q = page(); return what?.piece ? q.pieces.find((x) => x.id === what.piece) : q.tiles.find((x) => x.id === what?.tile); };
    // one thing nearer to the front, or further back
    function order(way) {
      const what = st.picked;
      if (!what) return;
      set((q) => {
        const all = [...(q.free ? q.tiles : []), ...q.pieces].sort((a, b) => (a.z ?? 0) - (b.z ?? 0)), x = (what.piece ? q.pieces : q.tiles).find((y) => y.id === (what.piece ?? what.tile));
        const i = all.indexOf(x), j = Math.min(all.length - 1, Math.max(0, i + way));
        all.splice(j, 0, ...all.splice(i, 1));
        all.forEach((y, n) => { y.z = n + 1; });
      });
    }
    const touchedPiece = (f, done_) => { const id = st.picked?.piece; if (id) set((q) => { const x = q.pieces.find((y) => y.id === id); if (x) { f(x); if (done_ !== false) delete x.by; } }, done_); };
    function put(what) {
      const id = newPieceId(), n = page().pieces.length;
      set((q) => { q.pieces.push({ id, z: Math.max(0, ...q.pieces.map((x) => x.z ?? 0), ...q.tiles.map((x) => x.z ?? 0)) + 1, ...what, at: { x: 0.5, y: 0.5 + ((n % 5) - 2) * 0.04, ...what.at } }); });
      st.pick({ piece: id });
      return id;
    }
    const copy = () => { const x = thing(st.picked); if (st.picked?.piece) { const { id, by, ...rest } = structuredClone(x); put({ ...rest, at: { ...rest.at, x: rest.at.x + 0.04, y: rest.at.y + 0.04 }, z: undefined }); } };
    function remove() {
      const what = st.picked;
      if (!what) return;
      if (what.tile) change({ do: "remove", page: page().id, tile: what.tile });
      else set((q) => { q.pieces = q.pieces.filter((x) => x.id !== what.piece); });
    }

    function controls() {
      if (!it) return;
      const what = st.picked, x = thing(what);
      tools = Boolean(x);
      if (x && what.piece) {
        const has = { get: () => thing(st.picked) ?? x, set: touchedPiece, wrong, again: controls };
        strip.replaceChildren(...[...(x.kind === "words" ? wordsTools(has) : x.kind === "sticker" ? stickerTools(has) : []), el("i", { className: "ph-ed-line" }), ...pieceTools({ ...has, copy, order, remove })]);
      } else if (x) {
        const one = (f, done_) => { const id = st.picked?.tile; if (id) set((q) => f(q.tiles.find((t) => t.id === id)), done_); };
        strip.replaceChildren(...photoTools({ page, tile: () => thing(st.picked) ?? x, set: one, stage: st, order, remove, replace: () => replace(x.id), whole: editable(x) ? () => whole(x) : null, all: (f) => set((q) => q.tiles.forEach(f)), wrong }));
      } else {
        const has = { it, page, set, change, wrong, turn: controls };
        const of = {
          Layout: () => layout({ ...has, turn: null }).filter(Boolean), Shape: () => shape(has), Look: () => looks(has),
          Text: () => [el("c-button", { label: "Add text", icon: "plus", size: "small", onclick: () => { put({ kind: "words", ...lately }); write(); } }), styles()],
          Stickers: () => stickerStrip({ wrong, put: (s) => put({ kind: "sticker", ...s, at: { w: s.tall > 1 ? 0.25 / s.tall : 0.25 } }) }),
          Photos: () => pages({ ...has, show: (id) => { at = id; st.pick(null); drawn(); }, add: (id) => add(id) }),
        };
        strip.replaceChildren(...of[part]());
      }
    }
    const strips = new ResizeObserver(() => { if (!over) st?.fit(); });
    let lately = plainWords();
    const styles = () => { const b = el("c-button", { label: "Styles", size: "small", variant: "secondary", onclick: () => pickStyle(b, { text: "Abc", wrong, onpick: (s) => { lately = { ...plainWords(), ...s }; put({ kind: "words", ...lately }); write(); } }) }); return b; };
    const write = () => requestAnimationFrame(() => { const t = strip.querySelector(".pc-text textarea"); t?.focus({ preventScroll: true }); t?.select(); });

    // the photos for it, picked from the library as for an album
    async function choose(title) {
      const picker = p.together ? (await import("./together.js")).picker(p.together) : (await import("../albums.js")).picker, { popup } = await import("../../../kit/popup.js");
      return new Promise((got) => {
        const main = el("div", { className: "ph-main co-choose" });
        const box = popup({ title, className: "co-chooser", body: main, onclose: () => got([]) });
        picker(main, new Set(), { cancel: () => box.close(), add: async (ids) => { got(ids); box.close(); } }).catch(wrong);
      });
    }
    async function add(to) {
      const ids = await choose(to ? "Add photos" : "Photos for a new page");
      if (over || (!ids.length && to)) return;
      const n = it.now.pages.length;
      if (!await change(to ? { do: "add", page: to } : { do: "page", after: page().id }, ids)) return;
      if (!to && it.now.pages.length > n) { at = it.now.pages[it.now.pages.findIndex((x) => x.id === page().id) + 1].id; drawn(); }
    }
    // another photo in this one's place
    async function replace(id) {
      const [photo] = await choose("Replace with");
      if (!photo || over) return;
      try {
        const { collage } = await ask({ do: "collageNew", ids: [photo] }), t = collage.pages[0].tiles[0];
        set((q) => { const x = q.tiles.find((y) => y.id === id); for (const k of ["edit", "view", "faces", "kept"]) delete x[k]; for (const k of ["photo", "edit", "w", "h", "focus", "faces", "score", "color"]) if (t[k] !== undefined) x[k] = t[k]; });
        controls();
      } catch (e) { wrong(e); }
    }

    // a photo of the library in the photo editor: what is done there is this
    // collage's, and the photo itself stays as it is. (An editor that takes no
    // edit from elsewhere would change the photo; an album's is not in the library)
    const editable = (x) => Boolean(photoEdit.handed && !p.together && !x.kept);
    async function whole(x) {
      try { await it.flush(); } catch (e) { wrong(e); return; }
      if (over) return;
      const mine = away = { it, page: page().id, tile: x.id, given: Promise.resolve() };
      const give = async (recipe) => {
        const t = mine.it.now.pages.flatMap((q) => q.tiles).find((y) => y.id === x.id);
        if (!t) return;
        const { tile } = await ask({ do: "collageEdited", tile: { ...t, edit: recipe ?? undefined } });
        mine.it.set((c) => { for (const q of c.pages) { const i = q.tiles.findIndex((y) => y.id === x.id); if (i >= 0) q.tiles[i] = tile; } });
        await mine.it.flush();
      };
      go("photoEdit", { id: x.photo, view: p.hidden ? "hidden" : "timeline", handed: { recipe: thing({ tile: x.id })?.edit ?? null,
        give: (recipe) => (mine.given = mine.given.then(() => give(recipe)).catch(fail)), back: () => go("photoCollage", p) } });
    }

    async function saveAs() {
      const { menu } = await import("../../../kit/menu.js");
      const n = it.now.pages.length, one = it.now.pages.findIndex((x) => x.id === page().id) + 1;
      const save = (as, more = {}) => async () => {
        waits.textContent = "Saving…";
        try { await it.flush(); const r = await ask({ do: "download", collage: it.id, as, ...more }); if (r?.saved) toast("Saved"); } catch (e) { wrong(e); } finally { waits.textContent = ""; }
      };
      const phone = /Android/.test(navigator.userAgent);
      menu(out, [{ label: n > 1 ? "This page as JPEG" : "JPEG", onpick: save("jpeg", { page: one }) }, { label: n > 1 ? "This page as PNG" : "PNG", onpick: save("png", { page: one }) },
        n > 1 && !phone ? { label: "All pages as JPEG", onpick: save("jpeg", { pages: true }) } : null, { label: "PDF to print", onpick: save("pdf") },
        ...(film?.on ? [{ label: "Video", onpick: save("mp4") }, { label: "Video with music", onpick: save("mp4", { music: true }) }] : [])].filter(Boolean), { label: "Save as" });
    }

    const parts = el("c-tabs", { className: "ph-ed-parts", tabs: PARTS.map(([name, ic]) => ({ key: name, label: name, icon: ic })), active: part, onchange: (e) => { part = e.detail; if (st?.picked) st.pick(null); controls(); } });
    // a press on the tab that is open lets go of what is picked too
    parts.addEventListener("click", () => { if (tools && st?.picked) st.pick(null); });

    const keys = (e) => {
      if (!it || e.defaultPrevented || document.querySelector(".c-veil, .c-layer:not(.keep)") || e.target.closest?.("textarea, input:not([type=range])")) return;
      const k = e.key.toLowerCase(), hit = (f) => { e.preventDefault(); f(); }, far = e.shiftKey ? 20 : 2;
      if (e.ctrlKey || e.metaKey) {
        if (k === "z") hit(() => step(e.shiftKey ? 1 : -1)); else if (k === "y") hit(() => step(1)); else if (k === "d") hit(copy); else if (k === "s") hit(saveAs);
        return;
      }
      const range = e.target.matches?.("input"), stageHas = st.root.contains(e.target) || e.target === document.body;
      if (k === "tab" && stageHas && st.root === document.activeElement) hit(() => st.step(e.shiftKey ? -1 : 1));
      else if ((k === "delete" || k === "backspace") && st.picked) hit(remove);
      else if (k === "escape") hit(() => (film?.playing ? film.stop() : st.picked ? st.pick(null) : back()));
      else if (range) { /* the slider's own */ }
      else if (k.startsWith("arrow") && st.picked) hit(() => st.nudge(k === "arrowleft" ? -far : k === "arrowright" ? far : 0, k === "arrowup" ? -far : k === "arrowdown" ? far : 0));
      else if ((k === "+" || k === "=") && st.picked) hit(() => st.scaled(st.picked, 1.1));
      else if (k === "-" && st.picked) hit(() => st.scaled(st.picked, 1 / 1.1));
      else if (k === "]") hit(() => order(1)); else if (k === "[") hit(() => order(-1));
      else if (k === "e" && st.picked?.tile && editable(thing(st.picked))) hit(() => whole(thing(st.picked)));
      else if (k === "s" && !st.picked) hit(() => change({ do: "shuffle", page: page().id }));
      else if (k === "enter" && thing(st.picked)?.kind === "words") hit(write);
      else if (k === "pagedown" || k === "pageup") hit(() => { const all = it.now.pages, n = all[all.findIndex((x) => x.id === page().id) + (k === "pagedown" ? 1 : -1)]; if (n) { at = n.id; st.pick(null); drawn(); } });
    };
    document.addEventListener("keydown", keys);

    photoCollage.leave = () => {
      over = true;
      open = null;
      clearInterval(others);
      document.removeEventListener("keydown", keys);
      film?.stop();
      st?.leave();
      strips.disconnect();
      // its picture in the library is made behind the next screen
      it?.leave().then((made) => { if (made) { forgetMonths(); window.dispatchEvent(new CustomEvent("ph-collages")); } }, fail).finally(leftHidden);
      if (!it) leftHidden();
      within(null);
      forgetPhotos();
      forgetPieces();
      forgetStickers();
    };

    const late = setTimeout(() => { waits.textContent = p.id ? "Opening" : "Arranging"; }, 250);
    const was = away?.it.id === p.id ? away : null;
    away = null;
    (was ? was.given.then(() => ({ id: p.id, kept: true })) : p.id ? ask({ do: "collageOpen", id: p.id }).then((r) => ({ ...r, kept: true })) : ask({ do: "collageNew", ids: p.ids ?? [], template: p.template, size: p.size, title: p.title })).then((got) => {
      if (over) return;
      if (was) { it = was.it; it.again({ drawn, fail: wrong }); at = was.page; } else it = held(got, { drawn, fail: wrong, ask, together: Boolean(p.together) });
      open = it;
      // a lock brings the same collage back, not another one
      if (!p.id) { p.id = got.id; if (p.ids?.length) it.begin(); }
      st = makeStage(it, { page, wrong, edit: write, pick: () => controls(), room: () => ({ l: 20, r: 20, t: 12, b: Math.max(24, middle.getBoundingClientRect().bottom - strip.getBoundingClientRect().top + 16) }) });
      middle.prepend(st.root);
      film = moving({ ask, it, page, button: play, middle, waits, wrong, over: () => over });
      film.look();
      // what the others do comes in while it is open
      if (p.together) others = setInterval(() => { if (!document.hidden) it.look().catch(() => { /* asked again soon; a save that fails says so */ }); }, 5000);
      // the strip is as high as what is in it: the page has the rest
      strips.observe(strip);
      controls();
      buttons();
      if (was) { drawn(); st.pick({ tile: was.tile }); }
      if (!p.ids?.length && !got.kept) add(page().id);
    }, (e) => { wrong(e); if (!over) back(); }).finally(() => { clearTimeout(late); waits.textContent = ""; });
    buttons();
    return el("div", { className: "ph-edit co-edit c-dark" },
      el("div", { className: "ph-ed-top" }, act("Close", "x", back, "Esc"), parts, el("div", { className: "ph-ed-do" }, play, undo, redo, out, done)), middle, strip);
  },
};
