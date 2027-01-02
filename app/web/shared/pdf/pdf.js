// The PDF viewer's window half, shared by the apps (docs/design/pdf.md, The
// viewer's door). It imports the kit and nothing of any app: the app that
// shows a PDF hands it everything.
//
//   mountPdf(host, { session, call, tileUrl, begunUrl, title, actions, arrange, onClose })  ->  { close(), holds(), save() }
//
// - host: the element it fills
// - session: the id the app got from its own command, from `Sessions::open`
// - call(action): the way to the shell's `pdf` command, `(a) => invoke("pdf", { action: a })`
//   as the app has it; the viewer adds `session` to every action
// - tileUrl(session, page, scale): the address of a page's picture (a PNG), the app's own scheme; `whole` makes it one with the marks
//   (`pdf:` in the shell); only pages near the screen are asked for, and far ones are let go
// - found: what a search outside found in it: { page, from 1, query }, to begin there
// - begunUrl: the address of the first page's picture, if the app began it while it opened the file (`roomOf`)
// - title: the file's name, shown where the viewer has a Close of its own (else the app's screen shows it);
//   the file's own title is used when none
// - actions: what the person may do here, `[{ label, onclick }]`, each a button
//   in the bar (put it in a page...): the app's, not the viewer's. Save a copy and Print are the viewer's own
// - arrange: true where the app can save the PDF changed (the shell's `save`
//   action knows the file); the bar then has the groups Mark up and Fill and
//   sign (marks.js; for a PDF with a form Fill in, fill.js) and Arrange: Pages
//   (arrange.js), Edit text (retype.js), Edit pictures (shift.js), Crop (crop.js), Add fields (make.js) and Redact (redact.js)
// - saves: false where the app has a Save of its own over the viewer; it calls save()
// - scanned(box, { session, page, scale }): the page being read has no words of its own, and they are to be read in its
//   picture, and laid on `box`; with nothing, no such page is being read (shared/reading/open.js)
// - holds(): whether something was changed and not saved: the app asks before it leaves
// - onClose: called when the person closes the viewer (the app leaves its screen)
//
// A PDF that cannot be shown is the app's file card, never this: the app asks
// `Sessions::open` first and shows its card when that fails. One locked with a
// password opens, and the viewer asks for it.
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { confirmPopup } from "../../kit/popup.js";
import "../../kit/toolbar.js";
import { arrangePages } from "./arrange.js";
import { pdfForm } from "./fill.js";
import { pdfFull } from "./full.js";
import { TOOLS, pdfMarks } from "./marks.js";
import { printPages } from "./print.js";
import { pdfCrop } from "./crop.js";
import { pdfLayers } from "./layers.js";
import { pdfLinks } from "./linked.js";
import { pdfMeasure } from "./measure.js";
import { pdfMake } from "./make.js";
import { lockCopy } from "./password.js";
import { lightCopy } from "./lighter.js";
import { chooseOther } from "./add.js";
import { comparePdfs } from "./compare.js";
import { pdfContents } from "./contents.js";
import { attachedFiles } from "./attached.js";
import { pdfDetails } from "./details.js";
import { pagesAsPictures } from "./pictures.js";
import { sheetCopy } from "./sheets.js";
import { smallPages } from "./small.js";
import { splitPdf } from "./split.js";
import { pageNumbers, pageWatermark, pageWords } from "./running.js";
import { pdfRedact } from "./redact.js";
import { pdfRetype } from "./retype.js";
import { pdfShift } from "./shift.js";

const AT_ONCE = 3;         // pictures asked for at a time, as many as the app draws together
const READ_AT_ONCE = 6;    // and with those of the page being read, which waits for no other
const PAST = 40;         // screens a second from which no page is seen long enough to be worth its picture
const NEAR = 1.5;        // screens either side of the view that keep their picture
const STEP = 0.25;       // pictures are asked for at steps of this scale, so a resize does not ask again
const MOST = 16e6;       // pixels of one page's picture, at most
// how wide the viewer is for a symbol of each thing, where the PDF can be changed and where it is only read; below
// which the two lists are under More, and the search is a symbol too
const ROW = 1280, ROW_READ = 800, LISTS = 800, SMALL = 720;
const LONG = 2600;       // pixels of a scanned page's longer side, to be read: small print on A4
const INCH = 96 / 72;    // a point at 100 %, in the screen's pixels
const PHONE = /Android/.test(navigator.userAgent);
const ZOOMS = [0.5, 0.75, 1, 1.25, 1.5, 2, 3, 4];
const percent = (z) => ({ value: String(z), label: `${Math.round(z * 100)} %` });
let two = "";              // the pages side by side: "pair", or "cover" with the first by itself. As left, for the next PDF
const FITS = [{ value: "wide", label: "Fit width" }, { value: "page", label: "Whole page" }];

// how wide the pages will be in `host`, told as the file is opened, so that its first page is drawn meanwhile
export const roomOf = (host) => [host.clientWidth, window.devicePixelRatio || 1];

const tile = (src) => el("img", { className: "pdfv-tile", alt: "", draggable: false, src });

