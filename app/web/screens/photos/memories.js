// Memories (docs/design/photos.md, Memories: the spec): the row above the
// timeline, there only on a day that has some; one opened, a quiet slideshow
// that stops at a touch; and in Settings, what is never to be in one again.
// Which there are is the device's (photos_memories.rs), asked for anew each
// time, so one hidden or put away is gone with the next answer.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail, toast } from "../../app.js";
import { iconButton } from "../../shared/photo/parts.js";
import { noted, ownThumbs, picture, ready, thumb, tileUrl } from "./photos.js";
import { addTo } from "./pick.js";

const ask = (action) => invoke("photos", { action });
// the person's own day, not London's
export const today = (d = new Date()) => `${d.getFullYear()}-${String(d.getMonth() + 1).padStart(2, "0")}-${String(d.getDate()).padStart(2, "0")}`;
const SHOWN_FOR = 5000; // each photo
const HIGH = 168, UNDER = 20; // the row, and what is left under it

// the last answer: coming back to Photos finds the row where it was
let last = { day: "", all: [] };
const read = async () => {
  const day = today();
  const all = await ask({ do: "memories", day });
  for (const m of all) noted(m.photos);
  return (last = { day, all });
};

// The row. `grown` is called when it came or went, for the grid to be laid
// out again under it
export function memoriesRow(grown) {
  const row = el("div", { className: "ph-memories", role: "list", ariaLabel: "Memories" });
  const draw = () => {
    row.replaceChildren(...last.all.map((m) => {
      const cover = m.photos[0].id;
      const b = el("button", { type: "button", className: m.seen ? "ph-memory seen" : "ph-memory", onclick: () => go("photoMemory", { key: m.key }) }, // a whole card
        el("span", { className: "ph-memory-words" }, el("b", { text: m.title }), el("span", { text: m.under })));
      ready().then(() => thumb(ownThumbs, tileUrl(cover), () => b.isConnected)).then((img) => { if (img && b.isConnected) b.prepend(img.cloneNode()); }, () => {}); // its words stand there without it
      return el("div", { role: "listitem" }, b);
    }));
  };
  const high = () => (last.day === today() && last.all.length ? HIGH + UNDER : 0);
  if (high()) draw();
  return {
    el: row,
    high,
    read: () => {
      const had = high(), was = JSON.stringify(last.all);
      // without an answer there is no row: nothing is said of it
      return read().catch((e) => { last = { day: "", all: [] }; console.info("photos: memories", e); }).then(() => {
        if (JSON.stringify(last.all) !== was) draw();
        if (high() !== had) grown(high() - had);
      });
    },
  };
}

// one thing that is never to be in a memory again, put away in one press
const never = (m, done) => {
  const put = (action, what) => () => ask({ do: "memoryAway", ...action }).then(({ key }) => {
    toast(`Never again: ${what}`, { undo: () => ask({ do: "memoryBack", key }).catch(fail) });
    done();
  }, fail);
  return [
    { heading: "Never again" },
    // (then and now is two days years apart: between them is a life)
    ...(m.kind === "thenAndNow" ? [] : [{ label: m.days, icon: "calendar", onpick: put({ from: m.from, to: m.to }, m.days) }]),
    ...(m.place ? [{ label: m.place.name ?? "This place", icon: "globe", onpick: put({ place: m.place }, m.place.name ?? "This place") }] : []),
  ];
};

// A video of these photos, made behind whatever the person goes on with, and
// told when it is there
async function makeVideo(ids, title, music) {
  try {
    if (!(await ask({ do: "memoryVideo", ids, title, music })).started) return;
    toast("Making the video…", { undo: () => ask({ do: "memoryVideoStop" }).catch(fail), undoLabel: "Stop" });
    for (;;) {
      await new Promise((done) => setTimeout(done, 1000));
      const s = await ask({ do: "memoryVideoState" });
      if (s.running) continue;
      if (s.failed) fail(s.failed);
      if (s.made) toast("The video is in Photos");
      return;
    }
  } catch (e) { fail(e); }
}

