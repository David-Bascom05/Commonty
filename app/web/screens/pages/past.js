// The page's past, in a bar beside it: when it changed, on what device, and what.
// A time chosen there is shown in the page's own place, whole, with what was new
// then marked; it can be put back or copied from. Closed, the page is as it was left
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/iconbutton.js";
import "../../kit/toggle.js";
import { changes, clock, dayName, days, said, seen } from "./history.js";

// live: the page's own element; draw(lines): (a promise of) one for the lines of another time;
// put(): the page was put back; gone(): the bar is closed. Gives { shut, past }
export function history(page, { ask, fail, live, draw, put, gone, copied }) {
  const scroll = document.getElementById("view");
  // where the person was: the cursor and the place
  const had = document.activeElement, range = live.contains(had) && getSelection().rangeCount ? getSelection().getRangeAt(0).cloneRange() : null;
  let top = 0, versions = [], chosen = null, shown = null, marks = true, open = true;
  // (the page as it was does not change: read once)
  const read = new Map();
  const at = (v) => { const k = `${v.peer} ${v.counter}`; if (!read.has(k)) read.set(k, ask({ do: "history_view", page, peer: v.peer, counter: v.counter }).catch((e) => { read.delete(k); throw e; })); return read.get(k); };
  const at2 = async (i) => { const [now, was] = await Promise.all([at(versions[i]), versions[i + 1] ? at(versions[i + 1]) : null]); return changes(now.blocks, was?.blocks).map((x) => ({ ...x, was: was?.blocks.find((b) => b.id === x.b.id) })); };
  // (the first of all is all new: nothing in it is marked)

  const list = el("div", { className: "hlist", role: "group", ariaLabel: "Times" });
  const show = el("c-toggle", { label: "Show what changed", checked: true, onchange: (e) => { marks = e.detail; if (chosen !== null) drawn(chosen); } });
  const back = el("c-button", { label: "Restore", onclick: async () => {
    const v = versions[chosen];
    back.disabled = true;
    try { await ask({ do: "history_restore", page, peer: v.peer, counter: v.counter }); } catch (e) { fail(e); back.disabled = false; return; }
    shut(false);
    put(`The page is as it was: ${dayName(v.at)}, ${clock(v.at)}`);
  } });
  const copy = el("c-button", { label: "Copy", variant: "quiet", icon: "copy", onclick: async () => {
    // as it was, without the marks
    const all = await at2(chosen), out = await draw(all.filter((x) => x.how !== "gone").map(({ b }) => ({ b, how: "" })));
    out.classList.add("hcopy");
    live.after(out);
    getSelection().selectAllChildren(out);
    const did = document.execCommand("copy");
    getSelection().removeAllRanges();
    out.remove();
    if (did) copied(); else fail("Could not copy");
  } });
  const foot = el("div", { className: "hfoot", hidden: true }, back, copy);
  const panel = el("aside", { className: "cpanel phist", ariaLabel: "History" },
    el("div", { className: "chead" }, el("h2", { text: "History" }), el("c-iconbutton", { icon: "x", size: "small", label: "Close history", onclick: () => shut() })),
    el("label", { className: "hmarks" }, el("span", { text: "Show what changed" }), show), list, foot);

  const today = () => {
    if (!shown) return;
    shown.remove();
    shown = null;
    live.hidden = false;
    scroll.scrollTop = top;
  };
  async function drawn(i, look = false) {
    const all = await at2(i).catch((e) => { if (open && chosen === i) fail(e); return null; });
    if (!all || !open || chosen !== i) return;
    const next = await draw(marks ? all.map((x) => ({ ...x, b: x.how === "changed" ? seen(x.b, x.was) : x.b })) : all.filter((x) => x.how !== "gone").map(({ b }) => ({ b, how: "" })));
    if (!open || chosen !== i) return;
    if (!shown) top = scroll.scrollTop;
    if (shown) shown.replaceWith(next); else live.after(next);
    shown = next;
    live.hidden = true;
    if (look) next.querySelector(".hnew, .hchanged, .hgone")?.scrollIntoView({ block: "center" });
  }
  // null: the page now
  const pick = (i) => {
    chosen = i;
    for (const b of list.querySelectorAll(".hitem")) b.ariaPressed = String(b.dataset.at === String(i ?? "now"));
    foot.hidden = i === null;
    back.disabled = i === 0;
    if (i === null) today(); else drawn(i, true);
  };
  function shut(cursor = true) {
    if (!open) return;
    open = false;
    document.removeEventListener("keydown", keys);
    look.disconnect();
    today();
    panel.remove();
    gone();
    if (!cursor || !live.isConnected) return;
    if (live.contains(had)) had.focus({ preventScroll: true });
    if (range && live.contains(range.startContainer)) { getSelection().removeAllRanges(); getSelection().addRange(range); }
  }
  const keys = (e) => {
    if (!panel.isConnected) { document.removeEventListener("keydown", keys); return; }
    if (e.key === "Escape" && !e.defaultPrevented && !document.querySelector(".c-layer, .c-popup")) { e.preventDefault(); shut(); }
  };
  document.addEventListener("keydown", keys);
  list.addEventListener("keydown", (e) => {
    const all = [...list.querySelectorAll(".hitem")], to = { ArrowDown: 1, ArrowUp: -1 }[e.key];
    const next = to && all[all.indexOf(document.activeElement) + to];
    if (to) e.preventDefault();
    if (next) { next.focus(); next.click(); }
  });
  // what a time changed is read once its row is in sight, one after the other
  let line = Promise.resolve();
  const look = new IntersectionObserver((es) => { for (const { target, isIntersecting } of es) {
    if (!isIntersecting) continue;
    look.unobserve(target);
    const i = Number(target.dataset.at);
    line = line.then(async () => { if (open) target.querySelector(".hwhat").textContent = said(await at2(i), !versions[i + 1]); }).catch(() => {}); // chosen, it says why
  } });
  const row = (i, name, who) => el("button", { type: "button", className: "hitem", ariaPressed: String(i === null), dataset: { at: String(i ?? "now") }, onclick: () => pick(i) }, // a time is picked by its whole row
    el("b", { text: name }), who ? el("span", { className: "hwho", text: who }) : null, i === null ? null : el("span", { className: "hwhat" }));
  ask({ do: "history", page }).then((r) => {
    if (!open) return;
    versions = r.versions;
    list.replaceChildren(row(null, "The page now"), ...days(versions, dayName).flatMap(({ day, list: of }) => [el("h3", { text: day }), ...of.map(({ v, i }) => row(i, clock(v.at), v.mine ? "This device" : "Another device"))]));
    for (const b of list.querySelectorAll(".hwhat")) look.observe(b.parentElement);
    list.querySelector(".hitem").focus({ preventScroll: true });
  }, (e) => { fail(e); shut(); });
  return { panel, shut, past: () => Boolean(shown) };
}
