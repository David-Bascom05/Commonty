// The strip of small photos along the foot of an open one
// (docs/design/photos-everyday.md, Looking at one photo): the one shown in the
// middle, those beside it on both sides. Dragged, thrown or turned with the
// wheel it runs along them; a press goes to one. The arrows do the same for a
// keyboard and a screen reader, so to those it is not there.
"use strict";

export const PITCH = 44; // from one to the next, CSS pixels
// how many on each side reach the edge of a strip so wide
export const sides = (width) => Math.ceil(width / 2 / PITCH) + 1;
// moved by `off` from the middle: how many photos that is, and what is left
export function along(off) {
  const n = Math.round(-off / PITCH);
  return { n: n || 0, off: off + n * PITCH };
}
const SLOW = 0.02; // px a ms: a throw has come to rest

// `beside(n)`: { id, small(wanted) } of the one n places on, `small` giving
// its little picture or null, or nothing where there is none; `go(n, quick)`:
// that one is shown now, `quick` while it runs on, and once more with 0 as it
// comes to rest
export function strip({ beside, go }) {
  const make = (c) => Object.assign(document.createElement("div"), { className: c });
  const box = make("ph-strip"), row = make("ph-strip-row"), here = new Map(); // id -> its square
  box.ariaHidden = "true";
  box.append(row);
  let off = 0, finger = null, run = 0, turned = 0, gone = false;

  // it waits for who shows the photo to say that it is there (`begin`): till
  // then the device has nothing else to do than that
  let begun = false;
  const draw = () => { if (begun) drawn(); };
  function drawn() {
    if (gone) return;
    const k = sides(innerWidth), seen = new Set();
    for (let n = -k; n <= k; n++) {
      const one = beside(n);
      if (!one) continue;
      seen.add(one.id);
      let b = here.get(one.id);
      if (!b) {
        here.set(one.id, b = make("ph-small"));
        const mine = b;
        one.small(() => here.get(one.id) === mine).then((img) => { if (img && here.get(one.id) === mine) mine.append(img.isConnected ? img.cloneNode() : img); });
        row.append(b);
      }
      b.classList.toggle("on", n === 0);
      b.style.transform = `translateX(${n * PITCH}px)`;
    }
    for (const [id, b] of here) if (!seen.has(id)) { b.remove(); here.delete(id); }
    // one alone needs no strip
    box.hidden = seen.size < 2;
  }
  const place = () => { row.style.transform = off ? `translateX(${off}px)` : ""; };
  // as far as it is drawn, and no further than the last one
  function moved(to) {
    const at = along(to);
    let n = at.n;
    while (n && !beside(n)) n -= Math.sign(n);
    off = n === at.n ? at.off : 0;
    if (!off && n !== at.n) at.end = true;
    // at the last one the strip goes no further that way
    if (off && !beside(-Math.sign(off))) { off = 0; at.end = true; }
    if (n) go(n, true);
    place();
    return !at.end;
  }
  const rest = () => { cancelAnimationFrame(run); run = 0; off = 0; place(); go(0, false); };
  function thrown(v) {
    let t0 = performance.now();
    const step = (t) => {
      const ms = Math.min(50, t - t0);
      t0 = t;
      v *= Math.exp(-ms / 260);
      if (Math.abs(v) < SLOW || !moved(off + v * ms)) { rest(); return; }
      run = requestAnimationFrame(step);
    };
    run = requestAnimationFrame(step);
  }
  box.addEventListener("pointerdown", (e) => {
    if (e.button || finger) return;
    cancelAnimationFrame(run);
    finger = { id: e.pointerId, from: e.clientX, x: e.clientX, t: e.timeStamp, v: 0, moved: run !== 0 };
    run = 0;
    try { box.setPointerCapture(e.pointerId); } catch { /* it is gone */ }
  });
  box.addEventListener("pointermove", (e) => {
    if (finger?.id !== e.pointerId) return;
    if (!finger.moved && Math.abs(e.clientX - finger.from) < 6) return;
    finger.moved = true;
    const dx = e.clientX - finger.x, ms = Math.max(1, e.timeStamp - finger.t);
    finger.v = finger.v * 0.6 + (dx / ms) * 0.4;
    Object.assign(finger, { x: e.clientX, t: e.timeStamp });
    moved(off + dx);
  });
  const up = (e) => {
    const f = finger;
    if (f?.id !== e.pointerId) return;
    finger = null;
    if (!f.moved) {
      const r = box.getBoundingClientRect(), { n } = along(-(e.clientX - r.left - r.width / 2));
      if (e.type === "pointerup" && n && beside(n)) go(n, false);
      return;
    }
    const still = e.timeStamp - f.t > 80 || matchMedia("(prefers-reduced-motion: reduce)").matches;
    if (!still && Math.abs(f.v) > 0.2) thrown(f.v); else rest();
  };
  box.addEventListener("pointerup", up);
  box.addEventListener("pointercancel", up);
  // the wheel over it runs along, and does not zoom the photo
  let calm = 0;
  box.addEventListener("wheel", (e) => {
    e.preventDefault();
    e.stopPropagation();
    turned += (Math.abs(e.deltaX) > Math.abs(e.deltaY) ? e.deltaX : e.deltaY) * (e.deltaMode === 1 ? 16 : 1);
    const n = Math.trunc(turned / 100);
    if (!n || !beside(Math.sign(n))) return;
    turned -= n * 100;
    moved(-n * PITCH);
    clearTimeout(calm);
    calm = setTimeout(rest, 160);
  }, { passive: false });
  return { el: box, draw, begin() { if (begun || gone) return; begun = true; drawn(); }, get busy() { return Boolean(finger || run); }, leave() { begun = true; gone = true; cancelAnimationFrame(run); clearTimeout(calm); finger = null; here.clear(); } };
}
