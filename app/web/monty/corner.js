"use strict";

// Monty's corner: his place never changes, the page makes room (corner.css).
// While he is out the root has `monty-out` and nothing that can be pressed
// lies there. What stands in his corner gives way as he comes out, or as the
// first page with something there opens: a button on its own goes up over him
// (kind up), a bar ends beside him (kind bar). In place at once for a press,
// it only looks as if it were still on its way. The whole scene the first
// time in an app, then the short one. Styles alone: nothing here measures

const root = document.documentElement;
const SHORT = "corner-shove";
const WHOLE = "corner-scene";
const MINE = /^(corner-(shove|scene)|m-(up|bar|wand|hat|spark|eyes))/;
const met = new Set(); // the apps whose first scene was played
let app = "";
let began = 0; // the slide under way, and until when
let until = 0;
let typed = -1e9;
let at = null; // the mouse, while it is over the corner
let pressed = false;

const still = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
const sliding = () => performance.now() < until;
const inCorner = (e) => innerWidth - e.clientX < 180 && innerHeight - e.clientY < 180;
const disarm = () => { if (!sliding()) root.classList.remove(SHORT, WHOLE); };
// ready for what the page draws in its first moments, not for later
let ready = 0;
function arm() {
  clearTimeout(ready);
  root.classList.remove(SHORT, WHOLE);
  root.classList.add(met.has(app) ? SHORT : WHOLE);
  ready = setTimeout(disarm, 1500);
}

// on the days of his hat it needs its room too
export const wears = (yes) => root.classList.toggle("monty-hat", yes);

// he comes out (true) or is tucked away (false)
export function out(yes) {
  const was = root.classList.contains("monty-out");
  root.classList.toggle("monty-out", yes);
  root.classList.remove(SHORT, WHOLE, "corner-back");
  delete root.dataset.shoved;
  until = 0;
  if (still() || was === yes) return;
  if (yes) arm();
  else {
    // the room given back, over the same way
    root.classList.add("corner-back");
    setTimeout(() => root.classList.remove("corner-back"), 450);
  }
}

// a page of `name` opens. Nothing moves while someone types or has the mouse
// where it would be pressed
export function opens(name) {
  app = name;
  if (sliding()) return;
  if (root.classList.contains("monty-out") && !still() && !pressed && !at && performance.now() - typed > 1000) arm();
  else root.classList.remove(SHORT, WHOLE);
}

const slides = (e) => e.getAnimations({ subtree: true }).filter((a) => a.animationName?.startsWith(SHORT) || a.animationName?.startsWith(WHOLE));
// what was drawn again in the middle of its slide goes on where that was
export function carry(e) {
  if (sliding()) for (const a of slides(e)) a.currentTime = performance.now() - began;
}

// `pushes(kind, whole)`: his own part, as something starts to give way
export function watch(on, pushes) {
  const mine = (e) => !e.pseudoElement && !e.target.closest("#monty") && (e.animationName.startsWith(SHORT) || e.animationName.startsWith(WHOLE));
  const kindOf = (e) => getComputedStyle(e.target).getPropertyValue("--corner-kind").trim();
  on(document, "animationstart", (e) => {
    if (!mine(e) || sliding()) return;
    const whole = e.animationName.startsWith(WHOLE);
    const kind = kindOf(e);
    began = performance.now();
    until = began + (whole ? 1000 : 400) + (kind === "up" ? 350 : 0);
    met.add(app);
    pushes(kind, whole);
  });
  on(document, "animationend", (e) => {
    if (!mine(e)) return;
    const done = new Set((root.dataset.shoved ?? "").split(" ").filter(Boolean)).add(kindOf(e));
    root.dataset.shoved = [...done].join(" ");
    root.classList.remove(WHOLE);
  });
  on(window, "keydown", (e) => { if (e.target.matches?.("input, textarea, [contenteditable]")) { typed = performance.now(); disarm(); } }, { capture: true });
  on(window, "pointermove", (e) => { at = e.pointerType !== "touch" && inCorner(e) ? e : null; if (at) disarm(); });
  // pressed on its way: all of it waits under the finger, so the press is its own
  on(window, "pointerdown", (e) => {
    pressed = true;
    if (!sliding() || e.target.closest?.("#monty")) return;
    const held = document.getAnimations().filter((a) => MINE.test(a.animationName ?? "") && a.playState === "running");
    for (const a of held) a.pause();
    window.addEventListener("pointerup", () => setTimeout(() => held.forEach((a) => { if (a.playState === "paused") a.play(); }), 50), { once: true });
  }, { capture: true });
  for (const kind of ["pointerup", "pointercancel"]) on(window, kind, () => { pressed = false; }, { capture: true });
}
