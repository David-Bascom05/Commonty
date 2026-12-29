// A row pushed aside with a finger, to either side: past a third of its width,
// or quickly, its message is archived; less, and it goes back. Up and down
// stays the list's own scrolling
import { el, icon } from "../../kit/dom.js";

// `may`: whether this row can be pushed now; `done`: it was pushed away;
// `begins`: it moves, so the press is nothing else. Says whether the last
// press was a push, for the click that follows it
export function swipes(row, { may, done, begins }) {
  let pushed = false;
  row.addEventListener("pointerdown", (from) => {
    pushed = false;
    if (from.pointerType !== "touch" || !from.isPrimary || !may()) return;
    let shown = null, by = 0, turn = 0;
    const listens = new AbortController(), on = (type, f) => row.addEventListener(type, f, { signal: listens.signal });
    const rest = (to, then) => {
      listens.abort();
      if (!shown) return;
      const slide = row.animate([{ transform: `translateX(${by}px)` }, { transform: `translateX(${to}px)` }], { duration: matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 140, easing: "ease-out" });
      row.style.transform = `translateX(${to}px)`;
      const over = () => {
        row.classList.remove("pushed");
        row.style.transform = "";
        shown.remove();
        then?.();
      };
      slide.finished.then(over, over);
    };
    on("pointermove", (e) => {
      if (e.pointerId !== from.pointerId) return;
      const x = e.clientX - from.clientX, y = e.clientY - from.clientY;
      if (!shown) {
        if (Math.abs(x) < 12 || Math.abs(x) < Math.abs(y) * 1.5) return;
        pushed = true;
        begins();
        row.setPointerCapture(e.pointerId);
        shown = el("span", { className: "pushed-to", ariaHidden: "true" }, icon("box"), el("span", { text: "Archive" }));
        row.append(shown);
        row.classList.add("pushed");
        turn = e.timeStamp;
      }
      by = x;
      row.style.transform = `translateX(${x}px)`;
      shown.classList.toggle("left", x < 0);
    });
    on("pointerup", (e) => {
      const width = row.clientWidth, quick = Math.abs(by) > 60 && e.timeStamp - turn < 250;
      if (shown && (Math.abs(by) > width / 3 || quick)) rest(Math.sign(by) * width, done);
      else rest(0);
    });
    on("pointercancel", () => rest(0));
  });
  return () => pushed;
}
