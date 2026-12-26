"use strict";

// The tours in the panel (docs/design/monty.md, Tours in the panel): an app's
// own script of pages to open, controls to show and lines to say, played one
// stop at a time. Monty clicks nothing: the person does. No page elements
// here but `ring`, so the tests use the rest.

import { helps } from "./help.js";

// the controls the screens mark (`data-monty`). A tour that shows any other
// is not offered; a test holds each line to the screens
export const CONTROLS = ["git.new-repo-button", "music.import-button", "music.outputs-button", "pages.new-page", "projects.new-issue", "settings.add-device-button", "files.search", "files.table", "movies.import", "movies.tabs", "photos.backup-panel", "photos.import-tab", "photos.nav", "settings.add-box-button", "settings.apps-list"];

const shown = (id) => CONTROLS.includes(id);
const plays = (s, can) => ({
  say: () => true,
  end: () => true,
  go: () => can.includes(s.place) && !Object.keys(s.params ?? {}).length,
  point: () => shown(s.control),
  wait: () => s.event.on === "clicked" && shown(s.event.control),
})[s.step]?.() ?? false;

// those of the registry's that play from start to end in this window
export const runnable = (tours, can) => tours.filter((t) => t.steps.every((s) => plays(s, can)));

// a script as its stops: the place to open first, a line, the control it is
// about, and whether pressing that goes on
export function stops(tour) {
  const out = [];
  let place = null;
  for (const s of tour.steps) {
    if (s.step === "go") place = s.place;
    if (s.step === "say" || s.step === "point") { out.push({ place, text: s.text, control: s.control ?? null, press: false }); place = null; }
    if (s.step === "wait" && out.at(-1)?.control === s.event.control) out.at(-1).press = true;
  }
  return out;
}

export const label = (tour) => (/^tour\b/i.test(tour.title) ? tour.title : `Show me: ${tour.title}`);

const AROUND = /\b(show me (a)?round|tour)\b/i;

// the page's own tour, where it has one
export const here = (tours, app) => tours.filter((t) => t.id === `${app}.tour`);

// the tours for a message: "show me around" is the page's own, or else all
// of them; a question gets the one about it, found as the guides are
export function offered(tours, text, app) {
  if (AROUND.test(text)) {
    const own = here(tours, app);
    return own.length ? own : tours.filter((t) => /^tour\b/i.test(t.title)).slice(0, 6);
  }
  const pages = new Map(tours.map((t) => [t.id, { id: t.id, title: t.title, description: t.description, body: "" }]));
  return helps(pages, text, 1).map((f) => tours.find((t) => t.id === f.id));
}

// the frame around a control, kept on it as the page moves under it; returns
// what takes it off
export function ring(root, control) {
  const frame = document.createElement("div");
  frame.className = "m-ring";
  root.append(frame);
  let on = true;
  const follow = () => {
    if (!on) return;
    const r = control.getBoundingClientRect();
    frame.hidden = !control.isConnected || !r.width;
    Object.assign(frame.style, { left: `${r.left - 6}px`, top: `${r.top - 6}px`, width: `${r.width + 12}px`, height: `${r.height + 12}px` });
    requestAnimationFrame(follow);
  };
  control.scrollIntoView({ block: "nearest" });
  follow();
  return () => { on = false; frame.remove(); };
}
