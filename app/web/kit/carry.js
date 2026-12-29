"use strict";

// Something drawn with the mouse onto a place that takes it. The browser's own
// dragging does not work in every app window. `over(x, y)`: the element there
// that would take it, or null; it has the class "over" meanwhile, and `r`
// "moved". `drop(place)`: let go on it. Esc puts it back
export const FAR = 5; // so many pixels are a drag and no press
export function carry(r, { over, drop }) {
  r.addEventListener("pointerdown", (d) => {
    if (d.button || d.pointerType !== "mouse") return;
    let on = null, far = false;
    const mark = (to) => { on?.classList.remove("over"); on = to; on?.classList.add("over"); };
    const move = (m) => {
      if (!far && Math.hypot(m.clientX - d.clientX, m.clientY - d.clientY) < FAR) return;
      far = true;
      r.classList.add("moved");
      mark(over(m.clientX, m.clientY));
    };
    const end = () => {
      for (const [type, f] of all) document.removeEventListener(type, f, true);
      mark(null);
      r.classList.remove("moved");
    };
    const up = () => {
      const to = on;
      end();
      if (!far) return;
      // it was no press on what it was held by: the click of this release goes nowhere, the next press's does
      const stop = (c) => { c.preventDefault(); c.stopPropagation(); off(); };
      const off = () => { document.removeEventListener("click", stop, true); document.removeEventListener("pointerdown", off, true); };
      document.addEventListener("click", stop, true);
      document.addEventListener("pointerdown", off, true);
      setTimeout(off);
      if (to) drop(to);
    };
    const key = (k) => { if (k.key === "Escape") { k.preventDefault(); k.stopPropagation(); end(); } };
    const all = [["pointermove", move], ["pointerup", up], ["pointercancel", end], ["keydown", key], ["selectstart", (s) => s.preventDefault()]];
    for (const [type, f] of all) document.addEventListener(type, f, true);
  });
}
