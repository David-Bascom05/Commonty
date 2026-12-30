// The text editor of every app (docs/design/app.md, The editor): lines, each one
// short run of text in an editable element of its own, with the "/" menu, Markdown
// as it is typed, marks and the bar over chosen words, lists, checkboxes, tables and
// lines inside lines. It keeps the lines it was given up to date and tells its host
// every change as an edit; what is kept, and where, is the host's. For a text kept
// as Markdown, text.js is the host
"use strict";

import { el, icon } from "../../kit/dom.js";
import "../kit/tick.js";
import { emojiFor, iconButton, ownFor, pickEmoji } from "../emoji/picker.js";
import { ownImage } from "../emoji/own.js";
import { COLOURS, KINDS, LINES, TURNS, commandAsked, emojiAsked, found as foundBy, inCell, shortcut, withUsed } from "./kinds.js";
import { reminds, say } from "./dates.js";
import { address, addressed, around, carried, cut, marked, runsOf, toTell, turned, typed, under } from "./marks.js";
import { moved, parted } from "./take.js";
import { markdownOf } from "./lines.js";
import { lines, place, sheet, step as cellStep, tableEl, tooMuch } from "./table.js";
import { handle } from "./handle.js";
import { manyLines } from "./many.js";
import { menus } from "./menus.js";
import { MOST, along, behind, beside, border, boxed, boxes, columnAt, columns, depths, folded, folds, moved as placed, numbers, over, shifted, under as reach, drawn, whole100, widths } from "./nest.js";

// Kinds without a text of their own. One has words all the same where another
// device wrote in the line it was made of: they stand under it, and are typed
// on there
export const CARDS = ["divider", "image", "photo", "file", "page", "table", "toc", "path", "button", "preview", "shown", "synced"];
const MARK_TAGS = { bold: "b", italic: "i", underline: "u", strike: "s", code: "code" };
const MARK_KEYS = { b: "bold", i: "italic", u: "underline", e: "code" };

// a text as it was typed
export function plain(t) { return t.textContent.replace(/\u200b/g, ""); }
// where the selection is in a block's text, in UTF-16 units
export function selection(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode) || !text.contains(sel.focusNode)) return null;
  const r = sel.getRangeAt(0);
  const upTo = (node, off) => { const x = document.createRange(); x.selectNodeContents(text); x.setEnd(node, off); return x.toString().length; };
  return { start: upTo(r.startContainer, r.startOffset), end: upTo(r.endContainer, r.endOffset) };
}

export function select(t, where) {
  // beside a link to a page or an emoji, never in it: nothing can be typed there
  const beside = (x, left) => { const a = x.parentElement.closest(".plink, .pemo"); return a ? [a.parentNode, [...a.parentNode.childNodes].indexOf(a) + (left ? 1 : 0)] : [x, left]; };
  const find = (n) => { const w = document.createTreeWalker(t, NodeFilter.SHOW_TEXT); let left = n; for (let x = w.nextNode(); x; x = w.nextNode()) { if (left <= x.length) return beside(x, left); left -= x.length; } return [t, t.childNodes.length]; };
  const r = document.createRange();
  r.setStart(...find(where.start));
  r.setEnd(...find(where.end));
  const s = getSelection();
  s.removeAllRanges();
  s.addRange(r);
}

function caret(text) {
  const sel = getSelection();
  if (!sel.rangeCount || !text.contains(sel.anchorNode)) return text.textContent.length;
  const r = sel.getRangeAt(0).cloneRange();
  r.selectNodeContents(text);
  r.setEnd(sel.anchorNode, sel.anchorOffset);
  return r.toString().length;
}

const caretOnFirstLine = (t) => caret(t) <= (t.textContent.indexOf("\n") < 0 ? t.textContent.length : t.textContent.indexOf("\n"));
const caretOnLastLine = (t) => caret(t) > t.textContent.lastIndexOf("\n");

// `paint` puts `now` where `was` stood; the cursor keeps its place in the text
// `to`: where the app found the cursor again
export function repaint(text, was, now, paint, to) {
  const at = text.contains(document.activeElement) ? selection(text) : null;
  paint();
  if (at) select(text, to ?? moved(at, was, now));
}

// the pictures of emoji that were read, by the name their host keeps them under
const drawnEmoji = new Map(), readingEmoji = new Set();
// (a read that ends behind the lock keeps nothing)
let locks = 0;
window.addEventListener("commonty-locked", () => { locks++; clip = null; drawnEmoji.clear(); readingEmoji.clear(); bar.shut(); });

// The bar over chosen words is one for the window: it asks the editor the cursor is in
const editors = new WeakMap();
const inUse = () => editors.get(document.activeElement?.closest(".blocks"));
let shownBar = null;
const bar = {
  // (its parts of the kit are not read before a text is drawn)
  ready: () => (shownBar ??= import("./bar.js").then((m) => m.markBar({
    chosen: () => inUse()?.chosen() ?? null,
    put: (on, key, to) => on.of.put(on.b, on, key, to),
    kinds: (b, on) => on.of.becomes(b),
    has: (key, on) => on.of.marksHas(key),
    talk: (on) => on.of.talk(on),
    pages: (on) => on.of.pages(on),
  }), (e) => { shownBar = null; throw e; })),
  link: () => bar.ready().then((b) => b.link()),
  shut: () => shownBar?.then((b) => b.shut(), () => {}), // said when it was asked for
};

// What a host gives:
//   send(edit, was, apart)  every change, as an edit of one line (`was`: its text before)
//   shaped(edit, to)        an edit the host makes itself (a table's rows and columns, a
//                           copy): then it draws, with the cursor where `to(table)` says
//   cut()                   what comes now is an undo step of its own
//   fail(e), open(url), shortcuts(), recent(), used(emoji)
// and, where it has them:
//   kinds(k)                whether the "/" menu has this kind (kinds.js); all without it
//   nests(b, over)          whether `b` may stand inside the line above it; a line that
//                           may not leaves Tab to whoever is around the text
//   addresses               true: an address in the text is a link by itself, as Markdown reads it
//   sides                   false: a table has no column that is its head
//   marks                   the names of the marks there are; all without it
//   hint, label             what an empty line says, and what the whole is called
//   row(b, mirror, index)   the element of a line of a kind of its own
//   pick(k, b, mirror)      does what the "/" menu's `k` asks and says so, or not
//   picked(k, b, mirror)    a line became `k`
//   drop(b, mirror)         takes a line of its own out and says so, or not
//   does                    true: whole lines can be chosen, Ctrl+Enter ticks a line or folds it, and
//                           a "+" stands beside it; else those keys are the host's
//   leaves                  true: Esc on chosen lines is also the host's, which shuts
//   lines(b, lines, mirror, own) puts lines (`adds.js`) under a line; `own`: those the edit
//                           `keep_lines` named last, as they were
//   acts                    what its own commands do, by their `does` (kinds.js): fn(b, mirror, k)
//   pasted(e, b, at, mirror) takes what was pasted over `at` of a line, and says so, or not
//   become(b, mirror)       a table becomes a database
//   offers(text, at, of)    what to offer before the cursor ("@"): { query, hits }, each hit
//                           with `link`, or null; `of`: "pages" once a command asked for those
//   choose(hit, b, mirror)  one of those was chosen
//   link(run, words)        the element of a link of its own
//   useOwn(id, mirror)      { name, file }: one of the person's emoji for this text;
//   picture(file)           and its address
//   shut, folded(shut)      the toggles and headings that are shut, and that one was turned
//   synced                  true: lines may stand in several places at once (a row of the host's)
//   above()                 the cursor goes up from the first line
//   drawn()                 the lines were made anew
//   later()                 the marks may be known better by the host now
//   keep()                  a field of a row of its own with the cursor in it, saved
// the words of the lines copied last, until the lock
let clip = null;

