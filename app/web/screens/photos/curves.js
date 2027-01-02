// Adjust's curves (docs/design/photos.md, Adjust: the spec): one for light and
// one each for red, green and blue. A press on the line puts a point there, a
// drag moves it, a double click or Delete takes it away.
"use strict";

import { el } from "../../kit/dom.js";
import { moved, pieces, plainCurve, put, straight, taken } from "./sums.js";
import { penOf } from "./phone.js";

const EACH = [["light", "Light"], ["red", "Red"], ["green", "Green"], ["blue", "Blue"]];

export function curves(ed) {
  let which = "light";
  const points = () => ed.tool("curves")?.[which] ?? straight();

  return {
    tools(changed) {
      const canvas = el("canvas", {}), board = el("div", { className: "ph-curve" }, canvas);
      const picks = EACH.map(([key, label]) => el("button", { type: "button", className: `ph-act ph-dot ${key}`, ariaLabel: label, title: label, onclick: () => { which = key; show(); } }, el("i"))); // a dot of the line's colour, which no kit button has
      const set = (p) => {
        const all = { ...ed.tool("curves") };
        delete all.v;
        if (plainCurve(p)) delete all[which]; else all[which] = p;
        ed.use("curves", Object.keys(all).length ? all : null);
        changed();
        show();
      };
      const at = (e) => { const r = board.getBoundingClientRect(); return [(e.clientX - r.left) / r.width, 1 - (e.clientY - r.top) / r.height]; };
      let hand = null; // the point in hand
      const point = (i) => board.querySelectorAll("button")[i];
      board.addEventListener("pointerdown", (e) => {
        if (e.button !== 0) return;
        e.preventDefault();
        const i = [...board.querySelectorAll("button")].indexOf(e.target);
        if (i >= 0) hand = i;
        else {
          const [x, y] = at(e), more = put(points(), [x, y]);
          if (!more) return;
          hand = more.i;
          set(more.points);
        }
        board.setPointerCapture(e.pointerId);
        point(hand)?.focus();
      });
      board.addEventListener("pointermove", (e) => { if (hand !== null) set(moved(points(), hand, at(e))); });
      const end = () => { if (hand !== null) { hand = null; ed.done(); } };
      board.addEventListener("pointerup", end);
      board.addEventListener("pointercancel", end);
      const gone = (i) => { const p = taken(points(), i); if (p.length !== points().length) { set(p); ed.done(); } };
      board.addEventListener("dblclick", (e) => { const i = [...board.querySelectorAll("button")].indexOf(e.target); if (i >= 0) gone(i); });

      function show() {
        picks.forEach((b, i) => { b.ariaPressed = String(EACH[i][0] === which); b.classList.toggle("set", Boolean(ed.tool("curves")?.[EACH[i][0]])); });
        const d = devicePixelRatio, g = penOf(canvas), p = points(), [W, H] = [board.clientWidth, board.clientHeight];
        canvas.width = W * d;
        canvas.height = H * d;
        const look = getComputedStyle(board), to = ([x, y]) => [x * W, (1 - y) * H];
        g.scale(d, d);
        g.lineWidth = 1;
        g.strokeStyle = look.borderColor;
        g.beginPath();
        for (const n of [1, 2, 3]) { const x = Math.round((W * n) / 4) + 0.5, y = Math.round((H * n) / 4) + 0.5; g.moveTo(x, 0); g.lineTo(x, H); g.moveTo(0, y); g.lineTo(W, y); }
        g.stroke();
        g.strokeStyle = look.color;
        g.lineWidth = 2;
        g.beginPath();
        g.moveTo(0, to(p[0])[1]);
        g.lineTo(...to(p[0]));
        for (const [, a, b, q] of pieces(p)) g.bezierCurveTo(...to(a), ...to(b), ...to(q));
        g.lineTo(W, to(p.at(-1))[1]);
        g.stroke();
        board.dataset.of = which;
        // the same buttons stay while one is in hand
        const now = board.querySelectorAll("button");
        for (let i = now.length; i < p.length; i++) board.append(el("button", { type: "button", onkeydown: (e) => pressed(e, i) })); // a point of the line, moved by hand or keys
        for (let i = p.length; i < now.length; i++) now[i].remove();
        p.forEach(([x, y], i) => { const b = point(i); b.style.left = `${x * 100}%`; b.style.top = `${(1 - y) * 100}%`; b.ariaLabel = `From ${Math.round(x * 100)} to ${Math.round(y * 100)}`; });
      }
      function pressed(e, i) {
        if (e.key === "Delete" || e.key === "Backspace") { e.preventDefault(); e.stopPropagation(); gone(i); return; }
        const by = { ArrowLeft: [-0.01, 0], ArrowRight: [0.01, 0], ArrowUp: [0, 0.01], ArrowDown: [0, -0.01] }[e.key];
        if (!by) return;
        e.preventDefault();
        e.stopPropagation();
        const [x, y] = points()[i];
        set(moved(points(), i, [x + by[0], y + by[1]]));
        ed.done();
      }
      queueMicrotask(show);
      return el("div", { className: "ph-curves" }, el("div", { className: "ph-dots" }, ...picks), board);
    },
  };
}