// One memory. It goes on by itself until it is touched; then it is the
// person's to go through
export const photoMemory = {
  frame: "app",
  service: "Photos",
  render(p) {
    let list = [], at = 0, timer = 0, left = false, films = false, playing = false, memory = null;
    const stage = el("div", { className: "ph-memory-stage" });
    const title = el("h1"), under = el("span");
    const back = () => go("photos", {});
    const bars = el("div", { className: "ph-memory-bars", ariaHidden: "true" });
    const play = iconButton("Play", "play", () => (playing ? stop() : start()), { key: "Space" });
    const more = iconButton("More", "more");
    import("../../kit/menu.js").then(({ menuButton }) => menuButton(more, () => [
      { label: "Make an album", icon: "folder", onpick: () => addTo(null, list.map((e) => e.id), memory.title).catch(fail) },
      { label: "Make a collage", icon: "grid", onpick: () => go("photoCollage", { ids: list.map((e) => e.id), title: memory.title, back: { name: "photoMemory", params: p } }) },
      ...(films ? [{ label: "Make a video", icon: "film", onpick: () => film(false) }, { label: "Make a video with music", icon: "music", onpick: () => film(true) }] : []),
      "-", ...never(memory, back)]), fail);
    const film = (music) => { stop(); makeVideo(list.map((e) => e.id), memory.title, music); };
    ask({ do: "memoryVideoState" }).then((s) => { films = s.can; }, (e) => console.info("photos: videos", e));
    const page = el("div", { className: "ph-memory-page", tabIndex: -1 }, stage,
      el("div", { className: "ph-memory-head" }, iconButton("Back", "back", back, { key: "Esc" }), el("div", { className: "ph-memory-title" }, title, under), play, more), bars,
      iconButton("Previous", "back", () => step(-1), { className: "ph-step" }), iconButton("Next", "back", () => step(1), { className: "ph-step ph-next" }));

    const said = () => {
      page.classList.toggle("playing", playing);
      play.ariaLabel = playing ? "Stop" : "Play";
      play.title = `${play.ariaLabel} (Space)`;
      play.replaceChildren(iconButton("", playing ? "pause" : "play").firstElementChild);
      bars.replaceChildren(...list.map((_, i) => el("i", { className: i < at ? "done" : i === at ? "now" : "" })));
    };
    let asked = 0;
    async function show(i) {
      clearTimeout(timer);
      at = i;
      said();
      const n = ++asked, { id } = list[i];
      const img = await picture(id);
      if (left || n !== asked) return;
      // one that does not come is passed over while it goes on by itself
      const own = img?.cloneNode() ?? el("p", { text: "This photo could not be read just now" });
      own.dataset.id = id;
      const old = [...stage.children];
      stage.append(own);
      requestAnimationFrame(() => own.classList.add("in"));
      setTimeout(() => { for (const o of old) o.remove(); }, 900);
      if (list[i + 1]) picture(list[i + 1].id);
      next();
    }
    // it ends at its last photo
    const next = () => { clearTimeout(timer); if (playing) timer = setTimeout(() => (at + 1 < list.length ? show(at + 1) : stop()), SHOWN_FOR); };
    const stop = () => { playing = false; clearTimeout(timer); said(); };
    const start = () => { playing = true; if (at === list.length - 1) show(0); else { said(); next(); } };
    const step = (way) => { stop(); if (list[at + way]) show(at + way); };

    stage.addEventListener("pointerup", () => (playing ? stop() : undefined));
    page.addEventListener("keydown", (e) => {
      const does = { Escape: back, ArrowLeft: () => step(-1), ArrowRight: () => step(1), " ": () => (playing ? stop() : start()) }[e.key];
      if (!does || e.defaultPrevented || (e.key === " " && e.target.closest("button"))) return;
      e.preventDefault();
      does();
    });
    // what is there now: one hidden, deleted or put away meanwhile, on any
    // device, leaves it at once
    const look = async (first) => {
      let m;
      try { m = (await read()).all.find((x) => x.key === p.key); } catch (e) { if (first) fail(e); }
      if (left) return;
      if (!m) { back(); return; }
      memory = m;
      const now = list[at]?.id;
      list = m.photos;
      title.textContent = m.title;
      under.textContent = m.under;
      if (first) return;
      const still = list.findIndex((e) => e.id === now);
      if (still < 0) show(Math.min(at, list.length - 1)); else { at = still; said(); }
    };
    ready().then(() => look(true)).then(() => {
      if (left || !memory) return;
      page.focus();
      playing = true;
      show(0);
      ask({ do: "memorySeen", key: memory.key, day: today() }).catch((e) => console.info("photos: memory seen", e));
    }, fail);
    photoMemory.changed = (services) => { if (services.includes("photos") && memory) look(false); };
    photoMemory.leave = () => { left = true; clearTimeout(timer); };
    // the phone's own way back
    photoMemory.back = () => { back(); return true; };
    return page;
  },
};

// In Settings: what was put away for good, each to take back
export function awayList() {
  const rows = el("div", { className: "card rows" });
  const list = el("section", { className: "sect ph-away", hidden: true }, el("h2", { text: "Never in memories" }), rows);
  const show = (all) => {
    list.hidden = !all.length;
    rows.replaceChildren(...all.map((a) => el("c-row", { icon: "clock", title: a.name, action: "Take back", onaction: () => ask({ do: "memoryBack", key: a.key }).then(show, fail) })));
  };
  return { list, start: () => ask({ do: "memoriesAway" }).then(show, fail) };
}