export function editor(host) {
  const body = el("div", { className: "blocks", ariaLabel: host.label ?? "Text" });
  const { send, fail } = host, openMenu = menus(fail);
  const marksHas = (key) => !host.marks || host.marks.includes(key);
  const has = (k) => {
    if (k.does === "tone") return marksHas(k.key);
    if (k.does === "colour") return marksHas("color") || marksHas("highlight");
    if (k.does === "web") return marksHas("link");
    if (k.does === "remind") return marksHas("date");
    return k.does && k.does !== "become" ? k.does in ACTS || Boolean(host.acts?.[k.does]) : (k.type !== "path" || Boolean(host.path)) && (k.type !== "synced" || Boolean(host.synced)) && (!host.kinds || host.kinds(k));
  };
  const shut = host.shut ?? new Set();
  // the lines on the screen: { blocks }, as the host gave them
  let now = { blocks: [] };
  // a word an input method has not finished is never redrawn
  let composing = false;
  body.addEventListener("compositionstart", () => { composing = true; });
  // its last input event comes with it: after that
  body.addEventListener("compositionend", (e) => setTimeout(() => {
    composing = false;
    next = null;
    const text = ours(e.target) && e.target.closest(".txt"), b = text && lineOf(text);
    if (b && !asPainted(text, b)) { const at = selection(text); paintText(text, b); if (at) select(text, at); }
  }));
  // (a line of the host's may have an editor in it: what is in there is not of this one)
  const ours = (x) => x?.closest?.(".blocks") === body;
  const lineOf = (text) => lines(now.blocks).find((x) => x.id === text.closest("[data-id]")?.dataset.id);

  // (a table has lines in it that are not its own)
  const rowOf = (id) => [...body.querySelectorAll(`[data-id="${CSS.escape(id)}"] .txt`)].find((t) => ours(t) && t.closest("[data-id]").dataset.id === id);
  const lineEl = (id) => rows().find((r) => r.dataset.id === id);

  function blockEl(b, mirror, index) {
    const row = rowEl(b, mirror, index);
    // (a button's words are what it says, a preview's are its title)
    if (!CARDS.includes(b.type) || !b.text || ["button", "preview", "shown"].includes(b.type)) return row;
    delete row.dataset.id;
    return el("div", { className: "blk cardwords", dataset: { id: b.id } }, row, textEl(b, mirror));
  }
  // code in its colours, and again as it changes, whoever changes it
  function coloured(text, language) {
    import("./code.js").then(({ colour, languageOf }) => {
      let due = 0;
      const look = () => { due ||= requestAnimationFrame(() => { due = 0; if (text.isConnected) colour(text, languageOf(language)); }); };
      new MutationObserver(look).observe(text, { childList: true, characterData: true, subtree: true });
      look();
    }).catch(() => { /* it is read without */ });
  }
  // over a line of code: its language, and a copy of it
  function codeBar(b, mirror) {
    const name = el("span", { text: "Plain text" });
    import("./code.js").then(({ LANGUAGES, languageOf }) => { name.textContent = LANGUAGES[languageOf(b.language)]?.label ?? (b.language || "Plain text"); }).catch(() => { /* as it is */ });
    const pick = el("button", { type: "button", className: "codelang", ariaHasPopup: "dialog" }, name, icon("down", 12)); // small words in the corner of the code, as Notion has them: no frame, and it opens a list with a search
    pick.onclick = () => Promise.all([import("./code.js"), import("../../kit/picker.js")]).then(([{ LANGUAGES }, { picker }]) => picker(pick, { label: "Language",
      items: [{ value: "", label: "Plain text" }, ...Object.entries(LANGUAGES).map(([value, l]) => ({ value, label: l.label }))], onpick: (v) => {
        const l = mirror.blocks.find((x) => x.id === b.id);
        if (!l) return;
        l.language = v || undefined;
        send({ do: "set_prop", block: l.id, key: "language", value: v || null });
        redraw(mirror, l.id, "end");
      } })).catch(fail);
    const copy = el("c-iconbutton", { icon: "copy", size: "small", label: "Copy the code", onclick: async () => {
      try { await navigator.clipboard.writeText(mirror.blocks.find((x) => x.id === b.id)?.text ?? ""); } catch (e) { fail(e); return; }
      copy.icon = "check";
      setTimeout(() => { copy.icon = "copy"; }, 1500);
    } });
    return el("div", { className: "codebar" }, pick, copy);
  }
  function textEl(b, mirror) {
    const kind = CARDS.includes(b.type) ? "text" : b.type;
    const text = el("div", { className: `txt ${kind}`, contentEditable: "plaintext-only", spellcheck: true,
      role: "textbox", ariaLabel: KINDS.find((k) => k.type === kind)?.label ?? "Text", ariaMultiline: "true",
      dataset: { placeholder: b.type === "text" ? host.hint ?? "Type / for commands" : "" } });
    paintText(text, b);
    if (kind === "code" && b.language) coloured(text, b.language);
    text.addEventListener("input", () => onInput(b, text, mirror));
    text.addEventListener("keydown", (e) => {
      if ((e.ctrlKey || e.metaKey) && !e.altKey) markKey(e, b, text);
      if (/^(Arrow|Home|End|Page|Enter|Backspace|Delete)/.test(e.key)) next = null;
    });
    text.addEventListener("keydown", (e) => onKey(e, b, text, mirror));
    text.addEventListener("pointerdown", () => { next = null; });
    text.addEventListener("click", (e) => { const to = e.target.closest("a")?.dataset.to; if (to && getSelection().isCollapsed) host.open(to);
      const date = e.target.closest(".pdate");
      if (date && text.isContentEditable && getSelection().isCollapsed) changeDate(b, date); });
    // from an Edit menu, or a keyboard that has the keys itself
    text.addEventListener("beforeinput", (e) => {
      const key = { formatBold: "bold", formatItalic: "italic", formatUnderline: "underline", formatStrikeThrough: "strike" }[e.inputType];
      if (key) { e.preventDefault(); toggleMark(key, b, text); return; }
      // over or behind marks WebKit writes the letters into an element with a look
      // of its own: in such a line they are put in here
      if (e.inputType !== "insertText" || !e.data || composing || e.isComposing || !styled.has(text)) return;
      const at = selection(text), was = plain(text);
      if (!at) return;
      e.preventDefault();
      text.textContent = was.slice(0, at.start) + e.data + was.slice(at.end);
      select(text, { start: at.start + e.data.length, end: at.start + e.data.length });
      onInput(b, text, mirror);
    });
    return text;
  }
  // a line of a card, out
  function takeOut(b, mirror) {
    mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
    send({ do: "delete_block", block: b.id });
    redraw(mirror, null, 0);
  }

  function rowEl(b, mirror, index) {
    const theirs = host.row?.(b, mirror, index);
    if (theirs) return theirs;
    if (b.type === "table") {
      const remove = () => {
        if (mirror.blocks.length === 1) addLine(mirror, 0);
        mirror.blocks.splice(mirror.blocks.indexOf(b), 1);
        send({ do: "delete_block", block: b.id });
        redraw(mirror, (mirror.blocks[index] ?? mirror.blocks.at(-1)).id, 0);
      };
      return el("div", { className: "blk tablecard", dataset: { id: b.id } }, tableEl(b, {
        menu: openMenu,
        line: (c) => textEl(c, mirror), act: (edit, to) => host.shaped(Array.isArray(edit) ? edit.map((e) => ({ ...e, block: b.id })) : { ...edit, block: b.id }, to), remove, become: host.become && (() => host.become(b, mirror)), sides: host.sides !== false,
        turn: (key) => { b.table[key] = !b.table[key]; send({ do: "set_prop", block: b.id, key, value: b.table[key] }); redraw(mirror, null, 0); } }));
    }
    if (b.type === "toc") {
      return el("div", { className: "blk ptoccard", dataset: { id: b.id } }, contents(mirror),
        el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => takeOut(b, mirror) }));
    }
    if (b.type === "path") {
      return el("div", { className: "blk ptoccard ppathline", dataset: { id: b.id } }, host.path?.(mirror) ?? el("span", { text: "Where this page is" }),
        el("c-iconbutton", { icon: "x", size: "small", label: "Remove", onclick: () => takeOut(b, mirror) }));
    }
    if (b.type === "divider") return el("hr", { className: "blk divider", dataset: { id: b.id }, tabIndex: 0 });
    const mark = b.type === "bullet" ? el("span", { className: "mark", text: "•", ariaHidden: "true" })
      : b.type === "number" ? el("span", { className: "mark", text: `${numbers(mirror.blocks)[index]}.`, ariaHidden: "true" })
        : b.type === "todo" ? tickEl(b)
        : b.type === "toggle" ? foldEl(b, mirror)
          : null;
    if (b.type === "callout") {
      const set = (key, value) => { b[key] = value; send({ do: "set_prop", block: b.id, key, value }); };
      const row = el("div", { dataset: { id: b.id } });
      const look = () => { for (const c of [...row.classList]) if (c.startsWith("bg-")) row.classList.remove(c); row.classList.add("blk", "callout", `bg-${b.tone || "grey"}`); };
      look();
      const tone = el("c-iconbutton", { icon: "tone", size: "small", label: "Colour", popup: "dialog", onclick: async () => {
        const { popover } = await import("../../kit/popover.js");
        const p = popover(tone, { label: "Colour", body: el("c-tones", { label: "Behind", kind: "behind", value: b.tone || "", onchange: (e) => { p.close(); set("tone", e.detail || null); look(); nest(mirror); } }) });
      } });
      row.append(iconButton({ what: "Callout icon", current: b.icon ?? "", used: host.recent, choose: (v) => set("icon", v || null) }), textEl(b, mirror), tone);
      return row;
    }
    // (a heading's arrow stands right behind its words: a press behind both is one in the words)
    const head = /^h[123]$/.test(b.type);
    return el("div", { className: `blk ${b.type}`, dataset: { id: b.id }, onmousedown: head ? (e) => { if (e.target === e.currentTarget) { e.preventDefault(); focusAt(b.id, "end"); } } : null }, mark, textEl(b, mirror), head ? foldEl(b, mirror) : null, b.type === "code" && host.languages ? codeBar(b, mirror) : null);
  }

  // the headings, each a way to it
  function contents(mirror) {
    const heads = mirror.blocks.filter((x) => /^h[123]$/.test(x.type) && x.text?.trim());
    const top = Math.min(...heads.map((x) => Number(x.type[1])));
    return el("nav", { className: "ptoc", ariaLabel: "Contents" }, ...(heads.length ? heads.map((x) => el("button", { type: "button", className: `d${Number(x.type[1]) - top}`, text: x.text,
      onclick: () => { const t = rowOf(x.id); t?.scrollIntoView({ block: "center" }); focusAt(x.id, "end"); } })) : [el("p", { className: "empty", text: "The headings will stand here" })]));
  }
  function drawContents(mirror) {
    for (const n of body.querySelectorAll(".ptoc")) if (ours(n)) n.replaceWith(contents(mirror));
  }

  // The box is part of its line: a click on it leaves the cursor in the line, and
  // Enter on it goes on as in the text. A finger's touch brings up no keyboard
  function tickEl(b) {
    const line = () => tick.closest(".blk").querySelector(".txt");
    const tick = el("c-tick", { className: "tick", checked: Boolean(b.checked), label: "Done",
      onpointerdown: (e) => { if (e.pointerType !== "touch" && document.activeElement !== line()) tick.addEventListener("click", () => focusAt(b.id, "end"), { once: true }); },
      // (the box itself would take the cursor out of the text)
      onmousedown: (e) => e.preventDefault(),
      onkeydown: (e) => {
        if (e.key !== "Enter") return;
        e.preventDefault();
        focusAt(b.id, "end");
        line().dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true }));
      },
      onchange: (e) => { b.checked = e.detail; send({ do: "set_prop", block: b.id, key: "checked", value: b.checked }); } });
    return tick;
  }

  // the marked runs of a line; where the host reads an address as a link, it is one here too
  const shownRuns = (b) => (host.addresses && b.type !== "code" && /https?:\/\//i.test(b.text ?? "") ? addressed(runsOf(b)) : b.spans);

  // a block's text, its marked runs as elements (the mark's name a class)
  function painted(b) {
    const runs = shownRuns(b);
    if (!runs) return [document.createTextNode(b.text ?? "")];
    return runs.map((sp) => {
      let node = sp.emoji ? el("span", {}, ...emojiEls(sp)) : document.createTextNode(sp.text);
      if (sp.page) node = host.link(sp, node);
      if (sp.mention) node = el("span", { className: "pwho" }, node);
      if (sp.date) node = el("span", { className: `pdate${reminds(sp.date) ? " rings" : ""}`, title: reminds(sp.date) || "Change the date", dataset: { date: sp.date } }, node);
      for (const m of sp.marks) node = el(MARK_TAGS[m] ?? "span", {}, node);
      const tones = [sp.color && `t-${sp.color}`, sp.highlight && `bg-${sp.highlight}`].filter(Boolean).join(" ");
      if (tones) node = el("span", { className: tones }, node);
      return sp.link ? el("a", { dataset: { to: sp.link }, title: sp.link }, node) : node;
    });
  }
  // the lines that have or had marks on the screen
  const styled = new WeakSet();
  function paintText(text, b) {
    if (shownRuns(b)) { styled.add(text); text.replaceChildren(...painted(b)); } else text.textContent = b.text ?? "";
  }
  // the engine puts what is typed where it likes at the edge of a mark
  function asPainted(text, b) {
    if (!shownRuns(b) && !text.querySelector("b, i, u, s, code, a, span")) return true;
    const has = text.cloneNode(true), want = el("div", {}, ...painted(b));
    has.normalize();
    return has.childNodes.length === want.childNodes.length && [...has.childNodes].every((n, i) => n.isEqualNode(want.childNodes[i]));
  }

  // The person's own emoji (shared/emoji): the text is the name, `:cat:`, and what is
  // seen is the picture once it is there. `host.picture` has its address
  function emojiEls({ text, emoji }) {
    // (two beside each other are one run; what an older app left of a name is words)
    return text.split(/(:[^:\s]+:)/).filter(Boolean).map((t) => {
      if (!/^:[^:\s]+:$/.test(t)) return document.createTextNode(t);
      const e = el("span", { className: "pemo", contentEditable: "false", role: "img", ariaLabel: t, title: t, dataset: { now: t, of: emoji } }, el("span", { text: t }));
      if (drawnEmoji.has(emoji)) drawEmoji(e, drawnEmoji.get(emoji)); else readEmoji(emoji);
      return e;
    });
  }
  function drawEmoji(e, src) {
    if (!src) return;
    e.classList.add("seen");
    e.style.backgroundImage = `url("${src}")`;
  }
  async function readEmoji(file) {
    if (readingEmoji.has(file)) return;
    readingEmoji.add(file);
    const lock = locks;
    try {
      const src = await host.picture(file);
      if (lock !== locks) return;
      drawnEmoji.set(file, src);
      for (const e of document.querySelectorAll(`.pemo[data-of="${CSS.escape(file)}"]`)) drawEmoji(e, src);
    } catch { /* the name is shown, and it is asked for again when the line is drawn next */ } finally { readingEmoji.delete(file); }
  }

  // what was turned on or off with nothing chosen, for what is typed at that place
  let next = null;
  // the colour given last
  let lastTone = ["highlight", "yellow"];

  function sendMark(b, start, end, key, to) {
    send({ do: "mark", block: b.id, start, end, key, on: Boolean(to), ...(typeof to === "string" && to ? { value: to } : {}) });
  }
  // `to`: true or a value, or nothing to take the mark away. Shown at once, then sent
  function putMark(b, { start, end }, key, to) {
    const text = rowOf(b.id);
    if (!text || start === end) return;
    if (to && (key === "color" || key === "highlight")) lastTone = [key, to];
    b.spans = marked(runsOf(b), start, end, key, to);
    paintText(text, b);
    text.focus({ preventScroll: true });
    select(text, { start, end });
    sendMark(b, start, end, key, to);
  }
  function toggleMark(key, b, text) {
    if (!marksHas(key)) return;
    const at = composing ? null : selection(text);
    if (!at) return;
    if (at.start !== at.end) { putMark(b, at, key, !carried(runsOf(b), at.start, at.end, key)); return; }
    const set = turned(runsOf(b), at.start, next?.block === b.id && next.at === at.start ? next.set : null, key);
    next = set && { block: b.id, at: at.start, set };
  }

  // what a line can become, for a menu; nothing for one that is not words
  const becomes = (b, mirror) => (b.type === "cell" || CARDS.includes(b.type) || b.type === "page" ? [] : LINES.filter(has).map((k) => ({ label: k.label, checked: k.type === b.type, onpick: () => become(b, mirror, k.type) })));
  function become(b, mirror, type) {
    const row = rowOf(b.id), at = row?.contains(document.activeElement) && selection(row);
    b.type = type;
    send({ do: "set_type", block: b.id, type });
    redraw(mirror, b.id, at || "end");
  }

  // Ctrl or Cmd with B, I, U, E (code), Shift+S or Shift+X (struck), K (a link), Shift+H (the last colour)
  function markKey(e, b, text) {
    const k = e.key.toLowerCase();
    const key = !e.shiftKey ? MARK_KEYS[k] : k === "s" || k === "x" ? "strike" : null;
    if (key) toggleMark(key, b, text);
    else if (k === "k" && !e.shiftKey) {
      // (with nothing chosen it is the host's own, where that has a use for it)
      const at = selection(text);
      if (host.does && at?.start === at?.end) return;
      bar.link().catch(fail);
    }
    else if (k === "h" && e.shiftKey && marksHas(lastTone[0])) {
      const at = selection(text), [which, tone] = lastTone;
      if (at) putMark(b, at, which, carried(runsOf(b), at.start, at.end, which) === tone ? "" : tone);
    } else return;
    e.preventDefault();
    e.stopPropagation();
  }

  // ---- lines inside lines (nest.js) ----

  function foldEl(b, mirror) {
    const open = !shut.has(b.id);
    // (a heading's is shown once something stands below it)
    return el("span", { className: "fold", hidden: b.type !== "toggle" }, el("c-iconbutton", { icon: "down", size: "small", label: open ? "Close" : "Open", onclick: () => turnFold(b, mirror, open) }));
  }
  function turnFold(b, mirror, close) {
    if (close) shut.add(b.id); else shut.delete(b.id);
    host.folded?.(shut);
    const row = lineEl(b.id);
    const had = row?.querySelector(".fold")?.contains(document.activeElement);
    row?.querySelector(".fold")?.replaceWith(foldEl(b, mirror));
    nest(mirror);
    if (had) row.querySelector(".fold button").focus();
  }
  // the lines' elements in the order of the page; and those with columns side by side
  const rows = () => [...body.children].flatMap((r) => (r.classList.contains("cols") ? [...r.children].flatMap((c) => [...c.children].filter((x) => x.className !== "coledge")) : [r]));
  // (`edges`: they can be drawn wider)
  function aside(blocks, all, edges = false) {
    const out = [];
    let i = 0;
    for (const g of columns(blocks)) {
      const group = el("div", { className: "cols" }, ...g.cols.map((c) => el("div", { className: "col", dataset: { n: String(c.n) } }, ...all.slice(c.from, c.to))));
      parts(group, widths(blocks, g));
      if (edges) edgesOf(group, g, blocks);
      out.push(...all.slice(i, g.from), group);
      i = g.to;
    }
    return [...out, ...all.slice(i)];
  }
  const parts = (group, list) => { [...group.children].forEach((c, k) => { c.style.flexGrow = list ? String(list[k]) : ""; }); };
  // the edge between two columns: drawn, moved with the arrow keys, and pressed twice all are alike
  function edgesOf(group, g, blocks) {
    const even = () => whole100(g.cols.map(() => 1));
    let now = widths(blocks, g);
    const tell = () => all.forEach((e, k) => { e.ariaValueNow = String((now ?? even())[k]); });
    const keep = (list) => {
      now = list;
      parts(group, now);
      tell();
      host.cut();
      const d = depths(blocks);
      g.cols.forEach((c, k) => { for (let i = c.from; i < c.to; i++) if (!d[i]) setWidth(blocks[i], list?.[k] ?? null); });
    };
    const all = g.cols.slice(1).map((_, k) => {
      const e = el("div", { className: "coledge", role: "separator", tabIndex: 0, ariaOrientation: "vertical", ariaLabel: "Width of the columns", contentEditable: "false",
        ondblclick: () => keep(null),
        onkeydown: (x) => { const by = { ArrowLeft: -5, ArrowRight: 5 }[x.key]; if (!by || x.ctrlKey || x.metaKey || x.altKey) return; x.preventDefault(); x.stopPropagation(); keep(drawn(now ?? even(), k, by)); } });
      e.addEventListener("pointerdown", (x) => {
        if (x.button || x.pointerType === "touch") return;
        x.preventDefault();
        x.stopPropagation();
        const was = now ?? even(), wide = [...group.children].reduce((n, c) => n + c.getBoundingClientRect().width, 0);
        let to = null;
        const end = () => { for (const [type, f] of on) document.removeEventListener(type, f, true); e.classList.remove("on"); };
        const back = () => { end(); parts(group, now); };
        const on = [["pointermove", (m) => { if (to || Math.abs(m.clientX - x.clientX) > 2) parts(group, to = drawn(was, k, Math.round(((m.clientX - x.clientX) * 100) / wide))); }],
          ["pointerup", () => { end(); if (to) keep(to); }], ["pointercancel", back],
          ["keydown", (y) => { if (y.key === "Escape") { y.preventDefault(); y.stopPropagation(); back(); } }], ["selectstart", (s) => s.preventDefault()]];
        e.classList.add("on");
        for (const [type, f] of on) document.addEventListener(type, f, true);
      });
      group.children[k].append(e);
      return e;
    });
    tell();
  }
  // how far in each line stands, and which are out of sight
  function nest(mirror) {
    const all = rows(), d = depths(mirror.blocks), gone = folded(mirror.blocks, shut, d), box = boxes(mirror.blocks, gone, d);
    mirror.blocks.forEach((b, i) => {
      const row = all[i];
      if (!row) return;
      for (const c of [...row.classList]) if (/^in\d$/.test(c)) row.classList.remove(c);
      if (d[i]) row.classList.add(`in${d[i]}`);
      row.classList.toggle("shut", folds(b) && shut.has(b.id));
      if (b.type !== "toggle" && folds(b)) row.querySelector(".fold").hidden = reach(mirror.blocks, i, d) === i + 1;
      row.hidden = gone.has(i);
      boxed(row, b, box.get(i));
    });
    for (const g of body.querySelectorAll(":scope > .cols")) g.hidden = !g.querySelector(".blk:not([hidden])");
  }
  // the next line in sight, up or down
  function near(mirror, i, to) {
    const gone = folded(mirror.blocks, shut);
    for (i += to; gone.has(i); ) i += to;
    return i;
  }
  // a line, with what stands in it, one step in or out
  function shift(b, mirror, by) {
    const row = rowOf(b.id), at = row ? caret(row) : 0;
    if (!stepIn(b, mirror, by)) return false;
    redraw(mirror, b.id, at);
    return true;
  }
  function stepIn(b, mirror, by) {
    const to = shifted(mirror.blocks, mirror.blocks.indexOf(b), by);
    if (!to || (by > 0 && host.nests && !host.nests(b, mirror.blocks[mirror.blocks.indexOf(b) - 1]))) return false;
    // (one that comes out of another stays in its column)
    const n = columnOf(b, mirror);
    for (const [i, depth] of to) { setDepth(mirror.blocks[i], depth); setColumn(mirror.blocks[i], depth ? null : n); }
    // (what it went into may be shut)
    for (const t of over(mirror.blocks, mirror.blocks.indexOf(b))) shut.delete(t.id);
    return true;
  }
  // a line, with what stands inside it, to another place, in that column or in none;
  // `first` is done before, as one step with it
  function moveTo(b, mirror, gap, depth, column = null, first = null) {
    const row = rowOf(b.id), at = row?.contains(document.activeElement) ? caret(row) : 0;
    if (!putAt(b, mirror, gap, depth, column, first, host.cut)) return false;
    settle(mirror);
    redraw(mirror, b.id, at);
    return true;
  }
  function putAt(b, mirror, gap, depth, column, first, cut) {
    const m = placed(mirror.blocks, mirror.blocks.indexOf(b), gap, depth, shut, Boolean(first) || column !== columnOf(b, mirror));
    if (!m) return false;
    const other = column !== columnOf(b, mirror);
    cut?.();
    first?.();
    mirror.blocks.splice(0, mirror.blocks.length, ...m.list);
    m.depths.forEach((deep, k) => {
      const x = m.list[m.at + k];
      send({ do: "move_block", block: x.id, after: m.list[m.at + k - 1]?.id ?? null });
      setDepth(x, deep);
      setColumn(x, deep ? null : column);
      if (other || deep) setWidth(x, null);
    });
    for (const t of over(mirror.blocks, m.at)) shut.delete(t.id);
    return true;
  }
  // several, one behind the other, before the line at `gap`
  function moveAll(list, mirror, { gap, depth, column = null }) {
    const go = list.flatMap((b) => whole(b, mirror));
    let i = gap;
    while (go.includes(mirror.blocks[i])) i++;
    const before = mirror.blocks[i];
    host.cut();
    for (const b of list) putAt(b, mirror, before ? mirror.blocks.indexOf(before) : mirror.blocks.length, depth, column);
    settle(mirror);
    redraw(mirror, null);
  }
  const moveBeside = (b, mirror, to) => { const g = beside(mirror.blocks, mirror.blocks.indexOf(b), to, shut); return Boolean(g) && moveTo(b, mirror, g.gap, g.depth, g.column); };
  const columnOf = (b, mirror) => columnAt(mirror.blocks, mirror.blocks.indexOf(b))?.n ?? null;
  // a column alone is none, and those that lost their first count from 1 again (behind
  // other columns they would be taken for more of them)
  function settle(mirror) {
    const d = depths(mirror.blocks);
    mirror.blocks.map((x, i) => {
      if (!x.column || d[i]) return null;
      const at = columnAt(mirror.blocks, i, d);
      return [x, !at ? null : at.of.cols[0].n === 1 ? at.n : at.of.cols.findIndex((c) => c.n === at.n) + 1];
    }).forEach((to) => to && setColumn(...to));
  }
  // the line that `b` can go right of, as the place of its top: not one that goes along, and four are the most
  function sideOf(b, mirror, by) {
    if (!host.columns) return null;
    const d = depths(mirror.blocks);
    while (d[by]) by--;
    const at = columnAt(mirror.blocks, by, d);
    return whole(b, mirror).includes(mirror.blocks[by]) || at?.of.cols.length === MOST ? null : { by, at, d };
  }
  // a line, with what goes along, into a column of its own right of line `by`
  function moveAside(b, mirror, by) {
    const to = sideOf(b, mirror, by);
    if (!to) return;
    const { at, d } = to, { blocks } = mirror;
    const k = at ? at.of.cols.findIndex((c) => c.n === at.n) : 0, cols = at ? at.of.cols : [{ from: to.by, to: along(blocks, to.by, shut, d) }];
    const tops = cols.map((c) => blocks.slice(c.from, c.to).filter((x, j) => !d[c.from + j]));
    moveTo(b, mirror, cols[k].to, 0, k + 2, () => {
      settle(mirror);
      tops.forEach((all, j) => { for (const x of all) setColumn(x, j + (j > k ? 2 : 1)); });
    });
  }
  // `n` columns where the empty line `b` stands, behind those it is in
  function makeColumns(b, mirror, n) {
    const { blocks } = mirror, d = depths(blocks), i = blocks.indexOf(b);
    let top = i;
    while (d[top]) top--;
    const gap = columnAt(blocks, i, d)?.of.to ?? (d[i] ? behind(d, top) : i);
    if (gap !== i) moveTo(b, mirror, gap, 0); else host.cut();
    settle(mirror);
    setColumn(b, 1);
    let at = behind(depths(blocks), blocks.indexOf(b));
    const put = (column) => {
      const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
      send({ do: "add_block", after: blocks[at - 1].id, new: nb.id, type: "text" });
      blocks.splice(at++, 0, nb);
      setColumn(nb, column);
    };
    for (let c = 2; c <= n; c++) put(c);
    // (a line to go on in under them)
    if (at === blocks.length) put(null);
    redraw(mirror, b.id, 0);
  }
  // the lines of `b` and what stands inside it
  const within = (b, mirror) => { const i = mirror.blocks.indexOf(b); return mirror.blocks.slice(i, behind(depths(mirror.blocks), i)); };
  // the same, and a shut heading with what it hides (deleted, it leaves that in sight)
  const whole = (b, mirror) => { const i = mirror.blocks.indexOf(b); return mirror.blocks.slice(i, along(mirror.blocks, i, shut)); };
  function copyLine(b, mirror) {
    const lines = whole(b, mirror), fresh = lines.map(() => `new-${crypto.randomUUID()}`);
    host.shaped({ do: "copy_blocks", block: b.id, blocks: lines.map((x) => x.id), after: lines.at(-1).id, new: fresh }, () => ({ id: fresh[0] }));
  }
  function dropLine(b, mirror) {
    if (host.drop?.(b, mirror)) return;
    // (a page inside it goes to Deleted, by its own line)
    const lines = within(b, mirror).filter((x) => x.type !== "page"), i = mirror.blocks.indexOf(b);
    host.cut();
    for (const x of lines) { mirror.blocks.splice(mirror.blocks.indexOf(x), 1); send({ do: "delete_block", block: x.id }); }
    settle(mirror);
    if (!mirror.blocks.length) addLine(mirror, 0);
    redraw(mirror, (mirror.blocks[i] ?? mirror.blocks.at(-1)).id, 0);
  }
  function lineItems(b, mirror) {
    const kinds = becomes(b, mirror), way = (to) => Boolean(beside(mirror.blocks, mirror.blocks.indexOf(b), to, shut));
    return [
      ...(b.type === "page" ? [] : [{ label: "Duplicate", icon: "copy", hint: "Ctrl D", onpick: () => copyLine(b, mirror) }]),
      { label: "Move up", hint: "Ctrl Shift ↑", disabled: !way(-1), onpick: () => moveBeside(b, mirror, -1) },
      { label: "Move down", hint: "Ctrl Shift ↓", disabled: !way(1), onpick: () => moveBeside(b, mirror, 1) },
      ...(host.acts?.lineaddress ? [{ label: b.type === "page" ? "Copy link" : "Copy link to line", icon: "clip", onpick: () => host.acts.lineaddress(b, mirror) }] : []),
      ...(host.acts?.comment ? [{ label: "Comment", icon: "comment", onpick: () => host.acts.comment(b, mirror) }] : []),
      ...(host.synced && !["page", "synced"].includes(b.type) ? [{ label: "Turn into synced block", icon: "again", onpick: () => host.acts.synced(b, mirror) }] : []),
      ...(host.previews?.(b) ? [{ label: "Show preview", icon: "globe", onpick: () => host.acts.preview(b, mirror) }] : []),
      ...(host.acts?.moveout ? [{ label: "Move to", icon: "folder", onpick: () => host.acts.moveout(b, mirror) }] : []),
      { label: "Delete", icon: "trash", danger: true, onpick: () => dropLine(b, mirror) },
      ...(kinds.length ? ["-", { heading: "Turn into" }, ...kinds, ...(host.acts?.topage && b.type !== "code" ? [{ label: "Page", ...(kinds.some((k) => k.checked !== undefined) ? { checked: false } : {}), onpick: () => host.acts.topage(b, mirror) }] : [])] : [])];
  }
  // ---- several lines at once (many.js) ----

  const many = !host.does ? null : manyLines({ body, rows, shut, leaves: host.leaves, lines: () => now.blocks, whole: (b) => whole(b, now),
    back(id, left) { focusAt(id, "end"); leaving = Boolean(left); },
    act: (name, list, e) => together[name](list, e),
    copied(list) {
      const d = depths(now.blocks), least = Math.min(...list.map((b) => d[now.blocks.indexOf(b)]));
      clip = markdownOf(list.map((b) => ({ ...b, text: b.text ?? b.title ?? b.name ?? "", depth: d[now.blocks.indexOf(b)] - least })));
      // (a file or a table is more than its words: the host keeps them as they are)
      send({ do: "keep_lines", block: list[0].id, blocks: list.map((b) => b.id) });
      return clip;
    },
    paste: (e, b) => putLines(e.clipboardData.getData("text/plain"), b),
  });
  const plainOf = (b) => !CARDS.includes(b.type) && b.type !== "page";
  const together = {
    look: ([b]) => Boolean(host.look?.(b, lineEl(b.id))),
    delete(list) {
      const mirror = now, i = mirror.blocks.indexOf(list[0]);
      many.clear();
      // (a page inside goes to Deleted, by its own line)
      const pages = list.filter((b) => b.type === "page"), gone = list.filter((b) => b.type !== "page").flatMap((b) => within(b, mirror)).filter((b) => b.type !== "page");
      host.cut();
      for (const b of gone) { host.drop?.(b, mirror); mirror.blocks.splice(mirror.blocks.indexOf(b), 1); send({ do: "delete_block", block: b.id }); }
      for (const b of pages) host.drop?.(b, mirror);
      settle(mirror);
      if (!mirror.blocks.length) addLine(mirror, 0);
      redraw(mirror, null);
      // behind the line before, where a paste puts them back; one without words is chosen
      const by = mirror.blocks[i ? near(mirror, i, -1) : 0];
      if (rowOf(by.id)) focusAt(by.id, i ? "end" : 0); else many.choose([by], by.id, by.id);
    },
    copy(list) {
      const lines = list.flatMap((b) => whole(b, now)).filter((b) => b.type !== "page"), fresh = lines.map(() => `new-${crypto.randomUUID()}`);
      if (lines.length) host.shaped({ do: "copy_blocks", block: list[0].id, blocks: lines.map((x) => x.id), after: whole(list.at(-1), now).at(-1).id, new: fresh }, () => { many.choose(now.blocks.filter((b) => fresh.includes(b.id)), fresh[0], fresh.at(-1)); });
    },
    move(list, way) {
      const g = beside(now.blocks, now.blocks.indexOf(way < 0 ? list[0] : list.at(-1)), way, shut);
      if (g) moveAll(list, now, g);
    },
    up: (list) => together.move(list, -1),
    down: (list) => together.move(list, 1),
    in(list) { host.cut(); for (const b of list) stepIn(b, now, 1); redraw(now, null); },
    out(list) { host.cut(); for (const b of list) stepIn(b, now, -1); redraw(now, null); },
    turn(type) {
      host.cut();
      for (const b of many.chosen()) if (becomes(b, now).length) { b.type = type; send({ do: "set_type", block: b.id, type }); }
      redraw(now, null);
    },
    kind(list, e) { const type = BY_NUMBER[Number(e.code.slice(-1))]; if (has({ type })) together.turn(type); },
    do(list) {
      const ticks = many.chosen().filter((b) => b.type === "todo"), on = ticks.some((b) => !b.checked);
      host.cut();
      for (const b of ticks) { b.checked = on; send({ do: "set_prop", block: b.id, key: "checked", value: on }); }
      if (ticks.length) redraw(now, null); else for (const b of list) if (folds(b)) turnFold(b, now, !shut.has(b.id));
    },
    mark(list, e) {
      const key = MARK_KEYS[e.key.toLowerCase()], words = many.chosen().filter((b) => plainOf(b) && b.type !== "code" && b.text);
      if (!key || !marksHas(key) || !words.length) return;
      const on = !words.every((b) => carried(runsOf(b), 0, b.text.length, key));
      host.cut();
      for (const b of words) { b.spans = marked(runsOf(b), 0, b.text.length, key, on); sendMark(b, 0, b.text.length, key, on); paintText(rowOf(b.id), b); }
    },
    menu(list) { const row = lineEl(list[0].id); openMenu(row, itemsFor(list[0]), { label: "Lines" }); },
  };
  // a right click: the line's menu, there; in a field or a database it is theirs
  if (many) body.addEventListener("contextmenu", (e) => {
    const i = rows().findIndex((r) => r.contains(e.target));
    if (i < 0 || e.pointerType === "touch" || matchMedia("(pointer: coarse)").matches || e.target.closest("input, textarea, .pinset, .ptable") || !ours(e.target)) return;
    e.preventDefault();
    closeSlash();
    const b = now.blocks[i];
    if (!many.has(b.id)) many.choose([b], b.id, b.id);
    openMenu(body, itemsFor(b), { label: "Line", at: { x: e.clientX, y: e.clientY } });
  });
  // the menu of a line, or of all that are chosen when it is one of them
  function itemsFor(b) {
    if (!many?.has(b.id) || many.size() < 2) return lineItems(b, now);
    const list = many.tops(), kinds = many.chosen().filter((x) => becomes(x, now).length);
    return [
      ...(host.count ? [{ heading: host.count(many.chosen().map((x) => rowOf(x.id)?.textContent ?? "").join("\n")) }] : []),
      { label: "Duplicate", icon: "copy", hint: "Ctrl D", onpick: () => together.copy(list) },
      { label: "Move up", hint: "Ctrl Shift ↑", disabled: !beside(now.blocks, now.blocks.indexOf(list[0]), -1, shut), onpick: () => together.up(list) },
      { label: "Move down", hint: "Ctrl Shift ↓", disabled: !beside(now.blocks, now.blocks.indexOf(list.at(-1)), 1, shut), onpick: () => together.down(list) },
      { label: "Delete", icon: "trash", hint: "Del", danger: true, onpick: () => together.delete(list) },
      ...(kinds.length ? ["-", { heading: "Turn into" }, ...becomes(kinds[0], now).map((k, i) => ({ label: k.label, checked: kinds.every((x) => x.type === LINES.filter(has)[i].type), onpick: () => together.turn(LINES.filter(has)[i].type) }))] : [])];
  }
  // what was copied here last goes in as the lines it was; other words with line breaks as
  // the lines they are in Markdown. Says whether it was that
  function putLines(text, after) {
    if (!host.lines || !after) return false;
    text = text.replace(/\r\n?/g, "\n");
    const own = clip !== null && clip === text;
    if (!own && !/\S\n+\S/.test(text)) return false;
    import("./adds.js").then(({ adds }) => host.lines(after, adds(text), now, own)).catch(fail);
    return true;
  }

  function setDepth(b, depth) {
    if ((b.depth ?? 0) === depth) return;
    b.depth = depth || undefined;
    send({ do: "set_prop", block: b.id, key: "depth", value: depth });
  }
  function setColumn(b, n) {
    if ((b.column ?? null) === n) return;
    b.column = n ?? undefined;
    send({ do: "set_prop", block: b.id, key: "column", value: n });
  }

  function setWidth(b, n) {
    if ((b.colwidth ?? null) === n) return;
    b.colwidth = n ?? undefined;
    send({ do: "set_prop", block: b.id, key: "colwidth", value: n });
  }

  // `spans`: how it is marked now. The app marks what is new by what stands
  // before it, as `typed` does; where that is not what is meant, it is told
  function sendText(b, text, spans) {
    const was = b.text ?? "", runs = runsOf(b);
    send({ do: "set_text", block: b.id, text }, was, Boolean(b.spans));
    b.text = text;
    b.spans = spans;
    for (const { start, end, key, to } of toTell(runs, was, text, spans)) sendMark(b, start, end, key, to);
  }

  function onInput(b, text, mirror) {
    let value = plain(text);
    const was = b.text ?? "", runs = runsOf(b);
    // (behind "- " the box of a checklist too, as Markdown has it)
    const short = !host.shortcuts() ? null : b.type === "text" ? shortcut(value, has) : b.type === "bullet" && /^\[ ?\] /.test(value) ? shortcut(value, has) : null, s = short && has(short) ? short : null;
    if (s) {
      // as typed, first: one undo gives that back
      sendText(b, value, typed(runs, was, value).spans);
      host.cut();
      b.type = s.type;
      value = s.rest;
      send({ do: "set_type", block: b.id, type: s.type });
      sendText(b, value, typed(runsOf(b), b.text, value).spans);
      redraw(mirror, b.id, value.length);
      return;
    }
    const asks = b.type === "code" ? null : host.offers?.(value, caret(text));
    // an engine may leave a line break behind in a line with nothing in it
    if (!value && text.firstChild) text.replaceChildren();
    const now = typed(runs, was, value, caret(text));
    let { spans } = now;
    if (next?.block === b.id && next.at === now.from && now.end > now.from) for (const [key, to] of Object.entries(next.set)) spans = marked(spans ?? [{ text: value, marks: [] }], now.from, now.end, key, to);
    // (a word an input method is still making keeps it: the word is typed anew with each key)
    if (!composing) next = null;
    sendText(b, value, spans);
    // Markdown's marks around words, closed by the letter just typed
    const made = b.type !== "code" && host.shortcuts() && !composing && now.end === now.from + 1 && around(value, now.end);
    if (made && marksHas(made.key)) {
      // as typed, first: one undo gives that back
      host.cut();
      const { from, inner, key, to } = made, size = (value.length - made.end), lead = made.key === "link" ? 1 : (made.end - from - inner.length) / 2;
      const runs = runsOf(b), at = from + inner.length;
      const words = marked([...cut(runs, 0, from), ...cut(runs, from + lead, from + lead + inner.length), ...cut(runs, made.end, value.length)], from, at, key, to);
      value = value.slice(0, from) + inner + (size ? value.slice(-size) : "");
      sendText(b, value, words);
      paintText(text, b);
      select(text, { start: at, end: at });
      // what is typed on is as it was before them
      next = carried([{ marks: [], ...under(runsOf(b), at), text: "x" }], 0, 1, key) ? { block: b.id, at, set: { [key]: false } } : null;
      closeSlash();
      return;
    }
    if (/^h[123]$/.test(b.type)) drawContents(mirror);
    if (!composing && !asPainted(text, b)) { const at = selection(text); paintText(text, b); if (at) select(text, at); }
    const part = b.type === "code" ? null : commandAsked(value, caret(text));
    if (b.type !== "code" && b.type !== "cell" && !CARDS.includes(b.type) && value.startsWith("/") && (!part || part.to === value.length)) slash(text, b, mirror, value.slice(1));
    else if (asks) offer(text, b, mirror, asks.hits, asks.query);
    // (a table's cell takes words, no lines, and what is no text becomes none)
    else if (part) offer(text, b, mirror, found(part.query).filter((k) => has(k) && (b.type !== "cell" || inCell(k)) && (becomes(b, mirror).length || !["turn", "become"].includes(k.does))).map((k) => ({ ...k, part })), part.query);
    else if (b.type !== "code" && emojiAsked(value, caret(text))) offerEmoji(text, b, mirror, emojiAsked(value, caret(text)));
    else closeSlash();
  }

  // an emoji by its name, behind ":"; the list is read the first time
  async function offerEmoji(text, b, mirror, { from, to, query }) {
    const [list, mine] = await Promise.all([emojiFor(query), host.useOwn ? ownFor(query) : []]);
    if (!text.isConnected || caret(text) !== to || b.text.slice(from, to).slice(1).replace(/[_-]/g, " ") !== query) return;
    offer(text, b, mirror, [...mine.map((own) => ({ own, label: own.name, hint: "", from, to })), ...list.map(([emoji, name]) => ({ emoji, label: `${emoji} ${name}`, hint: "", from, to }))].slice(0, 8));
  }
  function putEmoji(b, from, to, emoji) {
    host.used(emoji);
    putWords(b, from, to, emoji);
  }
  // one of the person's own: its name, and the picture's place as the host keeps it
  async function putOwn(b, from, to, { id }, mirror = now) {
    try {
      const { name, file } = await host.useOwn(id, mirror);
      if (now !== mirror) return;
      const end = Math.min(to, (b.text ?? "").length);
      putWords(b, Math.min(from, end), end, `:${name}:`, file);
    } catch (e) { fail(e); }
  }
  // `emoji`: the words are the name of this picture
  function putWords(b, from, to, words, emoji = "") {
    const text = rowOf(b.id), was = b.text ?? "", value = was.slice(0, from) + words + was.slice(to), at = from + words.length;
    // behind the word first, so that it looks as the word does, not as what is before it
    const both = was.slice(0, to) + words + was.slice(to), { spans } = typed(runsOf(b), was, both, to + words.length);
    host.cut();
    const all = typed(runsOf({ ...b, text: both, spans }), both, value, from).spans;
    sendText(b, value, emoji ? marked(all ?? runsOf({ text: value }), from, at, "emoji", emoji) : all);
    host.cut();
    if (!text) return;
    paintText(text, b);
    text.focus();
    select(text, { start: at, end: at });
  }

  // words that lead to `url`, with the cursor behind them and out of the link
  function putLink(b, from, to, words, url, key = "link") {
    const end = from + words.length;
    putWords(b, from, to, words);
    putMark(b, { start: from, end }, key, url);
    select(rowOf(b.id), { start: end, end });
    next = { block: b.id, at: end, set: { [key]: "" } };
  }
  // a press on a date: another day, a reminder, or words again
  function changeDate(b, words) {
    const text = rowOf(b.id), r = document.createRange();
    r.setStart(text, 0);
    r.setEndBefore(words);
    const start = r.toString().length, now = words.dataset.date, was = words.textContent;
    import("./askdate.js").then((m) => m.askDate(words, { now, done(to) {
      const line = lineOf(rowOf(b.id) ?? text);
      if (!line || line.text.slice(start, start + was.length) !== was) return;
      const end = start + was.length;
      // (words of the person's own stay)
      if (to && was === say(now)) putLink(line, start, end, say(to), to, "date"); else putMark(line, { start, end }, "date", to);
    } })).catch(fail);
  }

  let leaving = false;
  function onKey(e, b, text, mirror) {
    const i = mirror.blocks.indexOf(b);
    if ((e.ctrlKey || e.metaKey) && !e.altKey) {
      if (b.type === "cell") return;
      const to = e.shiftKey && { ArrowUp: -1, ArrowDown: 1 }[e.key];
      if (to) { e.preventDefault(); closeSlash(); moveBeside(b, mirror, to); }
      else if (!e.shiftKey && e.key.toLowerCase() === "d") { e.preventDefault(); if (!e.repeat) copyLine(b, mirror); }
      else if (e.shiftKey && /^Digit\d$/.test(e.code)) turnKey(e, b, mirror);
      else if (e.shiftKey && e.key.toLowerCase() === "m" && host.acts?.comment) { e.preventDefault(); const at = selection(text); host.acts.comment(b, mirror, at && at.start !== at.end ? at : null); }
      else if (many && !e.shiftKey && e.key.toLowerCase() === "a") { const at = selection(text); if (!b.text || (at?.start === 0 && at.end === b.text.length)) { e.preventDefault(); many.all(); } }
      else if (!e.shiftKey && e.key === "/") { e.preventDefault(); closeSlash(); grip.show(); }
      else if (!e.shiftKey && e.key === "Enter" && host.does) doLine(e, b, mirror);
      return;
    }
    if (e.altKey && (e.ctrlKey || e.metaKey) && e.code === "KeyT") { e.preventDefault(); foldAll(mirror); return; }
    if (menu && ["ArrowDown", "ArrowUp", "Enter", "Escape"].includes(e.key)) { menuKey(e); return; }
    if (b.type === "cell") { cellKey(e, b, text, mirror); return; }
    // Tab goes a step in, with Shift out; after Escape it leaves the page, as elsewhere
    if (e.key === "Escape") leaving = true;
    else if (e.key !== "Shift" && e.key !== "Tab") leaving = false;
    if (e.key === "Escape" && many) { e.preventDefault(); e.stopPropagation(); many.choose([b], b.id, b.id); return; }
    if (e.key === "Tab" && host.nests && !host.nests(b, b)) return;
    if (e.key === "Tab" && !e.altKey && !leaving) { e.preventDefault(); closeSlash(); shift(b, mirror, e.shiftKey ? -1 : 1); return; }
    const card = CARDS.includes(b.type);
    const back = e.key === "Backspace" && caret(text) === 0 && !getSelection().toString();
    // under a card, Backspace at their start makes a line of the words
    if ((e.key === "Enter" && !e.shiftKey && !e.isComposing) || (back && card)) {
      e.preventDefault();
      const at = caret(text), d = depths(mirror.blocks), end = behind(d, i);
      // an empty line that is the last where it stands goes a step out
      if (!b.text && !card && b.type !== "code" && d[i] && end === i + 1 && (d[i + 1] ?? 0) < d[i]) { shift(b, mirror, -1); return; }
      // an empty list item or quote ends the list
      if (!b.text && !card && b.type !== "text" && b.type !== "code") {
        b.type = "text";
        send({ do: "set_type", block: b.id, type: "text" });
        redraw(mirror, b.id, 0);
        return;
      }
      const rest = (b.text ?? "").slice(at);
      const keep = (b.text ?? "").slice(0, at);
      // in a callout: inside its box, which an empty line leaves. Behind a toggle: inside it when it is open, else another below it
      const holds = b.type === "callout" || (b.type === "toggle" && (!shut.has(b.id) || (rest && end > i + 1)));
      if (holds) shut.delete(b.id);
      const type = !holds && ["bullet", "number", "todo", "toggle"].includes(b.type) ? b.type : "text";
      const below = b.type === "toggle" && !holds && end > i + 1;
      const [left, right] = parted(b.spans, at), column = columnOf(b, mirror);
      const nb = { id: `new-${crypto.randomUUID()}`, type, text: rest, spans: right };
      const deep = d[i] + (holds || (!below && end > i + 1) ? 1 : 0);
      b.spans = left;
      b.text = keep;
      mirror.blocks.splice(below ? end : i + 1, 0, nb);
      if (below) send({ do: "add_block", after: mirror.blocks[end - 1].id, new: nb.id, type });
      else send({ do: "split", block: b.id, at, new: nb.id, type });
      setDepth(nb, deep);
      if (!deep) setColumn(nb, column);
      redraw(mirror, nb.id, 0);
      // marks the window forgot as the person typed
      host.later?.();
    } else if (back) {
      if (b.type !== "text") {
        e.preventDefault();
        b.type = "text";
        send({ do: "set_type", block: b.id, type: "text" });
        redraw(mirror, b.id, 0);
      } else if (shift(b, mirror, -1)) {
        e.preventDefault();
      } else if (border(mirror.blocks, i)) {
        // the first line of a column joins nothing outside it; empty, it goes
        e.preventDefault();
        const prev = mirror.blocks[i - 1].id;
        if (b.text || mirror.blocks.length === i + 1) { focusAt(prev, "end"); return; }
        host.cut();
        mirror.blocks.splice(i, 1);
        send({ do: "delete_block", block: b.id });
        settle(mirror);
        redraw(mirror, prev, "end");
      } else if (i > 0 && !CARDS.includes(mirror.blocks[i - 1].type)) {
        e.preventDefault();
        for (const t of over(mirror.blocks, i - 1)) shut.delete(t.id);
        const prev = mirror.blocks[i - 1];
        const at = (prev.text ?? "").length;
        const runs = (x) => x.spans ?? [{ text: x.text ?? "", marks: [] }];
        if (prev.spans || b.spans) prev.spans = [...runs(prev), ...runs(b)];
        prev.text = (prev.text ?? "") + (b.text ?? "");
        mirror.blocks.splice(i, 1);
        send({ do: "merge", block: b.id, into: prev.id });
        redraw(mirror, prev.id, at);
        host.later?.();
      } else if (i > 0 && !b.text) {
        // an empty line under a card goes; the cursor to the page's line, or on
        e.preventDefault();
        mirror.blocks.splice(i, 1);
        send({ do: "delete_block", block: b.id });
        const prev = mirror.blocks[i - 1];
        redraw(mirror, prev.type === "page" ? prev.id : mirror.blocks[i]?.id ?? null, 0);
      }
    } else if (many && e.shiftKey && (e.key === "ArrowUp" ? i > 0 && caretOnFirstLine(text) : e.key === "ArrowDown" && mirror.blocks[near(mirror, i, 1)] && caretOnLastLine(text))) {
      e.preventDefault();
      many.choose([b], b.id, b.id);
      many.extend(mirror.blocks[near(mirror, i, e.key === "ArrowUp" ? -1 : 1)].id);
    } else if (e.key === "ArrowUp" && i > 0 && !card && caretOnFirstLine(text)) {
      e.preventDefault();
      focusAt(mirror.blocks[near(mirror, i, -1)].id, "end");
    } else if (e.key === "ArrowDown" && mirror.blocks[near(mirror, i, 1)] && caretOnLastLine(text)) {
      e.preventDefault();
      focusAt(mirror.blocks[near(mirror, i, 1)].id, 0);
    }
  }

  // Ctrl+Shift with a number: the line as another kind (9: a page, in an empty line)
  const BY_NUMBER = ["text", "h1", "h2", "h3", "todo", "bullet", "number", "toggle", "code"];
  function turnKey(e, b, mirror) {
    const type = BY_NUMBER[Number(e.code.slice(-1))];
    e.preventDefault();
    closeSlash();
    if (type && becomes(b, mirror).length && has({ type })) become(b, mirror, type);
    else if (!type && !b.text && b.type === "text") host.pick?.({ type: "page" }, b, mirror);
  }
  // Ctrl+Enter: what a press on the line's own sign does
  function doLine(e, b, mirror) {
    const row = lineEl(b.id);
    if (b.type === "todo") row.querySelector(".tick input").click();
    else if (folds(b) && !row.querySelector(".fold").hidden) turnFold(b, mirror, !shut.has(b.id));
    else return;
    e.preventDefault();
  }
  // every toggle shut, or, when all are, open
  function foldAll(mirror) {
    const all = mirror.blocks.filter((b) => b.type === "toggle"), close = all.some((b) => !shut.has(b.id));
    for (const b of mirror.blocks) if (close ? b.type === "toggle" : folds(b)) { if (close) shut.add(b.id); else shut.delete(b.id); }
    host.folded?.(shut);
    // (the line with the cursor may be out of sight now)
    const at = document.activeElement?.closest("[data-id]")?.dataset.id, i = mirror.blocks.findIndex((b) => b.id === at);
    const out = i < 0 ? null : over(mirror.blocks, i).findLast((o) => shut.has(o.id));
    redraw(mirror, out?.id ?? (i < 0 ? null : at), out ? "end" : caret(rowOf(at) ?? body));
  }

  function cellKey(e, cell, text, mirror) {
    const where = place(mirror.blocks, cell), chosen = selection(text);
    if (!where || e.isComposing || e.altKey) return;
    const none = !chosen || chosen.start === chosen.end;
    const to = cellStep(where.b.table, where.r, where.c, e.key, e.shiftKey, { first: none && caretOnFirstLine(text), last: none && caretOnLastLine(text),
      start: none && caret(text) === 0, end: none && caret(text) === text.textContent.length });
    if (!to) return;
    e.preventDefault();
    const i = mirror.blocks.indexOf(where.b);
    if (to === "row") host.shaped({ do: "add_row", block: where.b.id }, (t) => t.rows.at(-1).cells[0]);
    else if (to === "before") { if (i > 0) focusAt(mirror.blocks[near(mirror, i, -1)].id, "end"); else host.above?.(); } else if (to === "behind") {
      const next = mirror.blocks[near(mirror, i, 1)] ?? addLine(mirror, mirror.blocks.length);
      focusAt(next.id, 0);
    } else focusAt(to.id, e.key === "ArrowRight" || e.key === "ArrowDown" ? 0 : "end");
  }
  // cells from a spreadsheet: over a table's from this one on, or a table of
  // their own, on this line when it is empty and else under it
  function putCells(b, mirror, words) {
    const where = b.type === "cell" ? place(mirror.blocks, b) : null, { r, c } = where ?? { r: 0, c: 0 };
    if (tooMuch(words, r, c)) { fail("That is more than one table holds: 100 columns, 5000 cells"); return; }
    const last = (t) => t.rows[r + words.length - 1]?.cells[c + words.at(-1).length - 1];
    if (where) { host.shaped({ do: "fill", block: where.b.id, of: b.id, words }, last); return; }
    const on = b.type === "text" && !b.text ? b : addLine(mirror, mirror.blocks.indexOf(b) + 1, b);
    host.shaped({ do: "add_table", block: on.id, words }, last);
  }
  body.addEventListener("paste", (e) => {
    if (!ours(e.target)) return;
    const text = e.target.closest?.(".txt"), at = text && selection(text), into = at ? lineOf(text) : null;
    // an address over chosen words is where they lead
    const to = into && at.start !== at.end && into.type !== "code" && marksHas("link") && /^https?:\/\//i.test(e.clipboardData.getData("text/plain").trim()) && address(e.clipboardData.getData("text/plain"));
    if (to) { e.preventDefault(); putMark(into, at, "link", to); return; }
    if (host.pasted?.(e, into, at, now)) { e.preventDefault(); return; }
    if (into && into.type !== "code" && into.type !== "cell" && at.start === at.end && at.end === (into.text ?? "").length && !/<table\b/i.test(e.clipboardData.getData("text/html")) && !/\t/.test(e.clipboardData.getData("text/plain")) && putLines(e.clipboardData.getData("text/plain"), into)) { e.preventDefault(); return; }
    const cells = into && into.type !== "code" && has({ type: "table" }) && sheet(e.clipboardData.getData("text/plain"), e.clipboardData.getData("text/html"), into.type === "cell");
    if (cells) { e.preventDefault(); putCells(into, now, cells); }
  });
  // an empty line at a place, drawn and sent
  // `by`: the line in whose column it stands
  function addLine(mirror, i, by) {
    const column = by ? columnOf(by, mirror) : null;
    const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" };
    mirror.blocks.splice(i, 0, nb);
    send({ do: "add_block", after: mirror.blocks[i - 1]?.id ?? null, new: nb.id, type: "text" });
    setColumn(nb, column);
    redraw(mirror, null, 0);
    return nb;
  }

  // ---- the slash menu ----

  // (which were used last is the host's to keep)
  const found = (query) => (query ? foundBy(query) : withUsed(foundBy(query), host.used?.() ?? []));
  let menu = null;
  let menuAt = 0;
  let menuState = null;
  function closeSlash() { menu?.remove(); menu = null; menuState = null; }
  function slash(text, b, mirror, query) { offer(text, b, mirror, found(query).filter(has), query); }
  // `query`: what they were found by; another word begins at the first again
  function offer(text, b, mirror, hits, query) {
    if (!hits.length) { closeSlash(); return; }
    menuAt = menuState && menuState.query === query ? Math.min(menuAt, hits.length - 1) : 0;
    menuState = { hits, b, mirror, query };
    menu?.remove();
    menu = el("div", { className: "slash", role: "listbox", ariaLabel: "Commands" },
      ...hits.flatMap((k, i) => [k.group && !query ? el("span", { className: "group", role: "presentation", text: k.group }) : null, el("button", { type: "button", role: "option", ariaSelected: String(i === menuAt),
        onmousedown: (e) => { e.preventDefault(); pick(k); } }, el("span", {}, k.own ? ownImage(k.own) : null, k.own ? " " : null, k.mark?.() ?? null, k.mark ? " " : null, k.label),
        el("kbd", { text: k.keys ?? k.hint ?? "" }), k.icon ? icon(k.icon, 16) : k.sign ? el("i", { className: k.does === "tone" && k.tone ? `${k.key === "color" ? "t" : "bg"}-${k.tone}` : "", dataset: { sign: k.sign }, ariaHidden: "true" }) : null)]).filter(Boolean));
    text.closest(".blk").append(menu);
    // over the line where there is no room under it
    // (in a window what scrolls there cuts it off); where there is not enough on either side, less high
    const line = text.closest(".blk").getBoundingClientRect(), high = menu.offsetHeight;
    let top = 0, bottom = visualViewport?.height ?? innerHeight;
    for (let x = body.parentElement; x; x = x.parentElement) {
      if (getComputedStyle(x).overflowY === "visible") continue;
      const has = x.getBoundingClientRect();
      top = Math.max(top, has.top);
      bottom = Math.min(bottom, has.bottom);
    }
    const under = bottom - line.bottom, above = line.top - top, up = high > under && above > under;
    menu.classList.toggle("over", up);
    if (high > (up ? above : under)) menu.style.maxHeight = `${Math.max(120, (up ? above : under) - 4)}px`;
  }
  function menuKey(e) {
    e.preventDefault();
    const { hits } = menuState;
    if (e.key === "Escape") { closeSlash(); return; }
    if (e.key === "Enter") { pick(hits[menuAt]); return; }
    menuAt = (menuAt + (e.key === "ArrowDown" ? 1 : -1) + hits.length) % hits.length;
    const all = [...menu.querySelectorAll("button")];
    all.forEach((c, i) => { c.ariaSelected = String(i === menuAt); });
    // (its group's name with the first)
    if (menuAt) all[menuAt].scrollIntoView({ block: "nearest" }); else menu.scrollTop = 0;
  }
  // what is done with the line, or the page, once the command's own words are gone
  const ACTS = {
    become: (b, mirror, k) => become(b, mirror, k.type),
    turn: (b, mirror) => offer(rowOf(b.id), b, mirror, TURNS.filter(has).map((k) => ({ ...k, bare: true })), "turn"),
    colour: (b, mirror) => offer(rowOf(b.id), b, mirror, COLOURS.filter(has).map((k) => ({ ...k, bare: true })), "colour"),
    // all its words, or those still to be typed
    tone(b, mirror, { key, tone }) {
      const text = rowOf(b.id), at = caret(text), end = (b.text ?? "").length;
      if (!end) { lastTone = tone ? [key, tone] : lastTone; next = { block: b.id, at: 0, set: { [key]: tone } }; return; }
      putMark(b, { start: 0, end }, key, tone);
      select(text, { start: at, end: at });
    },
    remind(b) {
      const at = caret(rowOf(b.id));
      import("./askdate.js").then((m) => m.askDate(rowOf(b.id), { done: (to) => putLink(b, at, at, say(to), to, "date") })).catch(fail);
    },
    web(b) {
      const at = caret(rowOf(b.id));
      import("./bar.js").then((m) => m.askLink(rowOf(b.id), { done: (to) => {
        putLink(b, at, at, to.replace(/^https?:\/\//, "").replace(/\/$/, ""), to);
      } })).catch(fail);
    },
    copy: (b, mirror) => copyLine(b, mirror),
    up: (b, mirror) => moveBeside(b, mirror, -1),
    down: (b, mirror) => moveBeside(b, mirror, 1),
    delete: (b, mirror) => dropLine(b, mirror),
  };
  function act(k, b, mirror) {
    if (!k.bare) putWords(b, k.part?.from ?? 0, k.part?.to ?? b.text.length, "");
    (ACTS[k.does] ?? host.acts[k.does])(b, mirror, k);
  }
  // a command within a line: what it writes goes where it was typed, what it
  // makes goes below the line
  function command({ part: { from, to }, ...k }, b, mirror) {
    // before the words of a line it is about that line
    if (!from && LINES.some((l) => l.type === k.type) && becomes(b, mirror).length) { putWords(b, from, to, ""); become(b, mirror, k.type); return; }
    if (k.writes) {
      if (k.means && marksHas("date")) { putLink(b, from, to, k.writes(), k.means(), "date"); return; }
      putWords(b, from, to, k.writes());
      if (k.type === "emoji") askEmoji(b, from);
      if (k.type === "link") asksPage(b, mirror, from + 1, "pages");
      return;
    }
    putWords(b, from, to, "");
    const d = depths(mirror.blocks), i = mirror.blocks.indexOf(b), nb = addLine(mirror, behind(d, i), b);
    setDepth(nb, d[i]);
    redraw(mirror, nb.id, 0);
    menuState = { hits: [], b: nb, mirror };
    pick(k);
  }
  function asksPage(b, mirror, at, of) { const asks = host.offers?.(b.text, at, of); if (asks) offer(rowOf(b.id), b, mirror, asks.hits, asks.query); }
  // what "@" offers at the cursor, as it is known now
  function ask() {
    const text = document.activeElement, b = body.contains(text) && lineOf(text);
    if (b) asksPage(b, now, caret(text));
  }
  // words at the cursor of a line; where they begin
  function putHere(b, words) {
    const at = caret(rowOf(b.id));
    putWords(b, at, at, words);
    return at;
  }
  function askEmoji(b, at) {
    pickEmoji({ anchor: rowOf(b.id), used: host.recent, choose: (v) => putEmoji(b, at, at, v), own: host.useOwn ? (e) => putOwn(b, at, at, e) : null }).catch(fail);
  }
  function pick(k) {
    const { b, mirror } = menuState;
    closeSlash();
    menuAt = 0;
    if ((k.type || k.does) && !k.bare && !k.link && !k.person && !k.hosts) host.uses?.(k.label);
    if (k.link || k.person || k.hosts) { host.choose(k, b, mirror); return; } // (`hosts`: another thing only the host can do)
    if (k.does) { act(k, b, mirror); return; }
    if (k.part) { command(k, b, mirror); return; }
    if (k.own) { putOwn(b, k.from, k.to, k.own); return; }
    if (k.emoji) { putEmoji(b, k.from, k.to, k.emoji); return; }
    if (host.pick?.(k, b, mirror)) return;
    sendText(b, "");
    if (k.type === "table") {
      host.shaped({ do: "add_table", block: b.id, rows: 3, cols: 3 }, (t) => t.rows[0]?.cells[0]);
      return;
    }
    if (k.type === "columns") { makeColumns(b, mirror, k.form); return; }
    if (k.writes) {
      const words = k.writes();
      if (k.means && marksHas("date")) { redraw(mirror, b.id, 0); putLink(b, 0, 0, words, k.means(), "date"); return; }
      sendText(b, words);
      redraw(mirror, b.id, words.length);
      // (an "@" asks which page)
      if (k.type === "emoji") askEmoji(b, 0);
      if (k.type === "link") asksPage(b, mirror, 1, "pages");
      return;
    }
    if (k.type === "divider" || k.type === "toc" || k.type === "path") {
      b.type = k.type;
      send({ do: "set_type", block: b.id, type: k.type });
      const nb = { id: `new-${crypto.randomUUID()}`, type: "text", text: "" }, column = columnOf(b, mirror);
      mirror.blocks.splice(mirror.blocks.indexOf(b) + 1, 0, nb);
      send({ do: "add_block", after: b.id, new: nb.id, type: "text" });
      setColumn(nb, column);
      redraw(mirror, nb.id, 0);
      return;
    }
    b.type = k.type;
    send({ do: "set_type", block: b.id, type: k.type });
    if (k.type === "callout") { b.icon = "💡"; send({ do: "set_prop", block: b.id, key: "icon", value: b.icon }); }
    redraw(mirror, b.id, 0);
    host.picked?.(k, b, mirror);
  }

  // drawn with Alt: what is drawn stays, and a copy goes there, as one step
  function copyTo(list, gap, deep, column) {
    const d = depths(now.blocks), lines = list.flatMap((b) => whole(b, now)).filter((b) => b.type !== "page"), fresh = lines.map(() => `new-${crypto.randomUUID()}`);
    let up = 0;
    host.shaped([{ do: "copy_blocks", block: list[0].id, blocks: lines.map((x) => x.id), after: whole(list.at(-1), now).at(-1).id, new: fresh },
      ...lines.flatMap((x, i) => {
        if (list.includes(x)) up = d[now.blocks.indexOf(x)];
        const depth = d[now.blocks.indexOf(x)] - up + deep;
        return [{ do: "move_block", block: fresh[i], after: i ? fresh[i - 1] : now.blocks[gap - 1]?.id ?? null }, { do: "set_prop", block: fresh[i], key: "depth", value: depth }, { do: "set_prop", block: fresh[i], key: "column", value: depth ? null : column ?? null }];
      })], () => ({ id: fresh[0] }));
  }

  // the "+" beside a line: an empty line there, under it or (`above`) over it, with the
  // "/" typed in it
  function addAt(i, above) {
    const mirror = now;
    let b = mirror.blocks[i];
    if (b.type !== "text" || b.text) {
      const d = depths(mirror.blocks), nb = addLine(mirror, above ? i : along(mirror.blocks, i, shut, d), b);
      setDepth(nb, d[i]);
      b = nb;
    }
    sendText(b, "/");
    redraw(mirror, b.id, 1);
    slash(rowOf(b.id), b, mirror, "");
  }

  // ---- drawing ----

  const grip = handle({ body, rows, menu: openMenu, items: (i) => itemsFor(now.blocks[i]), sides: (i, by) => Boolean(sideOf(now.blocks[i], now, by)), add: host.does ? addAt : null,
    takes: (i, on) => Boolean(host.takes?.(now.blocks[on], many?.has(now.blocks[i].id) ? many.tops() : [now.blocks[i]])),
    drop(i, { gap, column, by, into }, copies) {
      const b = now.blocks[i], d = depths(now.blocks), list = many?.has(b.id) ? many.tops() : [b];
      if (into !== undefined) { many?.clear(); host.into(list, now.blocks[into], now); return; }
      const deep = by === undefined && !border(now.blocks, gap, d) ? d[gap] ?? 0 : 0;
      if (copies && host.does && by === undefined && b.type !== "page") { copyTo(list, gap, deep, column); return; }
      if (list.length > 1 && by === undefined) { moveAll(list, now, { gap, depth: deep, column }); return; }
      if (by !== undefined) moveAside(b, now, by);
      // (behind the last line of a column it stands in none)
      else moveTo(b, now, gap, deep, column);
    } });
  // the cursor into a line: at a place, at its "end", or on a selection
  function focusAt(id, where) {
    // (into a table from above: its first cell, from below its last line)
    const all = [...body.querySelectorAll(`[data-id="${CSS.escape(id)}"] .txt`)].filter(ours);
    const t = typeof where === "object" ? rowOf(id) : where === "end" ? all.at(-1) : all[0];
    // one inside what is shut is shown first
    const i = now.blocks.findIndex((b) => b.id === id);
    if (i > 0 && rows()[i]?.hidden) for (const o of over(now.blocks, i)) if (shut.has(o.id)) turnFold(o, now, false);
    if (!t) { lineEl(id)?.querySelector(".pinside, .pititle")?.focus(); return; }
    t.focus();
    if (where && typeof where === "object") { select(t, where); return; }
    const n = where === "end" ? t.textContent.length : Math.min(where, t.textContent.length);
    select(t, { start: n, end: n });
  }
  // the cursor on the line under one that takes no words, such as a file: the
  // next one, or a new one
  function below(b) {
    const i = now.blocks.indexOf(b), next = now.blocks[near(now, i, 1)];
    if (next && rowOf(next.id) && columnOf(next, now) === columnOf(b, now)) { focusAt(next.id, 0); return; }
    const d = depths(now.blocks), nb = addLine(now, behind(d, i), b);
    setDepth(nb, d[i]);
    redraw(now, nb.id, 0);
  }
  // the rows in the page. One that was there stays where it stands and the others go
  // around it: a website shown in the page would load again if it were taken out
  function put(rows) {
    const stay = new Set(rows);
    for (const n of [...body.childNodes]) if (!stay.has(n)) n.remove();
    let at = body.firstChild;
    for (const n of rows) if (n === at) at = at.nextSibling; else body.insertBefore(n, at);
  }
  // the lines, drawn anew; then the cursor in the line `focus`
  function redraw(mirror, focus, at) {
    now = mirror;
    // a field in a row of the host's goes along, with what is typed in it
    const field = host.keep?.();
    put(aside(mirror.blocks, mirror.blocks.map((b, i) => blockEl(b, mirror, i)), Boolean(host.columns)));
    if (field?.isConnected && !focus) field.focus();
    nest(mirror);
    many?.drawn();
    host.drawn?.();
    if (focus) focusAt(focus, at);
    // (last: it goes by the line that has the cursor now)
    grip.drawn();
  }
  // the empty space under the last line: an empty line there, with the cursor
  function atEnd() {
    const last = now.blocks.at(-1);
    if (last && last.type === "text" && !last.text) { focusAt(last.id, 0); return; }
    focusAt(addLine(now, now.blocks.length).id, 0);
  }
  const tail = el("button", { type: "button", className: "tail", ariaLabel: "Add a line", onclick: atEnd }); // the space under the text, to write on in

  const me = {
    marksHas,
    becomes: (b) => becomes(b, now),
    put: putMark,
    pages: (on) => (host.named ? { named: host.named, onpage: (page) => host.linked(on, page, now) } : null),
    talk: (on) => host.acts?.comment && (() => host.acts.comment(on.b, now, on)),
    chosen() {
      const text = document.activeElement?.closest(".txt"), b = text && body.contains(text) && lineOf(text);
      const at = b && !composing && selection(text);
      return at && at.start !== at.end ? { of: me, b, ...at } : null;
    },
  };
  editors.set(body, me);
  bar.ready().catch(fail);

  return { holder: grip.holder, body, tail, redraw, dropLine, line: blockEl, aside, columnOf, setColumn,
    pictureOf: async (file) => { await readEmoji(file); return drawnEmoji.get(file); },
    focusAt, below, whole, atEnd, rowOf, paintText, near, addLine, takeOut, sendText, setDepth, drawContents, putLink, ask, putHere,
    closeMenu: closeSlash, sweep: (e) => many?.sweep(e), shutBar: bar.shut, composing: () => composing,
    // the cursor or the selection, and the line it is in
    cursor() {
      const block = document.activeElement?.closest("[data-id]")?.dataset.id, text = block && ours(document.activeElement) && rowOf(block);
      return text ? { block, ...selection(text) } : undefined;
    } };
}
