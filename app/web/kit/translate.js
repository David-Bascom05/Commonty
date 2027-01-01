// The one Translate, the same in every app (docs/design/translator-app.md,
// Translating in every app). A screen hands over `invoke` once:
//
//   const t = translating(invoke);
//   t.item(() => node)          a menu's item, or null where this device can't
//   t.node(node, { text })      `node` gives its place to its translation; again: the original
//   t.lines([..], { draw, onclose })   a list of lines, one translation each: a picture's text
//
// The original is never touched: the translation is a picture of it in its
// place, with nothing in it that saves. Only what is selected is translated,
// where something in it is. The words live in the page and the app's memory,
// and go when it is closed
"use strict";

import { el, icon } from "./dom.js";
import "./button.js";
import "./meter.js";
import { paragraphs } from "./paragraphs.js";
import { adopt } from "./style.js";

adopt("translate", `
.c-tr-off { display: none !important; }
.c-tr { display: block; }
.c-tr-bar { display: flex; flex-wrap: wrap; align-items: center; gap: 6px 10px; margin: 0 0 14px; padding: 8px 12px; border-radius: var(--r); background: var(--panel); color: var(--ink-2, var(--ink)); font: var(--t-sm)/1.4 var(--sans); }
.c-tr-bar > .icon { flex: none; width: 18px; height: 18px; color: var(--ink-3); }
.c-tr-bar .to { display: inline-flex; align-items: center; gap: 6px; }
.c-tr-bar .said { flex: 1 1 200px; min-width: 0; }
.c-tr-bar .said c-meter { display: block; margin-top: 6px; }
.c-tr-bar > c-button:last-child { margin-left: auto; }
.c-tr-bar .bad { color: var(--danger-ink); }
.c-tr-text { white-space: pre-wrap; overflow-wrap: anywhere; }
.c-tr-shown button { pointer-events: none; }
.c-tr-shown c-iconbutton { display: none !important; }
`);

