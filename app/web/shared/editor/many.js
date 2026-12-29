// Whole lines, one or several, chosen in the editor (editor.js): with Esc, Ctrl+A, Shift
// and the arrows or a press, or by drawing over them; and what the keys do with them.
// While some are, the keyboard is on the element around the lines, so nothing is typed
"use strict";

import { folded } from "./nest.js";

const FAR = 4; // px a press may move and still be one
// what has the pointer for itself
const OWN = "button, input, textarea, select, img, video, audio, iframe, .pinset, .sybox, .ptgrip, .slash";

// The clipboard, with no words chosen on the page: its events go to the document, so it
// asks the one that has lines chosen. WebKit asks first whether there is something to copy
let last = null;
for (const type of ["beforecopy", "beforecut", "beforepaste"]) document.addEventListener(type, (e) => { if (last?.here()) e.preventDefault(); });
for (const type of ["copy", "cut", "paste"]) document.addEventListener(type, (e) => {
  if (!last?.here() || (type === "paste" && !last.put(e))) return;
  e.preventDefault();
  e.stopPropagation();
  if (type !== "paste") last.clip(e);
}, true);

// body: where the lines stand; rows(): their elements in the order of the page; lines(): the
// lines themselves; whole(b): a line with what goes along; back(id): the cursor into a line;
// act(name, lines, e): does it with them (`lines` in order, only the outermost ones), and says
// so, or not; copied(lines): what stands for them on the clipboard; paste(e, line)
// `leaves`: what the editor stands in shuts at Esc, which then goes on to it
export function manyLines({ body, rows, lines, whole, shut, back, act, copied, paste, leaves }) {
  // `from`: where it began, `to`: where it was drawn last
  let ids = new Set(), from = null, to = null;
  const name = body.ariaLabel;
  const at = (id) => lines().findIndex((b) => b.id === id);
  const chosen = () => lines().filter((b) => ids.has(b.id));
  // those that stand in none of the others
  function tops() {
    const all = lines(), out = [];
    let end = -1;
    all.forEach((b, i) => {
      if (!ids.has(b.id) || i < end) return;
      out.push(b);
      end = i + whole(b).length;
    });
    return out;
  }
  function paint() {
    for (const r of rows()) r.classList.toggle("picked", ids.has(r.dataset.id));
    body.ariaLabel = ids.size ? (ids.size === 1 ? "1 line selected" : `${ids.size} lines selected`) : name;
    if (ids.size) body.role = "group"; else body.removeAttribute("role");
  }
  function choose(some, a, b) {
    ids = new Set(some.flatMap((x) => whole(x).map((y) => y.id)));
    from = a;
    to = b;
    last = me;
    getSelection().removeAllRanges();
    if (document.activeElement !== body) body.focus({ preventScroll: true });
    paint();
  }
  const range = (a, b) => { const i = at(a), j = at(b); return i < 0 || j < 0 ? [] : lines().slice(Math.min(i, j), Math.max(i, j) + 1); };
  const extend = (id) => { const a = at(from) < 0 ? id : from; choose(range(a, id), a, id); };
  const all = () => choose(lines(), lines()[0].id, lines().at(-1).id);
  function clear() {
    if (!ids.size) return;
    ids = new Set();
    from = to = null;
    if (last === me) last = null;
    paint();
  }
  const see = (id) => rows()[at(id)]?.scrollIntoView({ block: "nearest" });
  // the next line in sight
  function step(id, by) {
    const gone = folded(lines(), shut);
    let i = at(id) + by;
    while (gone.has(i)) i += by;
    return lines()[i]?.id ?? null;
  }

  body.tabIndex = -1;
  body.addEventListener("focusin", (e) => { if (e.target !== body) clear(); });
  body.addEventListener("keydown", (e) => {
    if (e.target !== body || !ids.size) return;
    const mod = (e.ctrlKey || e.metaKey) && !e.altKey, key = e.key.length === 1 ? e.key.toLowerCase() : e.key, up = { ArrowUp: -1, ArrowDown: 1 }[key];
    const does = (name) => act(name, tops(), e) !== false;
    let done = true;
    if (mod && key === "a") all();
    else if (mod && up && e.shiftKey) does(up < 0 ? "up" : "down");
    else if (mod && e.shiftKey && /^Digit[0-8]$/.test(e.code)) does("kind");
    else if (mod && key === "/") does("menu");
    else if (mod && key === "Enter") does("do");
    else if (mod && !e.shiftKey && key === "d") { if (!e.repeat) does("copy"); }
    else if (mod) done = "biue".includes(key) && !e.shiftKey ? does("mark") : false;
    else if (e.altKey) done = false;
    else if (up) {
      const next = step(e.shiftKey || up > 0 ? to : tops()[0].id, up);
      if (next && e.shiftKey) extend(next); else if (next) choose([lines()[at(next)]], next, next);
      see(next ?? to);
    } else if (key === " " && ids.size === 1) done = does("look");
    else if (key === "Tab") does(e.shiftKey ? "out" : "in");
    else if (key === "Delete" || key === "Backspace") does("delete");
    else if (key === "Enter") { const id = to; clear(); back(id); }
    else if (key === "Escape") { const id = to; clear(); if (leaves) done = false; else back(id, true); }
    else done = false;
    if (done) { e.preventDefault(); e.stopPropagation(); }
  });

  const me = {
    here: () => ids.size && body.isConnected && document.activeElement === body,
    clip(e) {
      e.clipboardData.setData("text/plain", copied(chosen()));
      if (e.type === "cut") act("delete", tops(), e);
    },
    put: (e) => paste(e, chosen().at(-1)),
  };

  // ---- with the pointer ----

  const rowAt = (y) => rows().find((r) => { const b = r.getBoundingClientRect(); return !r.hidden && y >= b.top && y < b.bottom; });
  function drawn(e, start) {
    const x0 = e.clientX, y0 = e.clientY;
    let box = null, went = false;
    const move = (m) => {
      if (!(m.buttons & 1)) { end(); return; }
      if (!went && Math.hypot(m.clientX - x0, m.clientY - y0) < FAR) return;
      if (start) {
        // out of a line of words: that one, and those up to the pointer
        const r = rows().find((q) => q.contains(m.target)) ?? rowAt(m.clientY);
        if (!r || (!went && r === start)) return;
        went = true;
        m.preventDefault();
        choose(range(start.dataset.id, r.dataset.id), start.dataset.id, r.dataset.id);
      } else {
        went = true;
        m.preventDefault();
        if (!box) document.body.append(box = Object.assign(document.createElement("div"), { className: "editor-sweep" }));
        const l = Math.min(x0, m.clientX), t = Math.min(y0, m.clientY), w = Math.abs(m.clientX - x0), h = Math.abs(m.clientY - y0);
        Object.assign(box.style, { left: `${l}px`, top: `${t}px`, width: `${w}px`, height: `${h}px` });
        const hit = rows().map((r, i) => [r, i]).filter(([r]) => { const b = r.getBoundingClientRect(); return !r.hidden && b.bottom > t && b.top < t + h && b.right > l && b.left < l + w; }).map(([, i]) => lines()[i]).filter(Boolean);
        if (hit.length) choose(hit, hit[0].id, hit.at(-1).id); else clear();
      }
      if (m.clientY < 90) scrollBy(0, -12); else if (m.clientY > innerHeight - 60) scrollBy(0, 12);
    };
    const end = () => {
      for (const [type, f] of [["pointermove", move], ["pointerup", end], ["pointercancel", end]]) document.removeEventListener(type, f, true);
      box?.remove();
      // (the click that ends a drawing is none)
      if (went) { const no = (c) => { c.preventDefault(); c.stopPropagation(); }; addEventListener("click", no, { capture: true, once: true }); setTimeout(() => removeEventListener("click", no, true)); }
    };
    for (const [type, f] of [["pointermove", move], ["pointerup", end], ["pointercancel", end]]) document.addEventListener(type, f, true);
  }
  // a press beside the lines, in the space the host has around them
  function sweep(e) {
    if (e.button || e.pointerType !== "mouse" || body.contains(e.target)) return;
    clear();
    drawn(e, null);
  }
  body.addEventListener("pointerdown", (e) => {
    if (e.button || e.pointerType !== "mouse") return;
    const row = rows().find((r) => r.contains(e.target)), own = e.target.closest(OWN);
    if (row && e.shiftKey && !own) {
      const on = ids.size ? to : document.activeElement?.closest?.(".blk[data-id]")?.dataset.id, id = row.dataset.id;
      if (e.altKey) {
        const has = ids.has(id), rest = chosen().filter((b) => !has || !whole(lines()[at(id)]).includes(b));
        if (has) choose(rest, from, rest.at(-1)?.id ?? null); else choose([...rest, lines()[at(id)]], from ?? id, id);
      } else if (on && on !== id && at(on) >= 0) { if (!ids.size) from = on; extend(id); } else return;
      pressed = true;
      e.preventDefault();
      return;
    }
    if (own) return;
    clear();
    drawn(e, e.target.closest(".txt") && row);
  });
  // (what WebKit does with a press comes with the mousedown after it)
  let pressed = false;
  body.addEventListener("mousedown", (e) => { if (pressed) e.preventDefault(); pressed = false; });

  return { chosen, tops, choose, extend, all, clear, sweep, has: (id) => ids.has(id), size: () => ids.size,
    // the lines were drawn anew: those still there stay chosen
    drawn() {
      if (!ids.size) return;
      const now = new Set(lines().map((b) => b.id));
      ids = new Set([...ids].filter((id) => now.has(id)));
      if (!now.has(from)) from = chosen()[0]?.id ?? null;
      if (!now.has(to)) to = chosen().at(-1)?.id ?? null;
      paint();
      if (ids.size && (!document.activeElement || document.activeElement === document.body)) body.focus({ preventScroll: true });
    } };
}
