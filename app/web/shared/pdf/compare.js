// Two PDFs side by side, and a list of what is different between them: words
// in one and not in the other, and what else looks different. Nothing is
// changed by it.
//
//   comparePdfs(host, { ask, picture, now, was, onDone })  ->  { close() }
//
// - now, was: the PDF that is open and the one it is held against, each { session, name, pages: [{ w, h }] }
// - picture(session, page, scale): the address of a page's picture, with its marks
// - onDone(): the person goes back to reading
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/toolbar.js";

export function comparePdfs(host, { ask, picture, now, was, onDone }) {
  let closed = false;
  let found = null;        // [{ was, now, looks }] in the order of the PDF that is open; a side: { page, down, boxes, text }
  let at = -1;
  let left = 0;            // pairs of pages still to be looked at

  const said = el("span", { className: "pdfv-said", role: "status", text: "Comparing…" });
  const hop = (label, icon, by) => el("c-iconbutton", { label, icon, disabled: true, onclick: () => go(at + by) });
  const [up, down] = [hop("Previous difference", "up", -1), hop("Next difference", "down", 1)];
  const wrong = el("div", { className: "pdfv-wrong" });
  const list = el("nav", { className: "pdfv-side pdfv-found-all", ariaLabel: "Differences" });
  const pane = (of, key) => {
    const paper = el("div", { className: "pdfv-both-page" });
    const where = el("span", { className: "pdfv-number" });
    const room = el("div", { className: "pdfv-both-room", tabIndex: 0, role: "region", ariaLabel: of.name }, paper);
    return { of, key, paper, where, room, page: -1, root: el("section", { className: `pdfv-both-${key}` }, el("header", {}, el("b", { text: of.name, title: of.name }), where), room) };
  };
  const panes = [pane(was, "was"), pane(now, "now")];
  const root = el("div", { className: "pdfv-both" },
    el("div", { className: "pdfv-bar" }, el("b", { text: "Compare" }), said, up, down, el("c-button", { label: "Done", variant: "secondary", size: "tiny", onclick: () => onDone() })),
    wrong, el("div", { className: "pdfv-both-desk" }, list, ...panes.map((p) => p.root)));
  root.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); onDone(); }
  });
  host.append(root);

  // a pane at a page, with the boxes of the difference on it
  function show(p, side) {
    const size = p.of.pages[side.page];
    if (!size) return;
    if (p.page !== side.page) {
      p.page = side.page;
      const wide = Math.max(200, p.room.clientWidth - 24);
      p.img = el("img", { alt: `Page ${side.page + 1}`, draggable: false, src: picture(p.of.session, side.page, Math.min(4, wide * (window.devicePixelRatio || 1) / size.w)) });
      p.img.addEventListener("error", () => p.paper.classList.add("pdfv-bad"));
      p.paper.classList.remove("pdfv-bad");
      p.paper.style.setProperty("aspect-ratio", `${size.w} / ${size.h}`);
      p.where.textContent = `Page ${side.page + 1} of ${p.of.pages.length}`;
    }
    p.paper.replaceChildren(p.img, ...side.boxes.map(([l, t, r, b]) => el("i", { style: `left: ${l / size.w * 100}%; top: ${t / size.h * 100}%; width: ${(r - l) / size.w * 100}%; height: ${(b - t) / size.h * 100}%` })));
    p.room.scrollTop = Math.max(0, side.down / size.h * p.paper.offsetHeight - p.room.clientHeight / 3);
  }

  function go(i, focus = false) {
    if (!found?.[i]) return;
    at = i;
    const one = found[i];
    show(panes[0], one.was);
    show(panes[1], one.now);
    [...list.children].forEach((row, k) => { row.ariaCurrent = k === i ? "true" : null; });
    list.children[i]?.scrollIntoView({ block: "nearest" });
    if (focus) list.children[i]?.focus();
    tell();
  }

  function tell() {
    up.disabled = !(at > 0);
    down.disabled = !(found && at < found.length - 1);
    const looking = left ? ` Looking at the pictures, ${left} ${left === 1 ? "page" : "pages"} to go.` : "";
    const n = found.length;
    said.textContent = !n && !left ? "No differences. The two say the same and look the same."
      : `${n ? (at >= 0 ? `${at + 1} of ${n}` : `${n}`) + (n === 1 ? " difference." : " differences.") : "The words are the same."}${looking}`;
  }

  const row = (one) => el("button", { type: "button", className: "pdfv-remark", onclick: () => go(found.indexOf(one)) }, // a difference of the list
    el("small", { text: `Page ${one.now.page + 1}` }),
    one.looks ? el("span", { text: one.looks }) : null,
    one.was.text ? el("span", {}, el("del", { text: one.was.text })) : null,
    one.now.text ? el("span", {}, el("ins", { text: one.now.text })) : null);

  // one more, where it belongs in the PDF that is open
  function put(one) {
    const i = found.findIndex((f) => f.now.page > one.now.page || (f.now.page === one.now.page && f.now.down > one.now.down));
    const to = i < 0 ? found.length : i;
    found.splice(to, 0, one);
    list.insertBefore(row(one), list.children[to] ?? null);
    if (at >= to) at += 1;
    if (at < 0) go(0);
  }

  async function begin() {
    const both = { session: now.session, with: was.session };
    const got = await ask({ do: "compare", ...both });
    if (closed) return;
    found = got.changes;
    list.replaceChildren(...found.map(row));
    left = got.pages.length;
    if (got.more) wrong.replaceChildren(el("c-notice", { text: "There are more differences than are shown here." }));
    if (found.length) go(0); else { panes.forEach((p) => show(p, { page: 0, down: 0, boxes: [] })); tell(); }
    // a page without words that only one of the two has stands beside the page before it in the other
    const beside = (page, of) => { const k = of === "was" ? 0 : 1, near = got.pages.filter((p) => p[k] < page).at(-1); return { page: near ? near[1 - k] : 0, down: 0, boxes: [], text: "" }; };
    const all = (of, page) => { const { w, h } = of.pages[page]; return { page, down: 0, boxes: [[0, 0, w, h]], text: "" }; };
    got.alone.was.forEach((page) => put({ was: all(was, page), now: beside(page, "was"), looks: `Page ${page + 1} of the other is not in this one` }));
    got.alone.now.forEach((page) => put({ was: beside(page, "now"), now: all(now, page), looks: "This page is not in the other one" }));
    tell();
    const missed = [];
    for (const [a, b] of got.pages) {
      try {
        const { boxes } = await ask({ do: "compareLook", ...both, was: a, now: b });
        if (closed) return;
        for (const box of boxes) put({ was: { page: a, down: box[1], boxes: [box], text: "" }, now: { page: b, down: box[1], boxes: [box], text: "" }, looks: "Looks different" });
      } catch { missed.push(b + 1); }
      if (closed) return;
      left -= 1;
      tell();
    }
    if (missed.length) wrong.replaceChildren(el("c-notice", { text: `The pictures of ${missed.length === 1 ? "page" : "pages"} ${missed.slice(0, 20).join(", ")}${missed.length > 20 ? " and more" : ""} could not be compared.` }));
  }
  begin().catch((e) => { if (!closed) { said.textContent = ""; wrong.replaceChildren(el("c-notice", { failure: e })); } });

  return { close() { closed = true; root.remove(); } };
}
