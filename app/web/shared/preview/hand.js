// A flat picture under the hand: moved by a drag, closer by the wheel, two
// fingers or the keys, whole again by a double press.
"use strict";

export function hand(canvas, { ready, size, closer, shift, fit, press }) {
  const down = new Map(), local = (e) => { const r = canvas.getBoundingClientRect(); return [e.clientX - r.left, e.clientY - r.top]; };
  let far = 0;
  canvas.addEventListener("pointerdown", (e) => { if (!down.size) far = 0; down.set(e.pointerId, local(e)); canvas.setPointerCapture(e.pointerId); canvas.classList.add("held"); });
  canvas.addEventListener("pointermove", (e) => {
    const was = down.get(e.pointerId), now = local(e);
    if (!was || !ready()) return;
    far += Math.hypot(now[0] - was[0], now[1] - was[1]);
    if (down.size === 2) {
      const [, other] = [...down].find(([id]) => id !== e.pointerId), apart = (a) => Math.max(1, Math.hypot(a[0] - other[0], a[1] - other[1]));
      closer(apart(now) / apart(was), (now[0] + other[0]) / 2, (now[1] + other[1]) / 2);
      shift((now[0] - was[0]) / 2, (now[1] - was[1]) / 2);
    } else shift(now[0] - was[0], now[1] - was[1]);
    down.set(e.pointerId, now);
  });
  for (const end of ["pointerup", "pointercancel"]) {
    canvas.addEventListener(end, (e) => {
      const one = down.size === 1 && down.has(e.pointerId);
      down.delete(e.pointerId);
      if (!down.size) canvas.classList.remove("held");
      if (end === "pointerup" && one && far < 4 && e.button === 0) press?.(...local(e));
    });
  }
  canvas.addEventListener("wheel", (e) => { if (!ready()) return; e.preventDefault(); closer(Math.exp(-e.deltaY * (e.deltaMode ? 0.05 : 0.0015)), ...local(e)); }, { passive: false });
  canvas.addEventListener("dblclick", () => fit());
  canvas.addEventListener("keydown", (e) => {
    const step = { ArrowLeft: [40, 0], ArrowRight: [-40, 0], ArrowUp: [0, 40], ArrowDown: [0, -40] }[e.key], [w, h] = size();
    if (!ready()) return;
    if (step) shift(...step);
    else if (e.key === "+" || e.key === "=") closer(1.25, w / 2, h / 2);
    else if (e.key === "-") closer(0.8, w / 2, h / 2);
    else if (e.key === "0") fit();
    else return;
    e.preventDefault();
  });
}
