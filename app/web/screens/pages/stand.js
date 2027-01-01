// How a picture stands in a page (docs/design/pages.md, Pictures): its width, drawn by an
// edge, its side, the words under it and those for who does not see it
"use strict";

const LEAST = 10, STEP = 5;
const SIDES = [["", "Left"], ["center", "Middle"], ["right", "Right"]];

// the width in percent, of a picture that was `from` wide with `room` for it, once an edge went `by`
// to its side (`edge`: 1 the right one, -1 the left). One in the middle grows on both
export function widened({ from, room, by, edge, align }) {
  const to = from + by * edge * (align === "center" ? 2 : 1);
  return Math.min(100, Math.max(LEAST, Math.round((100 * to) / Math.max(1, room))));
}

// keep(edits): properties of the line, `{ key: value }`; ask(): the panel for the words
export function stand(row, b, { el, icon, menu, keep, ask }) {
  row.classList.add("stands", ...(b.align ? [`at${b.align}`] : []));
  const put = (w) => { row.classList.toggle("wide", Boolean(w)); row.style.width = w ? `${w}%` : ""; };
  put(b.width);
  const now = () => b.width ?? widened({ from: row.offsetWidth, room: row.parentElement?.clientWidth ?? 0, by: 0, edge: 1 });
  const edge = (side) => {
    let drag = null;
    const g = el("span", { className: `pedge ${side < 0 ? "left" : "right"}`, role: "slider", tabIndex: 0, ariaLabel: "Width of the picture", ariaValueMin: String(LEAST), ariaValueMax: "100", ariaValueNow: String(b.width ?? 100) });
    const stop = () => { drag = null; row.classList.remove("drawn"); };
    g.addEventListener("pointerdown", (e) => {
      if (e.button) return;
      e.preventDefault();
      e.stopPropagation();
      drag = { x: e.clientX, from: row.offsetWidth, room: row.parentElement.clientWidth, to: null };
      g.setPointerCapture(e.pointerId);
      row.classList.add("drawn");
    });
    g.addEventListener("pointermove", (e) => {
      if (!drag || (drag.to === null && Math.abs(e.clientX - drag.x) < 3)) return;
      drag.to = widened({ ...drag, by: e.clientX - drag.x, edge: side, align: b.align });
      put(drag.to);
      g.ariaValueNow = String(drag.to);
    });
    g.addEventListener("pointerup", () => { const to = drag?.to; stop(); if (to != null && to !== b.width) keep({ width: to }); });
    g.addEventListener("pointercancel", () => { stop(); put(b.width); });
    g.addEventListener("keydown", (e) => {
      if (e.key === "Escape" && drag) { e.preventDefault(); e.stopPropagation(); stop(); put(b.width); return; }
      const by = { ArrowRight: STEP, ArrowUp: STEP, ArrowLeft: -STEP, ArrowDown: -STEP }[e.key];
      if (!by) return;
      e.preventDefault();
      e.stopPropagation();
      const to = Math.min(100, Math.max(LEAST, now() + by));
      if (to !== b.width) keep({ width: to }, side);
    });
    return g;
  };
  const more = el("c-iconbutton", { className: "pstand", icon: "more", size: "small", label: "Picture", popup: "menu", onclick: () => menu(more, [
    { label: b.caption ? "Change the caption" : "Add a caption", icon: "pen", onpick: ask }, "-",
    ...SIDES.map(([v, label]) => ({ label, checked: (b.align ?? "") === v, onpick: () => keep({ align: v || null }) })), "-",
    { label: "Full width", onpick: () => keep({ width: 100 }) },
    ...(b.width ? [{ label: "Its own size", onpick: () => keep({ width: null }) }] : []),
  ], { label: "Picture" }) });
  row.append(more, edge(-1), edge(1));
  if (b.caption) row.append(el("button", { type: "button", className: "pcaption", title: "Change the caption", text: b.caption, onclick: ask })); // the caption itself, words under the picture: a press on them changes them
  return row;
}
