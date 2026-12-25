// The PDF viewer's window half, shared by the apps (docs/design/pdf.md, The
// viewer's door). It imports the kit and nothing of any app: the app that
// shows a PDF hands it everything.
//
//   mountPdf(host, { session, call, tileUrl, title, actions, arrange, onClose })  ->  { close(), holds() }
//
// - host: the element it fills
// - session: the id the app got from its own command, from `Sessions::open`
// - call(action): the way to the shell's `pdf` command, `(a) => invoke("pdf", { action: a })`
//   as the app has it; the viewer adds `session` to every action
// - tileUrl(session, page, scale): the address of a page's picture (a PNG), the app's own scheme
//   (`pdf:` in the shell); only pages near the screen are asked for, and far ones are let go
// - title: the name to show (the file's name); the file's own title is used when none
// - actions: what the person may do here, `[{ label, onclick }]`, each a button
//   in the bar (download, save a copy, put in a page...): the app's, not the viewer's
// - arrange: true where the app can save the PDF changed (the shell's `save`
//   action knows the file); the bar then has Mark (marks.js), Pages (arrange.js), Sign (sign.js)
//   and, for a PDF with a form, Fill in (fill.js)
// - holds(): whether something was changed and not saved: the app asks before it leaves
// - onClose: called when the person closes the viewer (the app leaves its screen)
//
// A PDF that cannot be shown is the app's file card, never this: the app asks
// `Sessions::open` first and shows its card when that fails.
"use strict";

import { el } from "../../kit/dom.js";
import { arrangePages } from "./arrange.js";
import { pdfForm } from "./fill.js";
import { pdfMarks } from "./marks.js";
import { signatureNotices, signPdf } from "./sign.js";

const NEAR = 1.5;        // screens either side of the view that keep their picture
const STEP = 0.25;       // pictures are asked for at steps of this scale, so a resize does not ask again