export function mountPdf(host, { session, call, tileUrl = null, begunUrl = null, title = "", actions = [], arrange = false, saves = true, onClose = null, scanned = null, found: sought = null }) {
  // another PDF's session, where the action names it (its pages are being added)
  const ask = (a) => call({ session, ...a });
  // with the marks, which are drawn over the pages here and nowhere else
  const marked = (of, page, scale) => `${tileUrl(of, page, scale)}/whole${looked()}`;
  // a picture of the same page with other layers has another address
  let look = 0, layered = false;
  const looked = () => look ? `?${look}` : "";
  const pages = el("div", { className: "pdfv-pages", role: "list", ariaLabel: "Pages", tabIndex: 0, dataset: { zoom: "wide", two } });
  const name = el("b", { className: "pdfv-name", text: title, title });
  const find = el("c-field", { label: "Search this PDF", placeholder: "Search", bare: true });
  const found = el("span", { className: "pdfv-found", role: "status" });
  const hop = (label, icon, by) => el("c-iconbutton", { label, icon, size: "small", hidden: true, className: by < 0 ? "pdfv-up" : "", onclick: () => go(at + by) });
  const hops = [hop("Previous match", "down", -1), hop("Next match", "down", 1)];
  const where = el("c-field", { label: "Page", bare: true, inputmode: "numeric", className: "pdfv-where" });
  const count = el("span", { className: "pdfv-count" });
  // `does`: what it does, for a menu that has it in a narrow window
  const tool = (label, icon, does, more = {}) => Object.assign(el("c-iconbutton", { label, icon, size: "small", onclick: does, ...more }), { does });
  const less = tool("Zoom out", "minus", () => step(-1));
  const more = tool("Zoom in", "plus", () => step(1));
  const size = el("c-select", { label: "Zoom", bare: true, size: "small", options: [...FITS, ...ZOOMS.map(percent)], value: "wide", onchange: () => zoomTo(size.value) });
  const lists = tool("Contents", "menu", () => listTo(listed === "contents" ? null : "contents"), { hidden: true, none: true });
  const remarks = tool("Comments", "comments", () => listTo(listed === "comments" ? null : "comments"), { hidden: true });
  const back = tool("Back to where you were", "back", goBack, { hidden: true });

  // what the person can do to the PDF, `key` while it is under way: a symbol each, and in a narrow window one for
  // each group, with a menu of them. `none`: not in this PDF
  const putOn = ({ key, label, icon }) => ({ key, label, icon, open: () => openMarks(key) });
  const onPage = (keys) => TOOLS.filter((t) => keys.includes(t.key)).map(putOn);
  const fills = { key: "fill", label: "Fill in", icon: "fill", open: openForm, none: true };
  const groups = !arrange ? [] : [
    { label: "Mark up", icon: "highlight", things: onPage(["highlight", "underline", "strike", "note", "draw", "shape", "stamp", "picture"]) },
    { label: "Fill and sign", icon: "sign", things: [fills, ...onPage(["text", "sign"]), { key: "make", label: "Add fields", icon: "form", open: openMake }] },
    { label: "Arrange", icon: "grid", things: [
      { label: "Pages", icon: "grid", open: openPages },
      { key: "retype", label: "Edit text", icon: "retype", open: openRetype },
      { key: "shift", label: "Edit pictures", icon: "repicture", open: openShift },
      { key: "crop", label: "Crop", icon: "crop", open: openCrop },
      { key: "redact", label: "Redact", icon: "redact", open: openRedact }] },
  ];
  let mode = null;   // the thing under way: { key, by }, `by` what of the viewer does it
  for (const g of groups) {
    for (const it of g.things) it.button = tool(it.label, it.icon, () => choose(it), it.key ? { pressed: false } : {});
    g.all = el("span", { className: "pdfv-group", role: "group", ariaLabel: g.label }, g.things.map((it) => it.button));
    g.one = tool(g.label, g.icon);
  }
  const copies = tool("Save a copy", "download", () => saveCopy());
  const prints = tool("Print", "print", () => print());
  const also = tool("More", "more");
  // what is done to the whole file, a copy each: always under More
  let secret = false;    // whether the PDF has a password
  let damaged = false;   // whether its file is
  const saved = ({ name: as, signed, sizes: went, lost }) => why.replaceChildren(el("c-notice", { tone: "ok", text: `Saved as “${as}”, beside the original.${went ? ` ${went}.` : ""}${lost ? ` ${lost}` : ""}${signed ? " The copy no longer matches the signature." : ""}` }));
  const wholes = !arrange ? [] : [
    { label: "Save a mended copy", icon: "reset", damaged: true, open: () => ask({ do: "mended" }).then(saved).catch((e) => why.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }))) },
    { label: "Compare", icon: "copy", open: () => openCompare() },
    { label: "Split into several PDFs", icon: "fork", many: true, open: () => openSplit() },
    { label: "Save pages as pictures", icon: "photos", open: () => pagesAsPictures({ ask, count: sizes.length, at: spot(40).i, onDone: (says) => { if (!closed) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); } }) },
    { label: "Several pages on a sheet", icon: "grid", many: true, open: () => sheetCopy({ ask, onSaved: saved }) },
    { label: "Change the contents list", icon: "list", open: () => openContents() },
    { label: "Add or change links", icon: "link", open: () => openLinks() },
    { label: "Page numbers", icon: "text", open: () => openRuns("numbers") },
    { label: "Words on every page", icon: "text", open: () => openRuns("words") },
    { label: "Watermark", icon: "stamp", open: () => openRuns("watermark") },
    { label: "Attached files", icon: "file", open: () => openAttached() },
    { label: "Details", icon: "info", open: () => openDetails() },
    { label: "Save with the form fixed", icon: "form", form: true, open: () => ask({ do: "flat" }).then(saved).catch((e) => why.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }))) },
    { label: "Save a smaller copy", icon: "download", open: () => lightCopy({ ask, onSaved: saved }) },
    { label: "Save with a password", icon: "padlock", open: () => lockCopy({ ask, onSaved: saved }) },
    { label: "Save without the password", icon: "key", secret: true, open: () => ask({ do: "unlocked" }).then(saved).catch((e) => why.replaceChildren(el("c-notice", { failure: `Not saved. ${String(e)}` }))) }];
  // how it is seen
  const looks = () => [
    ...(sizes.length > 1 ? [{ label: "Two pages side by side", icon: "spread", checked: Boolean(two), many: true, onpick: () => beside(two ? "" : "pair") }] : []),
    ...(sizes.length > 1 && two ? [{ label: "First page by itself", icon: "file", checked: two === "cover", many: true, onpick: () => beside(two === "cover" ? "pair" : "cover") }] : []),
    ...(sizes.length > 1 ? [{ label: "Small pages at the side", icon: "all", checked: listed === "small", many: true, disabled: Boolean(mode), onpick: () => listTo(listed === "small" ? null : "small") }] : []),
    ...(layered ? [{ label: "Layers", icon: "copy", disabled: Boolean(mode), onpick: () => openLayers() }] : []),
    { label: "Measure", icon: "line", checked: mode?.key === "measure", many: true, disabled: !sizes.length, onpick: () => choose({ key: "measure", open: openMeasure }) },
    ...(document.fullscreenEnabled ? [{ label: "Full screen", icon: "full", hint: "Ctrl+L", disabled: !sizes.length || Boolean(mode), onpick: fullOn }] : [])];
  import("../../kit/menu.js").then((m) => {
    for (const g of groups) {
      m.menuButton(g.one, () => g.things.filter((it) => !it.none).map((it) => ({ label: it.label, icon: it.icon, disabled: !sizes.length,
        ...(it.key ? { checked: mode?.key === it.key, many: true } : {}), onpick: () => choose(it) })), { label: g.label });
    }
    m.menuButton(also, () => [lists, remarks, copies, prints].filter((b) => !b.none && b.hidden).map((b) => ({ label: b.label, icon: b.icon, disabled: b.disabled, onpick: () => b.does() }))
      .concat(looks(), wholes.filter((it) => (!it.secret || secret) && (!it.damaged || damaged) && (!it.many || sizes.length > 1) && (!it.form || !fills.none)).map((it) => ({ label: it.label, icon: it.icon, disabled: !sizes.length, onpick: () => choose(it) }))), { label: "More", align: "end" });
  }).catch(() => {}); // the symbols of a wide window work without it
  // a phone's window has no printing
  prints.none = PHONE || !tileUrl;
  copies.none = !saves;

  const side = el("nav", { className: "pdfv-side", ariaLabel: "Contents", hidden: true });
  const searchbar = el("span", { className: "pdfv-search" }, find, found, hops);
  const seek = tool("Search", "search", () => seekTo(true));
  const unseek = tool("Close the search", "x", () => { find.value = ""; find._last = null; search(""); seekTo(false); });
  const view = el("span", { className: "pdfv-group", role: "group", ariaLabel: "View" }, lists, remarks, where, count, back, less, size, more);
  // one row; what is not for this window's width is hidden by `fit`
  const bar = el("c-toolbar", { className: "pdfv-tools", label: "PDF", items: [
    ...(onClose ? [name] : []), view, ...groups.flatMap((g) => [null, g.all, g.one]), "fill", searchbar, seek, unseek, copies, prints, also,
    ...actions.map((a) => el("c-button", { label: a.label, variant: "quiet", size: "small", onclick: a.onclick })),
    ...(onClose ? [tool("Close", "x", () => { close(); onClose(); }, { className: "pdfv-close" })] : [])] });
  let locked = false;    // whether the file still wants its password: there is nothing yet to do anything with
  function lock(is) {
    locked = is;
    bar.hidden = is && !onClose;
    for (const b of bar.children) b.hidden = is && b !== name && !b.matches(".pdfv-close");
    fit();
  }
  let seeking = false;   // whether the search has the row of a small window
  function seekTo(is) {
    seeking = is;
    fit();
    if (is) find.focus(); else rest();
  }
  function fit() {
    if (locked) return;
    const wide = root.clientWidth >= (groups.length ? ROW : ROW_READ), small = root.clientWidth < SMALL, only = small && seeking;
    root.dataset.row = only ? "search" : wide ? "wide" : small ? "small" : "usual";
    for (const g of groups) {
      g.all.hidden = !wide;
      g.one.hidden = wide || only;
      for (const it of g.things) it.button.hidden = Boolean(it.none);
    }
    view.hidden = name.hidden = only;
    const tucked = !wide && root.clientWidth < LISTS;   // under More
    lists.hidden = tucked || lists.none;
    remarks.hidden = tucked;
    less.hidden = more.hidden = size.hidden = small;
    searchbar.hidden = small && !seeking;
    seek.hidden = !small || seeking;
    unseek.hidden = !only;
    copies.hidden = !wide || copies.none;
    prints.hidden = !wide || prints.none;
    also.hidden = only;
  }
  // to another thing to do, once the one under way is left; the one under way again: back to reading
  function choose(it) {
    if (!sizes.length) return;
    if (!mode) { it.open(); return; }
    if (mode.key === it.key) { mode.by.leave(); return; }
    if (mode.by === marks && TOOLS.some((t) => t.key === it.key)) { marks.use(it.key); reading(it.key, marks); return; }
    mode.by.leave(() => it.open());
  }
  const why = el("div", { className: "pdfv-wrong" });
  const root = el("section", { className: "pdfv", ariaLabel: title || "PDF" }, bar, why, el("div", { className: "pdfv-desk" }, side, pages));
  host.replaceChildren(root);
  pages.append(el("div", { className: "pdfv-note", text: "Opening…" }));

  let closed = false;
  let sizes = [];
  let observer = null;
  let hits = [];
  let at = -1;
  const state = new Map();   // page index -> { img, text, scale, texted }

  // how wide a text is in the text layer's letters, to their height
  let pen = null;
  function wide(text, layer) {
    if (!pen) {
      pen = document.createElement("canvas").getContext("2d");
      pen.font = `100px ${getComputedStyle(layer).fontFamily}`;
    }
    return pen.measureText(text).width / 100;
  }

  // a point of a page in the screen's pixels, for its text layer
  const widths = new ResizeObserver((all) => {
    for (const { target } of all) target.style.setProperty("--pt", `${target.clientWidth / sizes[Number(target.dataset.page) - 1].w}px`);
  });

  // the pages are another size: --tall for a whole page, and pictures as sharp as that, once it is still
  let still = 0;
  let breadth = 0;
  const room = new ResizeObserver(() => {
    pages.style.setProperty("--tall", `${pages.clientHeight - 32}px`);
    // what was at the top stays there
    const other = pages.clientWidth !== breadth;
    breadth = pages.clientWidth;
    if (other && read && sizes.length && !pages.hidden) { putBack(read); shown(); }
    sharpen();
  });
  room.observe(pages);
  const row = new ResizeObserver(fit);
  row.observe(root);
  function sharpen() {
    clearTimeout(still);
    still = setTimeout(() => { if (!closed && !pages.hidden) state.forEach((_, i) => load(pages.children[i], i)); }, 120);
  }

  // the page at a height of the view, and where in it (0 to 1)
  function spot(y = pages.clientHeight / 2, x = pages.clientWidth / 2) {
    const all = pages.children, top = pages.scrollTop + y;
    let lo = 0, hi = all.length - 1;
    while (lo < hi) { const mid = (lo + hi + 1) >> 1; if (all[mid].offsetTop <= top) lo = mid; else hi = mid - 1; }
    // of two side by side the one at x, and the left one between them
    if (two && lo && all[lo - 1].offsetTop === all[lo].offsetTop && pages.scrollLeft + x < all[lo].offsetLeft) lo--;
    const b = all[lo];
    return { i: lo, x, y, fx: (pages.scrollLeft + x - b.offsetLeft) / b.offsetWidth, fy: Math.min(1, (top - b.offsetTop) / b.offsetHeight) };
  }

  let read = null;   // the spot at the top of the view
  function putBack(to) {
    const b = pages.children[Math.min(to.i, sizes.length - 1)];
    pages.scrollTo(pages.scrollLeft, b.offsetTop + to.fy * b.offsetHeight);
  }

  // the pages in view as sharp as they are large now, or will be at `to`; those beside them once it is still
  function sharp(to = null) {
    if (!tileUrl || !sizes.length) return;
    const from = spot(0).i, last = spot(pages.clientHeight).i;
    const mine = [...state.keys()].filter((i) => i >= from && i <= last).map((i) => [i, to ? sizes[i].w * to * INCH : pages.children[i].offsetWidth]);
    mine.forEach(([i, across]) => load(pages.children[i], i, across));
  }

  // "wide", "page", or how large: what is at (x, y) of the view stays there. A pinch or a turning wheel says so
  // again and again (`going`): its pictures are asked for when it stops
  let zoom = "wide";
  function zoomTo(to, x, y, going = false) {
    if (!sizes.length || pages.hidden) return;
    const at = spot(y, x);
    zoom = Number(to) ? Math.min(ZOOMS.at(-1), Math.max(ZOOMS[0], Math.round(to * 100) / 100)) : to;
    // asked for before the pages are laid out at their new size: the app draws meanwhile
    if (!going && Number(zoom)) { sharp(zoom); draw(); }
    pages.dataset.zoom = Number(zoom) ? "set" : zoom;
    pages.style.setProperty("--zoom", Number(zoom) ? zoom * INCH : 1);
    const b = pages.children[at.i];
    pages.scrollTo(b.offsetLeft + at.fx * b.offsetWidth - at.x, b.offsetTop + at.fy * b.offsetHeight - at.y);
    if (Number(zoom) && !ZOOMS.includes(zoom)) size.options = [...FITS, ...[...ZOOMS, zoom].sort((a, b) => a - b).map(percent)];
    shown();
    size.value = String(zoom);
    if (!going) sharp();
    sharpen();
  }
  function beside(how) {
    const at = spot(0);
    two = pages.dataset.two = how;
    whole();
    if (!sizes.length) return;
    putBack(at);
    shown();
    sharpen();
  }
  // which screenful a page is on
  const rowOf = (i) => (two ? (i + (two === "cover")) >> 1 : i);
  const full = pdfFull(root, pages, {
    row: rowOf,
    first: (r) => (two ? Math.max(0, 2 * r - (two === "cover")) : r),
    count: () => rowOf(sizes.length - 1) + 1,
    onEnter: () => { rest(); sharpen(); },
    onLeave: (page) => { if (closed) return; turnTo(page); rest(); sharpen(); },
  });
  function fullOn() {
    if (!sizes.length || mode || full.on()) return;
    whole();
    why.replaceChildren();
    full.enter(spot().i);
  }
  const large = () => Number(zoom) || (() => { const { i } = spot(); return pages.children[i].offsetWidth / sizes[i].w / INCH; })();
  function step(by) {
    if (!sizes.length) return;
    const is = large(), next = by > 0 ? ZOOMS.find((z) => z > is + 0.01) : ZOOMS.findLast((z) => z < is - 0.01);
    if (next) zoomTo(next);
  }

  // the focus on the pages, for the keys that scroll; its ring only once someone comes to it by the keyboard
  function rest() {
    pages.classList.add("pdfv-quiet");
    pages.focus({ preventScroll: true });
  }
  pages.addEventListener("blur", () => pages.classList.remove("pdfv-quiet"));

  // which page is being read
  let here = 0;      // the page being read, as of the last scroll: looking it up lays out every page
  function shown() {
    // a window just made narrower has scrolled by itself: `room` puts back what was read
    if (!sizes.length || pages.hidden || (breadth && pages.clientWidth !== breadth)) return;
    // all is measured before anything is written: what is measured after lays out every page again
    here = spot().i;
    read = spot(0);
    const is = large(), n = String(here + 1);
    headed();
    if (where.value !== n && !where.contains(document.activeElement)) where.value = n;
    scan();
    less.disabled = is <= ZOOMS[0] + 0.01;
    more.disabled = is >= ZOOMS.at(-1) - 0.01;
  }
  let frame = 0;
  let moved = false;   // whether the pages were scrolled since they were laid out
  // flown past: no picture is asked for until the pages slow down. A single jump is no flight
  let flying = false, quick = false, slows = 0, last = { t: 0, top: 0 };
  function pace() {
    const t = performance.now(), { scrollTop: top, clientHeight: tall } = pages, took = t - last.t;
    const fast = took < 100 && Math.abs(top - last.top) > PAST * tall * took / 1000;
    flying = fast && quick;
    quick = fast;
    last = { t, top };
    clearTimeout(slows);
    if (flying) slows = setTimeout(() => { flying = quick = false; draw(); }, 40);
    else draw();
  }
  pages.addEventListener("scroll", () => { pace(); moved = pages.scrollTop > 0 || moved; frame ||= requestAnimationFrame(() => { frame = 0; if (!closed) shown(); }); }, { passive: true });
  // to a page, or to a place on it, in points from its top left
  function turnTo(i, box = null) {
    whole();
    if (full.on()) { full.to(i); return; }
    const b = pages.children[i], pt = b.offsetWidth / sizes[i].w;
    if (!box) { pages.scrollTo(pages.scrollLeft, b.offsetTop - 16); return; }
    const left = b.offsetLeft + box[0] * pt, right = b.offsetLeft + box[2] * pt;
    const seen = left >= pages.scrollLeft && right <= pages.scrollLeft + pages.clientWidth;
    pages.scrollTo(seen ? pages.scrollLeft : left - 24, b.offsetTop + box[1] * pt - pages.clientHeight / 3);
  }
  // to where a link or a heading leads, and back from there
  let trail = [];
  function follow(page, down) {
    whole();
    trail.push(spot(0));
    back.hidden = false;
    if (down === null || down === undefined || full.on()) turnTo(page);
    else {
      const b = pages.children[page];
      pages.scrollTo(pages.scrollLeft, b.offsetTop + down * b.offsetWidth / sizes[page].w - 16);
    }
  }
  function goBack() {
    const to = trail.pop();
    if (to) putBack(to);
    back.hidden = !trail.length;
    if (back.hidden) rest();
  }
  // an address is the shell's to open, by the link's place, once the person has seen where it leads
  let going = null;
  function leaveFor(page, index, address) {
    let host = address.replace(/^mailto:/i, "");
    try { host = new URL(address).host || host; } catch { /* shown whole */ }
    going = confirmPopup({ title: `Open ${host}?`, text: address, yes: "Open", danger: false, onclose: () => { going = null; }, onyes: async () => {
      try { await ask({ do: "openLink", page, index }); why.replaceChildren(); }
      catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: e })); }
    } });
  }

  // beside the pages: the contents list, the comments or the pages themselves, each read when it is first shown
  let small = null, headings = null, listed = null, telling = 0;
  async function listTo(what) {
    if (what === "contents" && !headings) {
      try { headings = (await ask({ do: "contents" })).contents; }
      catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: e })); return; }
      if (closed) return;
    }
    listed = what;
    lists.pressed = what === "contents";
    remarks.pressed = what === "comments";
    side.ariaLabel = { comments: "Comments", small: "Small pages" }[what] ?? "Contents";
    side.hidden = !what;
    telling += 1;
    small?.close();
    small = null;
    if (what !== "comments") marks.tell(null);
    if (what === "contents") {
      side.replaceChildren(...headings.map((h) => h.page === undefined
        ? el("span", { text: h.title, style: `--deep: ${Math.min(h.depth, 6)}` })
        // a line of a list that goes as deep as the file says: the kit's rows and trees are of files and sections
        : el("button", { type: "button", text: h.title || `Page ${h.page + 1}`, title: h.title, style: `--deep: ${Math.min(h.depth, 6)}`, onclick: () => { // a line of the list
          aside();
          follow(h.page, h.down);
        } })));
      headed();
    } else if (what === "small") {
      small = smallPages(side, { sizes, onpick: (page) => { aside(); turnTo(page); },
        picture: (page, width) => marked(session, page, Math.max(STEP / 5, width * (window.devicePixelRatio || 1) / sizes[page].w).toFixed(3)) });
      headed();
    } else if (what === "comments") await tellAll(telling);
  }
  // on a phone the list lies over the pages
  const aside = () => { if (getComputedStyle(side).position === "absolute") listTo(null); };
  // the comments of page after page, as they are read
  async function tellAll(mine) {
    side.replaceChildren();
    const gone = () => closed || mine !== telling;
    for (let from = 0; from !== null;) {
      let more;
      try { more = await ask({ do: "comments", from }); }
      catch (e) { if (!gone()) side.replaceChildren(el("c-notice", { failure: e })); return; }
      if (gone()) return;
      side.append(...more.comments.map((m) => {
        const line = (by, text) => el("span", {}, by ? el("b", { text: `${by}: ` }) : null, text);
        const row = el("button", { type: "button", className: "pdfv-remark", onclick: () => { // a comment of the list
          for (const r of side.children) r.ariaCurrent = r === row ? "true" : null;
          aside();
          follow(m.page, Math.max(0, (m.spot?.[1] ?? (m.boxes ? m.boxes[0][1] : Math.min(...m.lines.flat().map(([, y]) => y)))) - 60));
          marks.tell(m);
        } }, el("small", { text: `Page ${m.page + 1}` }), m.text && m.kind !== "text" && m.kind !== "stamp" ? line(m.by, m.text) : null, m.answers.map((a) => { const l = line(a.by, a.text); l.className = "pdfv-answer"; return l; }));
        return row;
      }));
      from = more.next;
    }
    if (!side.children.length) side.append(el("span", { text: "No comments in this PDF." }));
  }
  // the heading being read under, or the small page being read
  function headed() {
    if (!(listed === "small" || (listed === "contents" && headings)) || !sizes.length) return;
    const { i, fy } = spot(40), down = fy * sizes[i].h;
    const now = small ? i : headings.findLastIndex((h) => h.page < i || (h.page === i && (h.down ?? 0) <= down));
    const was = side.querySelector("[aria-current]"), is = side.children[now];
    if (was === is) return;
    if (was) was.ariaCurrent = null;
    if (!is) return;
    is.ariaCurrent = "true";
    if (is.offsetTop < side.scrollTop || is.offsetTop + is.offsetHeight > side.scrollTop + side.clientHeight) side.scrollTop = is.offsetTop - side.clientHeight / 2;
  }

  where.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" && e.key !== "Escape") return;
    e.preventDefault();
    const n = Math.round(Number(where.value));
    rest();
    if (e.key === "Enter" && n && sizes.length) turnTo(Math.min(sizes.length, Math.max(1, n)) - 1);
    shown();
  });
  where.addEventListener("focusin", () => where.input.select());
  where.addEventListener("focusout", () => setTimeout(shown, 0));

  // a reader's keys, wherever the focus is: not under a popup, nor once the viewer has gone
  function keys(e) {
    if (root.isConnected && !pages.hidden && !mode && e.altKey && e.key === "ArrowLeft" && trail.length) { e.preventDefault(); goBack(); return; }
    if (!root.isConnected || pages.hidden || !(e.ctrlKey || e.metaKey) || e.altKey || document.querySelector(".c-popup")) return;
    const does = { "f": () => { if (!sizes.length) return; if (searchbar.hidden) seekTo(true); find.focus(); find.input.select(); }, "+": () => step(1), "=": () => step(1), "-": () => step(-1), "0": () => zoomTo("wide"), "l": document.fullscreenEnabled ? fullOn : null,
      "s": mode || !sizes.length ? null : saveCopy, "p": mode || prints.none || !sizes.length ? null : print }[e.key.toLowerCase()];
    if (!does) return;
    e.preventDefault();
    does();
  }
  document.addEventListener("keydown", keys);
  pages.addEventListener("wheel", (e) => {
    if (!e.ctrlKey || !sizes.length) return;
    e.preventDefault();
    const r = pages.getBoundingClientRect();
    zoomTo(large() * Math.exp(-Math.max(-60, Math.min(60, e.deltaMode ? e.deltaY * 20 : e.deltaY)) / 300), e.clientX - r.left, e.clientY - r.top, true);
  }, { passive: false });
  // two fingers, while it is read
  let pinch = null;
  const apart = ([a, b]) => Math.hypot(a.clientX - b.clientX, a.clientY - b.clientY);
  pages.addEventListener("touchstart", (e) => { pinch = e.touches.length === 2 && !mode && sizes.length ? { from: apart(e.touches), is: large() } : null; }, { passive: true });
  pages.addEventListener("touchmove", (e) => {
    if (!pinch || e.touches.length !== 2) return;
    e.preventDefault();
    const r = pages.getBoundingClientRect(), [a, b] = e.touches;
    zoomTo(pinch.is * apart(e.touches) / pinch.from, (a.clientX + b.clientX) / 2 - r.left, (a.clientY + b.clientY) / 2 - r.top, true);
  }, { passive: false });

  function scaleFor(i, across) {
    const w = across || 1;
    const want = (w * (window.devicePixelRatio || 1)) / sizes[i].w;
    const most = Math.min(8, Math.sqrt(MOST / (sizes[i].w * sizes[i].h)));
    return Math.max(STEP, Math.min(Math.round(want / STEP), Math.floor(most / STEP)) * STEP);
  }

  // pages wait here for their picture, and the one nearest to what is being read is next: those scrolled past are
  // never asked for. `drawing`: the pictures on their way
  const waits = new Map();
  const drawing = new Set();
  let turn = false;
  // `make` makes the page's picture and gives it back
  function queue(i, make) {
    waits.set(i, make);
    // once all pages that come near together are here
    if (!turn) { turn = true; queueMicrotask(() => { turn = false; draw(); }); }
  }
  // the first page's picture, which the app began as it opened the file: it is unpacked beside the window's own
  // thread, which lays out the pages meanwhile. `there`: whether it can be shown
  let early = null;
  if (begunUrl) {
    const img = tile(begunUrl);
    early = { img, there: img.decode().then(() => true, () => false) };
  }
  // what lies over the pages waits for it, but not for one that takes long
  const seen = early ? Promise.race([early.there, new Promise((done) => setTimeout(done, 1000))]) : Promise.resolve();
  const picture = (i, sc) => tile(tileUrl(draft ?? session, i, sc) + looked());
  function draw() {
    if (closed || flying || !waits.size || !sizes.length) return;
    const i = [...waits.keys()].reduce((a, b) => (Math.abs(b - here) < Math.abs(a - here) ? b : a));
    if (drawing.size >= (i === here ? READ_AT_ONCE : AT_ONCE)) return;
    const make = waits.get(i);
    waits.delete(i);
    const key = {};
    drawing.add(key);
    // one that never says it is done does not hold up the others
    const late = setTimeout(done, 4000);
    function done() { clearTimeout(late); if (drawing.delete(key)) draw(); }
    const img = make();
    img.addEventListener("load", done);
    img.addEventListener("error", done);
    draw();
  }

  // `across`: the page's width, for who has it already: asking for it lays out every page
  function load(box, i, across = box.getBoundingClientRect().width) {
    box.classList.add("pdfv-near");
    marks.load(box, i, sizes[i]);
    form.load(box, i, sizes[i]);
    redact.load(box, i, sizes[i]);
    crop.load(box, i, sizes[i]);
    make.load(box, i, sizes[i]);
    linked.load(box, i, sizes[i]);
    measure.load(box, i, sizes[i]);
    retype.load(box, i, sizes[i]);
    shift.load(box, i, sizes[i]);
    if (!tileUrl) return;
    const sc = scaleFor(i, across);
    let st = state.get(i);
    if (!st) {
      st = { img: null, text: el("div", { className: "pdfv-text" }), links: el("div", { className: "pdfv-links" }), scale: 0, texted: false };
      // the number on a page flown past, until its picture is there
      if (moved && !st.img) box.append(st.number = el("span", { className: "pdfv-flown", ariaHidden: "true", text: String(i + 1) }));
      box.append(st.text, st.links);
      widths.observe(box);
      state.set(i, st);
    }
    if (i === 0 && early) {
      const { img, there } = early;
      early = null;
      st.scale = sc;
      there.then((ok) => {
        if (closed || state.get(i) !== st || st.scale !== sc) return;
        // the window turned out as wide as was said when the file was opened
        if (ok && Math.abs(img.naturalWidth - sizes[i].w * sc) <= 1) { st.img = img; box.prepend(img); st.number?.remove(); } else { st.scale = 0; load(box, i); }
      });
    }
    if (st.scale !== sc) {
      st.scale = sc;
      box.classList.remove("pdfv-bad");
      // a new picture for a new scale, in its place under the text
      queue(i, () => {
        const img = picture(i, sc);
        img.addEventListener("error", () => { box.classList.add("pdfv-bad"); box.title = "This page could not be drawn"; });
        img.addEventListener("load", () => st.number?.remove());
        const last = st.img;
        st.img = img;
        // the one before stays until this one is there; a page scrolled away meanwhile takes neither
        if (last) img.addEventListener("load", () => { if (state.get(i) === st && st.img === img) { box.querySelectorAll(".pdfv-tile").forEach((t) => t.remove()); box.prepend(img); st.drawn?.(); st.drawn = null; } });
        else box.prepend(img);
        letters(i, st);
        return img;
      });
    }
    if (!waits.has(i)) letters(i, st);
  }

  // the page's words and links, once its picture is asked for: a page scrolled past needs neither
  function letters(i, st) {
    if (st.texted) return;
    st.texted = true;
    seen.then(() => { if (!closed && state.get(i) === st) over(i, st); });
  }
  function over(i, st) {
    ask({ do: "links", page: i }).then((r) => {
      if (closed) return;
      const { w, h } = sizes[i];
      st.links.replaceChildren(...r.links.map((l, k) => el("button", { type: "button", title: l.address ?? `Page ${l.page + 1}`, ariaLabel: l.address ?? `To page ${l.page + 1}`, // a place on the picture
        style: `left:${l.box[0] / w * 100}%;top:${l.box[1] / h * 100}%;width:${(l.box[2] - l.box[0]) / w * 100}%;height:${(l.box[3] - l.box[1]) / h * 100}%`,
        onclick: () => { if (l.address) leaveFor(i, k, l.address); else follow(l.page, l.down); } })));
    }).catch(() => {}); // a page whose links cannot be read is read without them
    ask({ do: "text", page: i }).then((r) => {
      if (closed) return;
      if (!r.lines.length) { st.scan = true; scan(); }
      st.text.replaceChildren(...r.lines.map((l, k) => {
        const [x0, y0, x1, y1] = l.box;
        const w = sizes[i].w, h = sizes[i].h;
        // a line that runs down a page turned on its side
        const down = l.text.length > 1 && y1 - y0 > x1 - x0;
        const [long, tall] = down ? [y1 - y0, x1 - x0] : [x1 - x0, y1 - y0];
        // its letters as tall as the line and stretched to its length, so that they lie on those of the picture
        // (running down, a letter's box is wider than its size: small enough to stay in the line)
        const high = down ? tall * 0.84 : tall;
        const fit = long / (wide(l.text, st.text) * high || 1);
        // a line's end, so that what is copied has its lines
        return [el("span", { text: l.text, dataset: { line: String(k) },
          style: `left:${(x0 / w * 100).toFixed(3)}%;top:${(y0 / h * 100).toFixed(3)}%;font-size:calc(var(--pt) * ${high.toFixed(2)});transform:${down ? "scaleY" : "scaleX"}(${fit.toFixed(4)})${down ? `;writing-mode:vertical-rl;line-height:calc(var(--pt) * ${tall.toFixed(2)})` : ""}` }), el("br")];
      }).flat());
      mark();
    }).catch(() => { st.texted = false; });
  }

  // a page with no words in the file is read in its picture, the one being read alone
  let scanning = null; // that page, as it was asked for
  function scan() {
    if (!scanned || closed) return;
    const st = mode ? null : state.get(here), next = st?.scan ? st : null;
    if (next === scanning) return;
    scanning = next;
    if (!next) { scanned(); return; }
    const { w, h } = sizes[here];
    scanned(pages.children[here], { session, page: here, scale: Math.min(8, LONG / Math.max(w, h)) });
  }

  function unload(box, i) {
    box.classList.remove("pdfv-near");
    marks.unload(i);
    form.unload(i);
    redact.unload(i);
    crop.unload(i);
    make.unload(i);
    linked.unload(i);
    measure.unload(i);
    retype.unload(i);
    shift.unload(i);
    waits.delete(i);
    const st = state.get(i);
    if (!st) return;
    box.querySelectorAll(".pdfv-tile").forEach((t) => t.remove());
    st.text.remove();
    st.links.remove();
    st.number?.remove();
    widths.unobserve(box);
    // left on hundreds of pages it makes each scroll slower than the one before
    box.style.removeProperty("--pt");
    state.delete(i);
  }

  function watch() {
    observer?.disconnect();
    if (typeof IntersectionObserver === "undefined") return;
    // pages within NEAR screens keep their picture; the rest are let go, so a long PDF holds a few
    observer = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const i = Number(e.target.dataset.page) - 1;
        if (e.isIntersecting) load(e.target, i, e.boundingClientRect.width); else unload(e.target, i);
      }
    }, { root: pages, rootMargin: `${NEAR * 100}% 0px ${NEAR * 100}% 0px` });
    pages.querySelectorAll(".pdfv-page").forEach((b) => observer.observe(b));
  }

  function mark() {
    // the words found are marked in their lines, in the text layers there are
    pages.querySelectorAll(".pdfv-hit").forEach((n) => { n.classList.remove("pdfv-hit", "pdfv-here"); n.textContent = n.textContent; });
    hits.forEach((h, k) => {
      const n = state.get(h.page)?.text.querySelector(`[data-line="${h.line}"]`);
      if (!n) return;
      n.classList.add("pdfv-hit");
      n.classList.toggle("pdfv-here", k === at);
      n.replaceChildren(...n.textContent.split(words).map((t, j) => j % 2 ? el("mark", { text: t }) : t));
    });
  }

  function go(k) {
    if (!hits.length) return;
    at = (k + hits.length) % hits.length;
    say();
    turnTo(hits[at].page, hits[at].box);
    // a page that is not near yet marks its own when its text comes
    mark();
  }

  let searching = 0;
  let looking = false;   // whether there are pages not looked through yet
  const KEPT = 20000;    // matches kept: the window's memory, not the file, says how many
  const say = () => { found.textContent = looking ? `${hits.length} found…` : `${at + 1} of ${hits.length}${hits.length >= KEPT ? "+" : ""}`; };
  let words = /(?!)/;   // what is looked for, as it is split out of a line
  // from the page being read to the end, then from the first page to there, a few pages a go: the first match shows
  // while the rest is looked for
  async function search(q) {
    const mine = ++searching, gone = () => closed || mine !== searching;
    hops.forEach((b) => { b.hidden = true; });
    hits = [];
    at = -1;
    mark();
    if (!q.trim()) { found.textContent = ""; return; }
    found.textContent = "Searching…";
    words = new RegExp(`(${q.trim().split(/\s+/).map((w) => w.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")).sort((a, b) => b.length - a.length).join("|")})`, "giu");
    looking = true;
    const from = spot(0).i;
    let counted = 0;
    let before = 0;   // how many of the matches are on pages before `from`: they stand first
    try {
      for (const [first, end] of [[from, sizes.length], [0, from]]) {
        for (let page = first; page !== null && page < end && hits.length < KEPT;) {
          const r = await ask({ do: "search", query: q, page });
          if (gone()) return;
          page = r.next;
          const fresh = r.hits.filter((h) => h.page < end);
          if (!fresh.length) continue;
          const early = end === from;
          hits.splice(early ? before : hits.length, 0, ...fresh);
          if (early) before += fresh.length;
          if (at < 0) {
            hops.forEach((b) => { b.hidden = false; });
            go(0);
          } else {
            if (early) at += fresh.length;
            if (fresh.some((h) => state.has(h.page))) mark();
            // a count that runs on, not a new one for every few pages
            if (performance.now() - counted > 100) { say(); counted = performance.now(); }
          }
        }
      }
      looking = false;
      if (hits.length) say(); else found.textContent = "No match";
    } catch (e) { if (!gone()) { looking = false; found.textContent = "Could not search"; } }
  }
  find.addEventListener("keydown", (e) => {
    if (e.key === "Escape") { e.preventDefault(); find.value = ""; find._last = null; search(""); if (seeking) seekTo(false); else rest(); return; }
    if (e.key !== "Enter") return;
    e.preventDefault();
    if (hits.length && find.value === find._last) go(e.shiftKey ? at - 1 : at + 1);
    else { find._last = find.value; search(find.value); }
  });

  // the pages of the PDF, laid out anew. Of a long one just opened the first few alone, and the others once those
  // are painted (`whole`) or wanted: laying out hundreds holds up the first page's picture
  const FEW = 3;
  let whole = () => {};
  const paper = (from, to) => sizes.slice(from, to).map((p, k) => el("div", { className: "pdfv-page", role: "listitem", ariaLabel: `Page ${from + k + 1}`,
    style: `aspect-ratio: ${p.w} / ${p.h}; --w: ${p.w}; --h: ${p.h}`, dataset: { page: String(from + k + 1) } }));
  function lay(few = sizes.length) {
    searching++;
    hits = [];
    at = -1;
    found.textContent = "";
    hops.forEach((b) => { b.hidden = true; });
    find._last = null;
    state.clear();
    waits.clear();
    widths.disconnect();
    // other pages, other places on them
    headings = null;
    trail = [];
    back.hidden = true;
    if (listed) listTo(listed);
    marks.lay();
    pages.replaceChildren(...paper(0, few));
    whole = () => {
      whole = () => {};
      if (closed || few >= sizes.length) return;
      const more = paper(few);
      pages.append(...more);
      more.forEach((b) => observer?.observe(b));
      shown();
    };
    count.textContent = `of ${sizes.length}`;
    watch();
    shown();
  }

  // the person changes this PDF, if it can be: one way at a time
  let asking = false;
  async function begin(how) {
    if (asking || !sizes.length) return;
    asking = true;
    whole();
    try {
      await ask({ do: "arrange" });
      if (closed) return;
      why.replaceChildren();
      await how();
    } catch (e) {
      if (!closed) why.replaceChildren(el("c-notice", { failure: e }));
    } finally { asking = false; }
  }

  // the bar stays while the person changes the PDF, with what is under way pressed; none: it is read
  function reading(key = null, by = null) {
    mode = key && { key, by };
    root.classList.toggle("pdfv-busy", Boolean(mode));
    scan();
    // what was changed may be a comment
    if (!mode && listed === "comments") listTo(listed);
    for (const it of groups.flatMap((g) => g.things)) if (it.key) it.button.pressed = it.key === key;
    // these are of the PDF as it was last saved
    lists.disabled = remarks.disabled = copies.disabled = prints.disabled = Boolean(mode);
  }
  const marks = pdfMarks(root, pages, {
    ask,
    // a picture on a page: one chosen now, or one the file has
    picture: (m) => m.picture === undefined ? tileUrl(session, m.page, `mark${m.at ?? m.was.at}`) : tileUrl(session, "photo", m.picture),
    onSaved: (id) => {
      session = id;
      // a picture asked of the session before is asked for again
      state.forEach((st, i) => {
        if (st.img && !(st.img.complete && st.img.naturalWidth)) { st.scale = 0; load(pages.children[i], i); }
      });
    },
    onDone: () => reading(),
    // its kind is the tool it was made with
    onAnswer: arrange ? (m) => begin(() => { reading(m.kind, marks); marks.open(m.kind, m); }) : null,
  });
  const form = pdfForm(root, pages, {
    ask,
    onSaved: (id, drawn) => {
      session = id;
      state.forEach((st, i) => { st.scale = 0; st.drawn = () => drawn(i); load(pages.children[i], i); });
    },
    onDone: () => reading(),
  });
  const redact = pdfRedact(root, pages, {
    ask,
    onReplaced: (id, now) => { session = id; sizes = now; lists.none = fills.none = true; listTo(null); fit(); lay(); },
    onDone: (says) => { reading(); if (says) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); },
  });
  const crop = pdfCrop(root, pages, {
    ask, sizes: () => sizes, at: () => spot().i,
    onSaved: (id, now) => { const at = spot(0); session = id; sizes = now; lay(); putBack(at); },
    onDone: (says) => { reading(); if (says) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); },
  });
  const make = pdfMake(root, pages, {
    ask,
    onSaved: (id, form) => { session = id; fills.none = !form; fit(); again(); },
    onDone: (says) => { reading(); if (says) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); },
  });
  const measure = pdfMeasure(root, pages, { onDone: () => reading() });
  const linked = pdfLinks(root, pages, {
    ask, sizes: () => sizes,
    onSaved: (id) => {
      session = id;
      state.forEach((st) => { st.texted = false; });
      again();
    },
    onDone: (says) => { reading(); if (says) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); },
  });
  // the pages as they are with text changed and not saved yet
  let draft = null;
  const again = () => state.forEach((st, i) => { st.scale = 0; load(pages.children[i], i); });
  const drafted = {
    ask,
    onDraft: (id) => { draft = id; again(); },
    onSaved: (id) => {
      session = id;
      draft = null;
      state.forEach((st) => { st.texted = false; });
      again();
    },
    onDone: () => reading(),
  };
  const retype = pdfRetype(root, pages, drafted);
  const shift = pdfShift(root, pages, drafted);
  function openShift() {
    begin(async () => {
      if ((await ask({ do: "delete" })).signed) { why.replaceChildren(el("c-notice", { text: "This PDF is signed. Changing its pictures would break the signature." })); return; }
      reading("shift", shift);
      shift.open();
      state.forEach((_, i) => shift.load(pages.children[i], i, sizes[i]));
    });
  }
  function openRetype() {
    begin(async () => {
      if ((await ask({ do: "delete" })).signed) { why.replaceChildren(el("c-notice", { text: "This PDF is signed. Changing its text would break the signature." })); return; }
      reading("retype", retype);
      retype.open();
      state.forEach((_, i) => retype.load(pages.children[i], i, sizes[i]));
    });
  }
  function openRedact() {
    begin(() => { reading("redact", redact); redact.open(); state.forEach((_, i) => redact.load(pages.children[i], i, sizes[i])); });
  }
  function openCrop() {
    begin(() => { reading("crop", crop); crop.open(); state.forEach((_, i) => crop.load(pages.children[i], i, sizes[i])); });
  }
  // the PDF was saved from a popup: it is laid out again where it was read
  function resaved({ session: id, pages: now, beside }, says) {
    if (closed) return;
    const at = spot(0);
    session = id;
    sizes = now;
    lay();
    putBack(at);
    why.replaceChildren(el("c-notice", { tone: "ok", text: `${says}${beside ? " Another device changed this file too. Both versions are kept in Files." : ""}` }));
  }
  const outline = pdfContents({
    ask, count: () => sizes.length,
    at: () => { const { i, fy } = spot(40); return { page: i, down: Math.round(fy * sizes[i].h) }; },
    onSaved(saved) {
      resaved(saved, "The contents list is saved.");
      if (closed) return;
      const shown = listed === "contents";
      headings = null;
      ask({ do: "contents" }).then(({ contents }) => {
        if (closed) return;
        headings = contents;
        lists.none = !contents.length;
        fit();
        if (shown) listTo(contents.length ? "contents" : null);
      }).catch(() => {}); // read again when the list is opened
    },
    onLeft: () => { if (!closed) why.replaceChildren(el("c-notice", { text: "The contents list is not saved. Your changes are still there when you open it again." })); },
  });
  async function openContents() {
    why.replaceChildren();
    try {
      await ask({ do: "arrange" });
      const { contents } = await ask({ do: "contents" });
      if (!closed) outline.open(contents);
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: String(e.message ?? e) })); }
  }
  async function openDetails() {
    why.replaceChildren();
    try {
      await ask({ do: "arrange" });
      const had = await ask({ do: "details" });
      if (!closed) pdfDetails({ ask, had, onSaved: resaved, onCopy: (got) => { if (!closed) saved(got); } });
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: String(e) })); }
  }
  async function openLayers() {
    why.replaceChildren();
    try {
      const had = await ask({ do: "layers" });
      if (closed) return;
      pdfLayers({ ask, had, saves: arrange, onSaved: resaved, onLook: () => {
        if (closed) return;
        look++;
        state.forEach((st) => { st.texted = false; });
        again();
        if (find.value.trim()) search(find.value);
      } });
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: e })); }
  }
  async function openAttached() {
    why.replaceChildren();
    try {
      await ask({ do: "arrange" });
      const { files } = await ask({ do: "attached" });
      if (!closed) attachedFiles({ ask, had: files, onSaved: resaved, onTaken: ({ name }) => { if (!closed) why.replaceChildren(el("c-notice", { tone: "ok", text: `Saved in Files as “${name}”, beside the PDF.` })); } });
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: String(e) })); }
  }
  async function openSplit() {
    why.replaceChildren();
    try {
      await ask({ do: "arrange" });
      const { contents } = await ask({ do: "contents" });
      if (!closed) splitPdf({ ask, count: sizes.length, headings: contents, onDone: (says) => { if (!closed) why.replaceChildren(el("c-notice", { tone: "ok", text: says })); } });
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: String(e) })); }
  }
  // the numbers or the watermark over all pages
  async function openRuns(kind) {
    why.replaceChildren();
    try {
      await ask({ do: "arrange" });
      if ((await ask({ do: "delete" })).signed) { why.replaceChildren(el("c-notice", { text: "This PDF is signed. A line on its pages would break the signature." })); return; }
      const had = (await ask({ do: "runs" }))[kind];
      if (closed) return;
      ({ numbers: pageNumbers, words: pageWords, watermark: pageWatermark })[kind]({ ask, count: sizes.length, had, picture: (n) => tileUrl(session, "photo", n), onSaved: resaved });
    } catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: String(e) })); }
  }
  function openMake() {
    begin(async () => {
      if ((await ask({ do: "delete" })).signed) { why.replaceChildren(el("c-notice", { text: "This PDF is signed. Changing its form would break the signature." })); return; }
      await make.open();
      reading("make", make);
      state.forEach((_, i) => make.load(pages.children[i], i, sizes[i]));
    });
  }
  function openLinks() {
    begin(async () => {
      if ((await ask({ do: "delete" })).signed) { why.replaceChildren(el("c-notice", { text: "This PDF is signed. Changing its links would break the signature." })); return; }
      reading("links", linked);
      linked.open();
      state.forEach((_, i) => linked.load(pages.children[i], i, sizes[i]));
    });
  }
  // it changes nothing, so it needs no leave to change the PDF
  function openMeasure() {
    why.replaceChildren();
    whole();
    reading("measure", measure);
    measure.open();
    state.forEach((_, i) => measure.load(pages.children[i], i, sizes[i]));
  }
  function openForm() {
    begin(async () => {
      if (!await form.open()) { why.replaceChildren(el("c-notice", { text: "This PDF has no form that can be filled in here." })); return; }
      reading("fill", form);
      state.forEach((_, i) => form.load(pages.children[i], i, sizes[i]));
    });
  }
  function openMarks(key) { begin(() => { reading(key, marks); marks.open(key); }); }

  // the Pages view over this one, which stays as it was under it
  let arranging = null;
  function openPages() {
    begin(() => {
      let changed = false;
      const at = spot(0);
      const under = [bar, pages.parentElement, pages];
      under.forEach((n) => { n.hidden = true; });
      arranging = arrangePages(root, {
        ask, sizes, start: spot(40).i,
        picture: (page, width, { w, of }) => marked(of ?? session, page, Math.max(STEP / 5, width * (window.devicePixelRatio || 1) / w)),
        onSaved: (id, now) => {
          session = id;
          sizes = now;
          changed = true;
        },
        onDone: () => {
          arranging.close();
          arranging = null;
          under.forEach((n) => { n.hidden = false; });
          if (changed) lay();
          putBack(at);
        },
      });
    });
  }

  // this PDF beside another, or beside itself as it was
  let comparing = null;
  function openCompare() {
    why.replaceChildren();
    chooseOther(ask, (other) => {
      const over = () => ask({ do: "close", session: other.session }).catch(() => {}); // it goes at a lock anyway
      if (closed || comparing || arranging) { over(); return; }
      const at = spot(0), had = document.activeElement;
      const under = [bar, why, pages.parentElement, pages];
      under.forEach((n) => { n.hidden = true; });
      const view = comparePdfs(root, {
        ask, picture: marked,
        now: { session, name: title || "This PDF", pages: sizes },
        was: { session: other.session, name: other.name.slice(other.name.lastIndexOf("/") + 1), pages: other.pages },
        onDone: () => {
          comparing.close();
          under.forEach((n) => { n.hidden = false; });
          putBack(at);
          if (had?.isConnected) had.focus({ preventScroll: true }); else rest();
        },
      });
      comparing = { close() { comparing = null; view.close(); over(); } };
    });
  }

  // the PDF as it was last saved, where the person picks in the system's dialog
  let copying = false;
  async function saveCopy() {
    if (copying) return;
    copying = true;
    why.replaceChildren();
    try {
      const { saved } = await ask({ do: "copy" });
      if (saved && !closed) {
        const n = el("c-notice", { text: "The copy is saved." });
        why.replaceChildren(n);
        setTimeout(() => n.remove(), 5000);
      }
    }
    catch (e) { if (!closed) why.replaceChildren(el("c-notice", { failure: `No copy was saved: ${String(e)}` })); }
    copying = false;
  }
  let printing = null;
  function print() {
    printing?.done();
    printing = printPages({ sizes, picture: (page, scale) => marked(session, page, scale.toFixed(3)) });
  }

  // a file that wants its password says nothing more before it is given. The field is emptied as it is read, and the
  // password goes nowhere but to `unlock`
  function askPassword() {
    lock(true);
    const field = el("c-field", { label: "Password", type: "password" });
    const opens = el("c-button", { label: "Open", variant: "primary", onclick: tryIt });
    const enter = (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); tryIt(); } };
    field.addEventListener("keydown", enter);
    async function tryIt() {
      if (opens.busy || !field.value) return;
      // as a PDF has it: the letters composed, the spaces plain
      const password = field.value.normalize("NFKC");
      field.value = "";
      field.error = null;
      opens.busy = true;
      try {
        const { open } = await ask({ do: "unlock", password });
        if (closed) return;
        if (open) { lock(false); begun(); return; }
        field.error = "That is not the password of this PDF.";
      } catch (e) { if (!closed) field.error = e; }
      opens.busy = false;
      field.focus();
    }
    pages.replaceChildren(el("div", { className: "pdfv-note pdfv-locked" }, el("p", { text: "This PDF is locked with a password." }), field, opens));
    if (free()) field.focus();
  }
  // whether nothing outside this viewer has the keys
  const free = () => !document.activeElement || document.activeElement.contains(host) || root.contains(document.activeElement);

  const begun = () => ask({ do: "info" }).then((info) => {
    if (closed || !root.isConnected) return;
    if (info.locked) { askPassword(); return; }
    if (!title && info.title) { name.textContent = info.title; name.title = info.title; }
    sizes = info.pages;
    fills.none = !info.form;
    secret = Boolean(info.password);
    lists.none = !info.contents;
    layered = Boolean(info.layers);
    damaged = Boolean(info.damaged);
    if (info.fixed) why.replaceChildren(el("c-notice", { tone: "warn", text: `This PDF is damaged. What can be read is shown.${arrange && sizes.length ? " To change it, choose More, then Save a mended copy." : ""}` }));
    fit();
    lay(early ? FEW : undefined);
    if (early) Promise.race([early.there, new Promise((done) => setTimeout(done, 150))]).then(() => setTimeout(() => whole(), 30)); // a frame, and its painting
    // so that the arrows, Page Down and End scroll it at once
    if (free()) rest();
    // opened from a search: at its page, with its words looked for from there
    if (sought?.page && sizes[sought.page - 1]) turnTo(sought.page - 1);
    if (sought?.query) { if (searchbar.hidden) seekTo(true); find.value = find._last = sought.query; search(sought.query); }
  }).catch((e) => { if (root.isConnected) pages.replaceChildren(says(el("div", { className: "pdfv-note", role: "alert" }), e)); });
  begun();

  function close() {
    if (closed) return;
    closed = true;
    observer?.disconnect();
    small?.close();
    widths.disconnect();
    room.disconnect();
    row.disconnect();
    clearTimeout(still);
    document.removeEventListener("keydown", keys);
    full.close();
    going?.close();
    printing?.done();
    arranging?.close();
    comparing?.close();
    marks.close();
    form.close();
    redact.close();
    crop.close();
    make.close();
    linked.close();
    measure.close();
    retype.close();
    shift.close();
    outline.close();
    state.clear();
    ask({ do: "close" }).catch(() => {}); // the viewer is leaving: a close that fails leaves the session to the lock, which drops every one
    root.remove();
  }
  return { close, save: saveCopy, holds: () => Boolean(arranging?.holds() || marks.holds() || form.holds() || redact.holds() || crop.holds() || make.holds() || linked.holds() || retype.holds() || shift.holds() || outline.holds()) };
}