const EVERY = 150; // how often it is asked how far it is
const gb = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${Math.round(n / 1e6)} MB`);

const ask = (invoke, action) => invoke("translation", { action });
// what this device can, once it was asked
let able = null, asking = null;
const can = async (invoke) => { able ??= await (asking ??= ask(invoke, { do: "able" }).finally(() => { asking = null; })); return able.can; };

// --- a page's words ---------------------------------------------------------

const SKIP = "pre, code, c-code, script, style, svg, math, button:not(.link), input, textarea, select, iframe, canvas, .icon, .c-tr-bar, [translate=no]";
const inline = (n) => n.nodeType === Node.TEXT_NODE || (n.nodeType === Node.ELEMENT_NODE && (n.tagName === "BR" || (getComputedStyle(n).display.startsWith("inline") && ![...n.children].some((c) => !inline(c)))));
const letters = /\p{L}/u;

// the stretches of words in `from`, each with the nodes of `to` (its copy)
// they stand in: as a person reads them, a paragraph or a cell at a time
function runs(from, to, picked, out = []) {
  let now = null;
  const end = () => {
    if (!now) return;
    const kept = getComputedStyle(from).whiteSpace.startsWith("pre");
    const text = now.from.map((n) => (n.tagName === "BR" ? "\n" : kept ? n.textContent : n.textContent.replace(/\s+/g, " "))).join("");
    // one part alone is gone into, so a bold title stays bold
    const one = now.from.filter((n) => n.nodeType === Node.ELEMENT_NODE || n.textContent.trim());
    if (one.length === 1 && one[0].nodeType === Node.ELEMENT_NODE && one[0].tagName !== "BR" && one[0].childNodes.length) {
      const at = now.from.indexOf(one[0]);
      if (!one[0].matches(SKIP)) runs(now.from[at], now.to[at], picked, out);
    } else if (letters.test(text) && (!picked || now.from.some((n) => picked.containsNode(n, true)))) {
      const words = paragraphs(text), lead = /^\s*/.exec(words[0])[0];
      out.push({ nodes: now.to, lead, words });
    }
    now = null;
  };
  const theirs = [...to.childNodes];
  [...from.childNodes].forEach((n, i) => {
    if (n.nodeType === Node.ELEMENT_NODE && (n.matches(SKIP) || (!inline(n) && getComputedStyle(n).display === "none"))) { end(); return; }
    if (n.nodeType !== Node.TEXT_NODE && n.nodeType !== Node.ELEMENT_NODE) return;
    if (inline(n)) { now ??= { from: [], to: [] }; now.from.push(n); now.to.push(theirs[i]); return; }
    end();
    runs(n, theirs[i], picked, out);
  });
  end();
  return out;
}

// a picture of `node`: it looks the same, does nothing and saves nothing
function copied(node) {
  const copy = node.cloneNode(true);
  for (const e of [copy, ...copy.querySelectorAll("*")]) {
    // a part of ours has its insides already: it is not to build them again
    if (e.tagName.includes("-")) e.built = true;
    for (const a of ["id", "contenteditable", "tabindex", "autofocus", "name"]) e.removeAttribute(a);
  }
  return copy;
}

// --- one translation --------------------------------------------------------

// the bar and the asking. `lines`: what goes in; `draw(out)`: as far as it is
// made, a translation for each line, "" where there is none yet
function session(invoke, lines, { draw, onclose }) {
  let id = null, out = [], timer = 0, over = false, to = "", from = "", drawn = "", metered = false;
  const bar = el("div", { className: "c-tr-bar", role: "group", ariaLabel: "Translation" });
  const button = (label, onclick, props = {}) => el("c-button", { label, onclick, size: "small", variant: "quiet", ...props });
  const close = () => {
    if (over) return;
    over = true;
    clearTimeout(timer);
    if (id !== null) ask(invoke, { do: "stop", id }).catch(() => {});
    bar.remove();
    onclose?.();
  };
  const original = () => button("Show original", close);
  const pick = (label, value, change, unknown) => el("c-select", { bare: true, size: "small", label, value, onchange: (e) => { if (e.detail) change(e.detail); },
    options: [...(value ? [] : [{ value: "", label: unknown }]), ...able.tongues.map(([code, name]) => ({ value: code, label: name }))] });
  // drawn only when what it says changed: an open list stays open
  const say = (key, ...parts) => { if (key === drawn) return; drawn = key; bar.replaceChildren(icon("translate"), ...parts.filter(Boolean)); };
  const cancel = () => { ask(invoke, { do: "cancel", id }).catch(() => {}); id = null; close(); };

  function show(s) {
    if (s.error) {
      say(`bad ${s.error}`, el("span", { className: "said bad", role: "alert", text: s.error }), button("Try again", begin, { variant: "secondary" }), original());
      return;
    }
    if (s.files) {
      // the files come at the first press, for every app
      const percent = Math.floor((100 * s.files.here) / s.files.size), waits = s.files.waits;
      metered = s.files.metered;
      say(`files ${percent} ${waits} ${metered}`, el("span", { className: "said", role: "status" }, waits ?? `Downloading once, ${gb(s.files.size)}`,
        el("c-meter", { percent, text: `${gb(s.files.here)} of ${gb(s.files.size)}` })),
      metered ? button("Use mobile data", () => ask(invoke, { do: "mobile" }).catch(() => {}), { variant: "secondary" }) : null, button("Cancel", cancel));
      return;
    }
    say(`${s.from} ${s.to} ${s.working} ${s.same}`, pick("From", from || s.from || "", (v) => { from = v; begin(); }, "Language"),
      el("span", { className: "to" }, el("span", { text: "to" }), pick("To", s.to, (v) => { to = v; begin(); })),
      s.same && !s.working ? el("span", { text: "Already in this language." }) : null,
      s.working ? el("span", { className: "c-spin", role: "status", ariaLabel: "Translating" }) : null, original());
  }

  async function look() {
    if (over || id === null) return;
    const mine = id;
    try {
      const s = await ask(invoke, { do: "more", id: mine, at: Math.max(0, out.findLastIndex(Boolean)) });
      if (over || id !== mine) return;
      took(s);
    } catch (e) { if (!over && id === mine) show({ error: String(e?.message ?? e) }); }
  }
  function took(s) {
    (s.lines ?? []).forEach((l, i) => { out[s.at + i] = l; });
    show(s);
    if (!s.files) draw(out);
    if (s.working) timer = setTimeout(look, EVERY); else if (!s.error) draw(out, true);
  }
  async function begin() {
    clearTimeout(timer);
    if (id !== null) ask(invoke, { do: "stop", id }).catch(() => {});
    id = null; out = lines.map(() => ""); drawn = "";
    say("begins", el("span", { className: "c-spin", role: "status", ariaLabel: "Translating" }), original());
    try {
      await can(invoke);
      const s = await ask(invoke, { do: "ask", lines, ...(to ? { to } : {}), ...(from ? { from } : {}) });
      if (over) { ask(invoke, { do: "stop", id: s.id }).catch(() => {}); return; }
      id = s.id;
      took(s);
    } catch (e) { if (!over) show({ error: String(e?.message ?? e) }); }
  }
  return { bar, close, begin };
}

/** Translate for one screen: see the top of this file */
export function translating(invoke) {
  const shown = new WeakMap();
  const t = {
    /** Whether this device translates; asked before a menu is drawn */
    async ready() {
      try { return await can(invoke); } catch { return false; }
    },
    get can() { return Boolean(able?.can); },
    /** the languages it writes, [[code, name]], once asked */
    get tongues() { return able?.tongues ?? []; },
    /** A menu's item for what `of()` gives, or null: `[t.item(..)].filter(Boolean)` */
    item(of, options = {}) {
      const node = of();
      if (!t.can || !node) return null;
      const on = shown.has(node);
      return { label: on ? "Show original" : "Translate", icon: "translate", onpick: () => t.node(of(), options) };
    },
    /** `node` and its translation change places; `text`: its words, where they can't be read from it (a frame); `onclose`: the original is back */
    node(node, { text, onclose } = {}) {
      const was = shown.get(node);
      if (was) { was.close(); return null; }
      const chosen = getSelection(), picked = chosen && !chosen.isCollapsed && node.contains(chosen.anchorNode) ? chosen : null;
      let copy, parts;
      if (text === undefined) {
        copy = copied(node);
        parts = runs(node, copy, picked);
      } else {
        copy = el("div", { className: "c-tr-text", text });
        parts = [{ nodes: [copy.firstChild ?? copy.appendChild(document.createTextNode(""))], lead: "", words: paragraphs(text) }];
      }
      copy.classList.add("c-tr-shown");
      const lines = parts.flatMap((p) => p.words.map((w) => w.trim()));
      const draw = (out) => {
        let at = 0;
        for (const p of parts) {
          const now = out.slice(at, at += p.words.length);
          if (!now.some(Boolean)) continue;
          const [first, ...rest] = p.nodes.filter((n) => n.nodeType === Node.TEXT_NODE || !n.querySelector?.("img")), words = p.lead + now.join("\n").trimEnd();
          if (first.nodeType === Node.TEXT_NODE) { if (first.data !== words) first.data = words; } else { const own = document.createTextNode(words); first.replaceWith(own); p.nodes[p.nodes.indexOf(first)] = own; }
          for (const n of rest) n.remove();
          p.nodes = [p.nodes.find((n) => n.nodeType === Node.TEXT_NODE && n.data === words) ?? first];
        }
      };
      const s = session(invoke, lines, { draw, onclose: () => { watch.disconnect(); shown.delete(node); view.remove(); node.classList.remove("c-tr-off"); onclose?.(); } });
      const view = el("div", { className: "c-tr" }, s.bar, copy);
      // the screen drew something else meanwhile: nobody reads it any more
      const watch = new MutationObserver(() => { if (!view.isConnected) s.close(); });
      shown.set(node, s);
      node.before(view);
      node.classList.add("c-tr-off");
      watch.observe(document.body, { childList: true, subtree: true });
      s.begin();
      return s;
    },
    /** `lines` translated, each in its place of the list `draw` is given as it is made. Put `bar` on the page */
    lines(lines, { draw, onclose } = {}) {
      const s = session(invoke, lines, { draw, onclose });
      s.begin();
      return { bar: s.bar, close: s.close };
    },
  };
  return t;
}