export function mountPdf(host, { session, call, tileUrl = null, title = "", actions = [], arrange = false, onClose = null }) {
  const ask = (a) => call({ ...a, session });
  const pages = el("div", { className: "pdfv-pages", role: "list", ariaLabel: "Pages" });
  const name = el("b", { className: "pdfv-name", text: title, title });
  const find = el("c-field", { label: "Search this PDF", placeholder: "Search" });
  const found = el("span", { className: "pdfv-found", role: "status" });
  const fills = el("c-button", { label: "Fill in", variant: "secondary", size: "small", hidden: true, onclick: openForm });
  const bar = el("div", { className: "pdfv-bar" }, name,
    el("span", { className: "pdfv-acts" },
      // the kit's button, never one made here
      fills,
      ...(arrange ? [el("c-button", { label: "Mark", variant: "quiet", size: "small", onclick: openMarks })] : []),
      ...(arrange ? [el("c-button", { label: "Pages", variant: "quiet", size: "small", onclick: openPages })] : []),
      ...(arrange ? [el("c-button", { label: "Sign", variant: "quiet", size: "small", onclick: openSign })] : []),
      ...actions.map((a) => el("c-button", { label: a.label, variant: "quiet", size: "small", onclick: a.onclick })),
      ...(onClose ? [el("c-button", { label: "Close", variant: "quiet", size: "small", onclick: () => { close(); onClose(); } })] : [])));
  const searchbar = el("div", { className: "pdfv-search" }, find, found);
  const why = el("div", { className: "pdfv-wrong" });
  const seals = el("div", { className: "pdfv-wrong" });
  const root = el("section", { className: "pdfv", ariaLabel: title || "PDF" }, bar, searchbar, why, seals, pages);
  host.replaceChildren(root);
  pages.append(el("div", { className: "pdfv-note", text: "Opening…" }));

  let closed = false;
  let sizes = [];
  let observer = null;
  let hits = [];
  let at = -1;
  const state = new Map();   // page index -> { img, text, scale, texted }

  function scaleFor(box, i) {
    const w = box.getBoundingClientRect().width || 1;
    const want = (w * (window.devicePixelRatio || 1)) / sizes[i].w;
    return Math.min(8, Math.max(STEP, Math.round(want / STEP) * STEP));
  }

  function load(box, i) {
    marks.load(box, i, sizes[i]);
    form.load(box, i, sizes[i]);
    if (!tileUrl) return;
    const sc = scaleFor(box, i);
    let st = state.get(i);
    if (!st) {
      st = { img: null, text: el("div", { className: "pdfv-text" }), scale: 0, texted: false };
      box.append(st.text);
      state.set(i, st);
    }
    if (st.scale !== sc) {
      st.scale = sc;
      box.classList.remove("pdfv-bad");
      // a new picture for a new scale, in its place under the text
      const img = el("img", { className: "pdfv-tile", alt: "", draggable: false, src: tileUrl(session, i, sc) });
      img.addEventListener("error", () => { box.classList.add("pdfv-bad"); box.title = "This page could not be drawn"; });
      const last = st.img;
      st.img = img;
      // the one before stays until this one is there
      if (last) img.addEventListener("load", () => { if (st.img === img) { box.querySelectorAll(".pdfv-tile").forEach((t) => t.remove()); box.prepend(img); st.drawn?.(); st.drawn = null; } });
      else box.prepend(img);
    }
    if (!st.texted) {
      st.texted = true;
      ask({ do: "text", page: i }).then((r) => {
        if (closed) return;
        st.text.replaceChildren(...r.lines.map((l, k) => {
          const [x0, y0, x1, y1] = l.box;
          const w = sizes[i].w, h = sizes[i].h;
          const span = el("span", { text: l.text, dataset: { line: String(k) },
            style: `left:${(x0 / w * 100).toFixed(3)}%;top:${(y0 / h * 100).toFixed(3)}%;width:${((x1 - x0) / w * 100).toFixed(3)}%;height:${((y1 - y0) / h * 100).toFixed(3)}%` });
          // a line that runs down a page turned on its side
          if (l.text.length > 1 && y1 - y0 > x1 - x0) span.style.writingMode = "vertical-rl";
          return span;
        }));
        mark();
      }).catch(() => { st.texted = false; });
    }
  }

  function unload(box, i) {
    marks.unload(i);
    form.unload(i);
    const st = state.get(i);
    if (!st) return;
    box.querySelectorAll(".pdfv-tile").forEach((t) => t.remove());
    st.text.remove();
    state.delete(i);
  }

  function watch() {
    observer?.disconnect();
    if (typeof IntersectionObserver === "undefined") return;
    // pages within NEAR screens keep their picture; the rest are let go, so a long PDF holds a few
    observer = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const i = Number(e.target.dataset.page) - 1;
        if (e.isIntersecting) load(e.target, i); else unload(e.target, i);
      }
    }, { root: pages, rootMargin: `${NEAR * 100}% 0px ${NEAR * 100}% 0px` });
    pages.querySelectorAll(".pdfv-page").forEach((b) => observer.observe(b));
  }

  function mark() {
    // the hit's line is marked in its page's text layer
    pages.querySelectorAll(".pdfv-hit").forEach((n) => n.classList.remove("pdfv-hit", "pdfv-here"));
    hits.forEach((h, k) => {
      const n = pages.querySelector(`[data-page="${h.page + 1}"] .pdfv-text [data-line="${h.line}"]`);
      if (n) { n.classList.add("pdfv-hit"); if (k === at) n.classList.add("pdfv-here"); }
    });
  }

  function go(k) {
    if (!hits.length) return;
    at = (k + hits.length) % hits.length;
    found.textContent = `${at + 1} of ${hits.length}`;
    const h = hits[at];
    const box = pages.querySelector(`[data-page="${h.page + 1}"]`);
    box?.scrollIntoView({ block: "center" });
    // the page may not be near yet: its text layer comes with it
    setTimeout(mark, 0);
    setTimeout(mark, 150);
  }

  let searching = 0;
  async function search(q) {
    const mine = ++searching;
    if (!q.trim()) { hits = []; at = -1; found.textContent = ""; mark(); return; }
    found.textContent = "Searching…";
    try {
      const r = await ask({ do: "search", query: q });
      if (closed || mine !== searching) return;
      hits = r.hits;
      at = -1;
      if (!hits.length) { found.textContent = "No match"; mark(); return; }
      go(0);
    } catch (e) { if (!closed && mine === searching) found.textContent = "Could not search"; }
  }
  find.addEventListener("keydown", (e) => {
    if (e.key !== "Enter") return;
    e.preventDefault();
    if (hits.length && find.value === find._last) go(e.shiftKey ? at - 1 : at + 1);
    else { find._last = find.value; search(find.value); }
  });

  // the pages of the PDF, laid out anew
  function lay() {
    searching++;
    hits = [];
    at = -1;
    found.textContent = "";
    find._last = null;
    state.clear();
    marks.lay();
    pages.replaceChildren(...sizes.map((p, i) => el("div", { className: "pdfv-page", role: "listitem", ariaLabel: `Page ${i + 1}`,
      style: `aspect-ratio: ${p.w} / ${p.h}; max-width: ${Math.round(p.w * 1.5)}px`, dataset: { page: String(i + 1) } })));
    watch();
  }

  // the person changes this PDF, if it can be: one way at a time
  let asking = false;
  async function begin(how) {
    if (asking || !sizes.length) return;
    asking = true;
    try {
      await ask({ do: "arrange" });
      if (closed) return;
      why.replaceChildren();
      await how();
    } catch (e) {
      if (!closed) why.replaceChildren(el("c-notice", { tone: "warn", text: String(e) }));
    } finally { asking = false; }
  }

  // what the signatures of the PDF say, read again after each change
  async function signed() {
    try {
      const { signatures } = await ask({ do: "signatures" });
      if (!closed) seals.replaceChildren(...signatureNotices(signatures));
    } catch (e) {
      if (!closed) seals.replaceChildren(el("c-notice", { tone: "warn", text: `The signatures could not be read. ${String(e)}` }));
    }
  }

  const reading = (is) => { [bar, searchbar, seals].forEach((n) => { n.hidden = !is; }); if (is) signed(); };
  let signing = null;
  function openSign() {
    begin(() => {
      signing = signPdf({ ask, onSigned: ({ session: id, beside }) => {
        if (closed) return;
        renew(id);
        if (beside) why.replaceChildren(el("c-notice", { text: "Another device changed this file too. Both versions are kept in Files." }));
        signed();
      } });
    });
  }
  // the same pages under another session: a picture asked of the one before is asked for again
  function renew(id) {
    session = id;
    state.forEach((st, i) => {
      if (st.img && !(st.img.complete && st.img.naturalWidth)) { st.scale = 0; load(pages.children[i], i); }
    });
  }
  const marks = pdfMarks(root, pages, {
    ask,
    onSaved: renew,
    onDone: () => reading(true),
  });
  const form = pdfForm(root, pages, {
    ask,
    onSaved: (id, drawn) => {
      session = id;
      state.forEach((st, i) => { st.scale = 0; st.drawn = () => drawn(i); load(pages.children[i], i); });
    },
    onDone: () => reading(true),
  });
  function openForm() {
    begin(async () => {
      if (!await form.open()) { why.replaceChildren(el("c-notice", { text: "This PDF has no form that can be filled in here." })); return; }
      reading(false);
      state.forEach((_, i) => form.load(pages.children[i], i, sizes[i]));
    });
  }
  function openMarks() { begin(() => { reading(false); marks.open(); }); }

  // the Pages view over this one, which stays as it was under it
  let arranging = null;
  function openPages() {
    begin(() => {
      let changed = false;
      const under = [bar, searchbar, seals, pages];
      under.forEach((n) => { n.hidden = true; });
      arranging = arrangePages(root, {
        ask, sizes,
        picture: (page, width) => tileUrl(session, page, Math.max(STEP / 5, width * (window.devicePixelRatio || 1) / sizes[page].w)),
        onSaved: (id, now) => {
          session = id;
          sizes = now;
          changed = true;
        },
        onDone: () => {
          arranging.close();
          arranging = null;
          under.forEach((n) => { n.hidden = false; });
          if (changed) { lay(); signed(); }
        },
      });
    });
  }

  ask({ do: "info" }).then((info) => {
    if (closed || !root.isConnected) return;
    if (!title && info.title) { name.textContent = info.title; name.title = info.title; }
    sizes = info.pages;
    fills.hidden = !(arrange && info.form);
    lay();
    signed();
  }).catch((e) => { if (root.isConnected) pages.replaceChildren(el("div", { className: "pdfv-note", role: "alert", text: String(e) })); });

  function close() {
    if (closed) return;
    closed = true;
    observer?.disconnect();
    arranging?.close();
    marks.close();
    form.close();
    signing?.close();
    state.clear();
    ask({ do: "close" }).catch(() => {}); // the viewer is leaving: a close that fails leaves the session to the lock, which drops every one
    root.remove();
  }
  return { close, holds: () => Boolean(arranging?.holds() || marks.holds() || form.holds()) };
}
