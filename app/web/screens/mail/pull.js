// The list pulled down with a finger from its top: new mail is looked for. The
// rows go down with the finger, and a ring stands above them until it is done
import { el } from "../../kit/dom.js";

const FAR = 64, MOST = 96;

// `box` scrolls; `may`: whether it can be pulled now; `look`: a promise
export function pulls(box, { may, look }) {
  const ring = el("div", { className: "pulled", role: "status", ariaLabel: "Looking for new mail", hidden: true }, el("span", { className: "c-spin" }));
  box.before(ring);
  let looking = false;
  const at = (y) => {
    ring.hidden = !y;
    ring.style.height = `${y}px`;
    ring.style.opacity = String(Math.min(1, y / FAR));
  };
  box.addEventListener("touchstart", (from) => {
    if (looking || from.touches.length > 1 || box.scrollTop > 0 || !may()) return;
    const { clientX, clientY } = from.touches[0], listens = new AbortController();
    let by = 0, down = null;
    const on = (type, f, more) => box.addEventListener(type, f, { signal: listens.signal, ...more });
    const end = async (go) => {
      listens.abort();
      if (!go || by < FAR) { at(0); return; }
      looking = true;
      at(FAR);
      // long enough to be seen, and never long: what comes later is drawn then
      const wait = (ms) => new Promise((r) => { setTimeout(r, ms); });
      await Promise.race([Promise.all([look(), wait(400)]), wait(8000)]).catch((e) => console.error("mail: the pull", e));
      looking = false;
      at(0);
    };
    on("touchmove", (e) => {
      const y = e.touches[0].clientY - clientY, x = Math.abs(e.touches[0].clientX - clientX);
      // the first way it goes is what it is: down is a pull, all else the list's
      if (down === null && Math.max(Math.abs(y), x) > 8) down = y > x && box.scrollTop <= 0;
      if (down === false || box.scrollTop > 0) { end(false); return; }
      if (!down) return;
      // a page that was busy a moment is not let hold it: at its top the list goes nowhere all the same
      if (e.cancelable) e.preventDefault();
      by = Math.max(0, Math.min(MOST, y / 2));
      at(by);
    }, { passive: false });
    on("touchend", () => end(true));
    on("touchcancel", () => end(false));
  }, { passive: true });
}
