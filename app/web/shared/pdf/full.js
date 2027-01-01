// The PDF alone on the whole screen, a page at a time (two, where they stand
// side by side): for reading, and to show it to others. Where the system refuses
// that, it fills the app's window.
//
//   pdfFull(root, pages, { row, first, count, onEnter, onLeave })
//     ->  { enter(), leave(), on(), place(), close() }
//
// - row(page): which screenful a page is on; first(row): its first page; count(): how many screenfuls
// - place(): the screenful shown stands where it belongs again, once the pages have another size
// - onEnter(): it fills the screen; onLeave(page): it no longer does, and `page` was shown
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";

const REST = 2500;         // the pointer and the button go once nothing moved for so long (ms)

export function pdfFull(root, pages, { row, first, count, onEnter, onLeave }) {
  let is = false;
  let fills = false;         // the window, not the screen
  let at = 0;                // the screenful shown
  let quiet = 0;
  const out = el("c-button", { label: "Leave full screen", variant: "secondary", size: "small", onclick: () => leave() });
  const over = el("div", { className: "pdfv-over" }, out);

  const place = () => pages.scrollTo(0, at * pages.clientHeight);
  function turn(to) {
    at = Math.max(0, Math.min(count() - 1, to));
    place();
  }
  // the pages have another size once they fill the screen, and when a second screen has another
  const sized = watchSizes(() => { if (is) place(); });

  function stir() {
    root.classList.remove("pdfv-still");
    clearTimeout(quiet);
    quiet = setTimeout(() => root.classList.add("pdfv-still"), REST);
  }
  function keys(e) {
    if (e.key === "Tab") { stir(); return; }
    if (e.ctrlKey || e.metaKey || e.altKey) return;
    // a button's own keys are its own
    if ((e.key === " " || e.key === "Enter") && out.contains(document.activeElement)) return;
    const to = { ArrowRight: at + 1, ArrowDown: at + 1, PageDown: at + 1, " ": at + (e.shiftKey ? -1 : 1), Enter: at + 1,
      ArrowLeft: at - 1, ArrowUp: at - 1, PageUp: at - 1, Backspace: at - 1, Home: 0, End: count() - 1 }[e.key];
    if (e.key !== "Escape" && to === undefined) return;
    e.preventDefault();
    e.stopPropagation();
    if (to === undefined) leave(); else turn(to);
  }
  // a click turns on, and back on the left third; a link on the page is followed
  function click(e) {
    if (e.target.closest("button")) return;
    turn(at + (e.clientX < root.clientWidth / 3 ? -1 : 1));
  }
  let rolled = 0;
  function wheel(e) {
    e.preventDefault();
    e.stopPropagation();
    // one page for one push of the wheel, however many events a touchpad makes of it
    if (Math.abs(e.deltaY) < 4 || performance.now() - rolled < 250) return;
    rolled = performance.now();
    turn(at + Math.sign(e.deltaY));
  }

  function changed() {
    const now = fills || document.fullscreenElement === root;
    if (now === is) return;
    is = now;
    root.classList.toggle("pdfv-full", is);
    const does = is ? "addEventListener" : "removeEventListener";
    window[does]("keydown", keys, true);
    root[does]("pointermove", stir);
    pages[does]("click", click);
    pages[does]("wheel", wheel, { passive: false, capture: true });
    if (is) {
      root.append(over);
      sized.observe(pages);
      onEnter();
      stir();
      place();
    } else {
      clearTimeout(quiet);
      root.classList.remove("pdfv-still");
      over.remove();
      sized.disconnect();
      onLeave(first(at));
    }
  }
  document.addEventListener("fullscreenchange", changed);

  async function enter(page) {
    at = row(page);
    try { await root.requestFullscreen(); } catch { fills = true; changed(); }
  }
  const leave = () => { if (fills) { fills = false; changed(); } else if (document.fullscreenElement === root) document.exitFullscreen().catch(() => {}); }; // it has left by itself

  return { enter, leave, on: () => is, place,
    // to a page a link leads to
    to: (page) => turn(row(page)),
    close() {
      leave();
      document.removeEventListener("fullscreenchange", changed);
      if (is) { is = false; window.removeEventListener("keydown", keys, true); }
      clearTimeout(quiet);
      sized.disconnect();
    } };
}
