// Every part of the kit in every state, for eyes (gallery-shots.mjs takes the
// pictures) and, with ?test, for the check (gallery-test.js). Hover, pressed
// and focus are shown by the kit's own rules, copied onto classes.
//   ?only=menu,popover   some parts; ?test   the behaviour, tested
"use strict";

import { el, icon } from "./kit/dom.js";
import "./kit/button.js";
import "./kit/field.js";
import "./kit/badge.js";
import "./kit/iconbutton.js";
import "./kit/slider.js";
import "./kit/select.js";
import "./kit/search.js";
import "./kit/colour.js";
import "./kit/toolbar.js";
import "./kit/empty.js";
import "./kit/progress.js";
import "./kit/avatar.js";
import "./kit/tile.js";
import "./kit/table.js";
import "./kit/check.js";
import { contextMenu, menu, menuButton } from "./kit/menu.js";
import { popover } from "./kit/popover.js";
import { copyDetails, details, failure, failures, forget, keep, tells } from "./kit/failure.js";
import "./kit/notice.js";
import { toast } from "./kit/toast.js";
import { confirmPopup, popup } from "./kit/popup.js";

const asked = new URLSearchParams(location.search);
const only = asked.get("only")?.split(",");
const view = document.getElementById("view");
const one = (says, thing, cls = "") => el("div", { className: `kg-one ${cls}` }, el("small", { text: says }), thing);
const row = (...all) => el("div", { className: "kg-row" }, all);
const dark = (...all) => el("div", { className: "c-dark" }, row(...all));
const after = [];
// a state only a pointer or a keyboard gives, put on once the part is drawn
const forced = (thing, cls, find = "button") => { after.push(() => (find ? thing.querySelector(find) : thing).classList.add(cls)); return thing; };
// a floating panel, taken out of the air to stand on the page
const still = (make) => { const at = el("span"); after.push(() => { const p = make(at); const n = p.el; p.close(false); n.classList.add("kg-still"); n.style.cssText = ""; at.replaceWith(n); }); return at; };

const picture = (h) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 60 60"><rect width="60" height="60" fill="hsl(${h},35%,55%)"/><circle cx="42" cy="18" r="7" fill="#fff" opacity=".7"/><path d="M0 60 22 30 36 46 46 36 60 52V60Z" fill="hsl(${h},40%,30%)"/></svg>`)}`;
const some = (n, name = "Thing") => Array.from({ length: n }, (_, i) => ({ id: i, name: `${name} ${i + 1}`, size: `${(i * 37) % 900 + 1} KB`, when: `${(i % 28) + 1} Nov` }));
const items = [{ label: "Open", icon: "folder", hint: "Enter" }, { label: "Rename", icon: "read" }, { label: "Copy link", icon: "copy", disabled: true }, "-", { label: "Delete", icon: "trash", danger: true }];
const choices = [{ heading: "Sort by" }, { label: "Name", checked: true }, { label: "Changed", checked: false }, "-", { heading: "Show" }, { label: "Hidden files", checked: true, many: true }];

const parts = {
  tokens: () => ["Type, colour, radius, shadow", el("div", { className: "kg-type" }, ["xl", "lg", "md", "", "sm", "xs"].flatMap((s) => {
    const n = `--t${s ? `-${s}` : ""}`, t = el("span", { text: "Everything is where you left it" });
    t.style.fontSize = `var(${n})`;
    return [el("code", { className: "mono", text: n }), t];
  })), row(...["navy", "navy-2", "navy-deep", "green", "green-dark", "amber", "danger", "ground", "panel", "picked", "line", "edge", "ink", "ink-3", "ink-off"].map((c) => {
    const i = el("i"); i.style.background = `var(--${c})`;
    return el("div", { className: "kg-chip" }, i, c);
  })), row(...["r-sm", "r", "r-md", "r-lg", "r-xl"].map((r) => { const i = el("i"); i.style.borderRadius = `var(--${r})`; return el("div", { className: "kg-chip" }, i, r); }),
    ...["shadow-card", "shadow-pop"].map((s) => { const i = el("i"); i.style.boxShadow = `var(--${s})`; return el("div", { className: "kg-chip" }, i, s); }))],

  button: () => {
    const b = (p = {}) => el("c-button", { label: "Save", size: "small", ...p });
    const all = (v) => row(one(v, b({ variant: v })), one("hover", forced(b({ variant: v }), "is-hover")), one("pressed", forced(b({ variant: v }), "is-active")), one("focus", forced(b({ variant: v }), "is-focus")),
      one("busy", b({ variant: v, busy: true })), one("disabled", b({ variant: v, disabled: true })), one("with an icon", b({ variant: v, icon: "upload" })));
    return ["c-button", all("primary"), all("secondary"), all("quiet"), all("danger"), row(one("usual", b({ size: "" })), one("small", b()), one("tiny", b({ size: "tiny" }))),
      dark(b(), b({ variant: "secondary" }), b({ variant: "quiet" }), b({ variant: "danger" }))];
  },

  iconbutton: () => {
    const b = (p = {}) => el("c-iconbutton", { icon: "label", label: "Label", ...p });
    const all = (v) => row(one(v || "plain", b({ variant: v })), one("hover", forced(b({ variant: v }), "is-hover")), one("pressed", forced(b({ variant: v }), "is-active")), one("focus", forced(b({ variant: v }), "is-focus")),
      one("selected", b({ variant: v, pressed: true })), one("disabled", b({ variant: v, disabled: true })), one("busy", b({ variant: v, busy: true })), one("count", b({ variant: v, icon: "bell", count: 7 })));
    return ["c-iconbutton", all(""), all("edge"), all("primary"), row(one("small", b({ size: "small" })), one("usual", b()), one("large", b({ size: "large" }))), dark(b(), forced(b(), "is-hover"), b({ pressed: true }), b({ variant: "edge" }), b({ disabled: true }), b({ busy: true }), forced(b(), "is-focus"))];
  },

  menu: () => {
    const live = menuButton(el("c-button", { label: "More", variant: "secondary", size: "small" }), items);
    const place = el("div", { className: "kg-scroll kg-w260", tabIndex: 0, text: "Right click or long press here" });
    place.style.cssText = "height:120px;padding:16px";
    contextMenu(place, () => items);
    const hovered = still((at) => menu(at, items, { label: "Things" }));
    after.push(() => document.querySelectorAll(".kg-still.c-menu button")[1]?.classList.add("is-hover"));
    return ["menu, menuButton, contextMenu", row(one("open, the second hovered", hovered), one("choices", still((at) => menu(at, choices))), one("press it", live), one("context menu", place)),
      dark(still((at) => menu(at, items)))];
  },

  popover: () => {
    const b = el("c-button", { label: "Adjust", variant: "secondary", size: "small" });
    const body = () => [el("c-slider", { label: "Light", min: -100, from: 0, value: 20 }), el("c-slider", { label: "Contrast", min: -100, from: 0, value: -35 })];
    b.addEventListener("click", () => popover(b, { label: "Adjust", body: body() }));
    return ["popover", row(one("open", still((at) => popover(at, { label: "Adjust", body: body() })), "kg-w260"), one("press it", b))];
  },

  dialog: () => {
    const b = el("c-button", { label: "New computer", variant: "secondary", size: "small", onclick: () => popup({ title: "New computer", body: el("c-field", { label: "Name" }), foot: el("c-button", { label: "Create", size: "small" }) }) });
    const d = el("c-button", { label: "Delete", variant: "danger", size: "small", onclick: () => confirmPopup({ title: "Delete it?", text: "It cannot be taken back.", yes: "Delete", onyes: async () => {} }) });
    const shown = (cls, title, body, foot) => el("section", { className: `c-popup ${cls}` }, el("header", { className: "c-popup-head" }, el("h2", { text: title }), el("button", { type: "button", className: "c-popup-x", ariaLabel: "Close" }, icon("x", 16))),
      el("div", { className: "c-popup-body" }, body), el("footer", { className: "c-popup-foot" }, foot));
    const btn = (cls, text) => el("button", { type: "button", className: `c-btn ${cls}`, text });
    return ["popup, confirmPopup (the dialog)", row(one("popup", shown("", "New computer", el("c-field", { label: "Name", placeholder: "build" }), [btn("quiet", "Cancel"), btn("primary", "Create")]), "kg-w420"),
      one("confirmPopup", shown("small", "Delete it?", el("p", { className: "c-popup-text", text: "It cannot be taken back." }), [btn("quiet", "Cancel"), btn("danger", "Delete")]), "kg-w420")), row(one("press them", row(b, d)))];
  },

  toolbar: () => {
    const tools = () => el("c-toolbar", { label: "Text", items: [el("c-select", { label: "Style", bare: true, size: "small", options: [{ value: "Text" }, { value: "Heading" }] }), null,
      el("c-iconbutton", { icon: "read", label: "Draw", pressed: true }), el("c-iconbutton", { icon: "code", label: "Code", pressed: false }), el("c-iconbutton", { icon: "label", label: "Label" }), null,
      el("c-colourbutton", { label: "Colour", value: "#1D5C42" }), "fill", el("c-iconbutton", { icon: "more", label: "More" }), el("c-button", { label: "Done", size: "tiny" })] });
    return ["c-toolbar", el("c-card", {}, tools()), row(one("too narrow: it scrolls", el("c-card", {}, tools()), "kg-w260")), el("div", { className: "c-dark" }, tools())];
  },

  slider: () => {
    const s = (p) => el("c-slider", { label: "Light", value: 40, ...p });
    return ["c-slider", row(one("usual", s(), "kg-w200"), one("from the middle", s({ min: -100, value: -30, from: 0 }), "kg-w200"), one("its own words", s({ label: "Size", format: (v) => `${v} px` }), "kg-w200"),
      one("focus", forced(s(), "is-focus", "input"), "kg-w200"), one("disabled", s({ disabled: true }), "kg-w200"), one("bare", s({ bare: true }), "kg-w200")), dark(one("dark", s(), "kg-w200"), one("dark, bare", s({ bare: true }), "kg-w200"))];
  },

  colour: () => {
    const c = (p) => el("c-colour", { value: "#1D5C42", recent: ["#1D5C42", "#E0A21B", "#16304F"], saved: ["#B3401F", "#1D4470"], ...p });
    return ["c-colour, c-colourbutton", row(one("HEX", c()), one("with alpha", c({ alpha: true, value: "#E0A21B99", saved: undefined })), one("nothing kept yet", c({ recent: [], saved: [] })),
      one("a swatch, press it", el("c-colourbutton", { value: "#E0A21B", saved: [] })), one("focus", forced(el("c-colourbutton", { value: "#1D4470" }), "is-focus")), one("disabled", el("c-colourbutton", { value: "#1D4470", disabled: true }))), dark(c({ alpha: true }))];
  },

  field: () => {
    const f = (p) => el("c-field", { label: "Name", ...p });
    return ["c-field", row(one("empty", f({ placeholder: "build" }), "kg-w260"), one("typed", f({ value: "build" }), "kg-w260"), one("wrong", f({ value: "bu!ld", error: "Letters and numbers only" }), "kg-w260"),
      one("disabled", f({ value: "build", disabled: true }), "kg-w260"), one("code", f({ value: "9f2c-11ab", mono: true }), "kg-w260"), one("lines", f({ label: "Message", lines: 3, value: "Two lines\nof text" }), "kg-w260")), dark(one("dark", f({ value: "build" }), "kg-w260"))];
  },

  check: () => {
    const c = (p) => el("c-check", { label: "Show hidden files", ...p });
    return ["c-check", row(one("off", c()), one("on", c({ checked: true })), one("some of them", c({ some: true })), one("focus", forced(c(), "is-focus", "input")), one("disabled", c({ checked: true, disabled: true })), one("one of several", el("div", {}, c({ group: "g", label: "Merge", value: "m", checked: true }), c({ group: "g", label: "Squash", value: "s" }))),
      one("with a line", c({ checked: true, line: "Names that start with a dot" }))), dark(c(), c({ checked: true }))];
  },

  search: () => {
    const s = (p) => el("c-search", { label: "Search files", ...p });
    return ["c-search", row(one("empty", s()), one("typed", s({ value: "invoice" })), one("focus", s(), "is-within"), one("small", s({ size: "small" })), one("disabled", s({ disabled: true }))), dark(s(), s({ value: "invoice" }))];
  },

  select: () => {
    const options = [{ value: "a", label: "Everyone in the family" }, { value: "b", label: "Only me" }];
    const s = (p) => el("c-select", { label: "Who can see it", options, ...p });
    return ["c-select", row(one("usual", s(), "kg-w260"), one("hover", forced(s(), "is-hover", "select"), "kg-w260"), one("focus", forced(s(), "is-focus", "select"), "kg-w260"), one("disabled", s({ disabled: true }), "kg-w260"),
      one("bare, small", s({ bare: true, size: "small", options: [{ title: "Mine", options }, { title: "Shared", options: [{ value: "c", label: "Family" }] }] }))), dark(one("dark", s(), "kg-w260"))];
  },

  table: () => {
    const all = some(100000, "File");
    const columns = [{ key: "name", label: "Name", sort: true, cell: (f) => f.name }, { key: "when", label: "Changed", width: "120px", wide: true, sort: true }, { key: "size", label: "Size", width: "90px", align: "end" }];
    const picked = new Set([all[1]]);
    const t = el("c-table", { label: "Files", columns, items: all, sort: { key: "name" }, picks: true, chosen: (f) => picked.has(f) });
    t.addEventListener("pick", (e) => { picked.clear(); picked.add(e.detail); t.rechoose(); });
    t.addEventListener("sort", (e) => { t.items = [...t.items].reverse(); t.sort = e.detail; });
    return ["c-table (100,000 rows, the second chosen)", el("div", { className: "kg-scroll" }, t)];
  },

  list: () => {
    const groups = ["November 2026", "October 2026", "September 2026"].map((title, g) => ({ title, items: some([23, 5000, 40000][g]).map((x) => ({ ...x, h: (x.id * 47 + g * 90) % 360 })) }));
    return ["c-list (lines, and a grid in groups)", row(one("10,000 lines", el("div", { className: "kg-scroll" }, el("c-list", { label: "Things", row: 40, items: some(10000), draw: (x) => el("button", { type: "button", className: "kg-line", text: x.name }) })), "kg-w260"),
      one("45,023 tiles", el("div", { className: "kg-scroll" }, el("c-list", { label: "Photos", min: 110, gap: 6, ratio: 1, row: 0, groups, draw: (x) => el("c-tile", { src: picture(x.h) }) })), "kg-w420"))];
  },

  tile: () => {
    const t = (p) => el("c-tile", { title: "Sintel", line: "2010", src: picture(200), ratio: "2 / 3", ...p });
    return ["c-tile, c-card", row(...[["usual", t()], ["hover", forced(t(), "is-hover")], ["focus", forced(t(), "is-focus")], ["selected", t({ selected: true })], ["no picture", t({ src: undefined, icon: "film" })], ["badge", t({ badge: { text: "New", tone: "amber" } })], ["disabled", t({ disabled: true })]]
      .map(([n, x]) => { const o = one(n, x); o.style.width = "120px"; return o; })), row(one("c-card", (() => { const c = el("c-card", { textContent: "A white card" }); c.style.padding = "20px"; return c; })()))];
  },

  empty: () => ["c-empty", row(one("a screen", el("c-empty", { icon: "folder", title: "No files yet", line: "What you save here is on every device.", action: el("c-button", { label: "Add files", size: "small", icon: "upload" }) }), "kg-w420"), one("quiet, in a list", el("c-empty", { quiet: true, title: "Nothing found" }), "kg-w260"))],

  progress: () => ["c-progress", row(one("some", el("c-progress", { label: "Uploading", value: 0.42 }), "kg-w260"), one("its own words", el("c-progress", { label: "Importing", value: 0.25, text: "3 of 12" }), "kg-w260"), one("not known", el("c-progress", { label: "Looking" }), "kg-w260"),
    one("stopped", el("c-progress", { label: "Uploading", value: 0.6, text: "Stopped", tone: "warn" }), "kg-w260"), one("bare", el("c-progress", { label: "Playing", value: 0.7, bare: true }), "kg-w260")), dark(one("dark", el("c-progress", { label: "Uploading", value: 0.42 }), "kg-w260"))],

  avatar: () => ["c-avatar", row(...[24, 32, 40, 64].map((size) => one(String(size), el("c-avatar", { name: "Ada", size }))), ...["navy", "amber", "teal", "plum"].map((colour) => one(colour, el("c-avatar", { name: "Family", colour, square: true, size: 40 }))), one("a picture", el("c-avatar", { name: "Ada", size: 40, src: picture(20) })))],

  failure: () => {
    tells(() => ({ version: "0.14.0", commit: "7970045", system: "Linux x86_64", screen: "computers" }));
    const f = (p = {}) => failure({ text: "Could not start Ada's laptop: its box did not answer", plain: "Could not start a computer: its box did not answer", code: "box_away", id: "k3f9a2", where: "core/compute/box/src/start.rs:212",
      causes: ["no answer in 15 s (core/transport/src/dial.rs:88)", "the relay closed the connection (core/transport/src/relay.rs:140)"], log: ["22:07:41 compute: start asked k3f9a2", "22:07:56 compute: no answer k3f9a2"], stack: ["change screens/computers/computers.js:102:17"], ...p },
    { action: { name: "computers", fields: ["do", "id"] }, at: new Date("2026-12-24T22:07:56Z"), stack: ["change screens/computers/computers.js:102:17"] });
    const done = copyDetails(f());
    done.classList.add("done"); done.firstChild.replaceWith(icon("check"));
    forget();
    for (const text of ["Could not save the picture", "Could not reach the box", "Could not start Ada's laptop: its box did not answer"]) keep(f({ text, id: { "Could not reach the box": "p07xq1", "Could not save the picture": "w8c2td" }[text] ?? "k3f9a2" }));
    keep(f());
    const text = el("pre", { className: "mono", text: details(f()) });
    text.style.cssText = "margin:0;padding:12px 14px;border-radius:8px;background:var(--panel);font-size:12px;white-space:pre-wrap;overflow-wrap:anywhere";
    return ["What went wrong: one way everywhere", row(one("a notice", el("c-notice", { failure: f() }), "kg-w420"), one("a field", el("c-field", { label: "Name", value: "build", error: "That name is taken" }), "kg-w260"),
      one("the button", copyDetails(f())), one("hover", forced(copyDetails(f()), "is-hover", null)), one("focus", forced(copyDetails(f()), "is-focus", null)), one("copied", done)),
    row(one("a page that failed", el("c-empty", { failure: f(), action: el("c-button", { label: "Try again", variant: "secondary", size: "small" }) }), "kg-w420"),
      one("the last 20, from the person menu", el("section", { className: "c-popup" }, el("header", { className: "c-popup-head" }, el("h2", { text: "Recent errors" }), el("button", { type: "button", className: "c-popup-x", ariaLabel: "Close" }, icon("x", 16))), el("div", { className: "c-popup-body" }, failures())), "kg-w420")),
    row(one("what is copied", text, "kg-full")), dark(el("c-empty", { failure: f() }))];
  },

  toast: () => {
    const b = (label, f) => el("c-button", { label, variant: "secondary", size: "small", onclick: f });
    const shown = el("span");
    after.push(() => {
      toast("Saved"); toast("Moved to Trash", { undo: () => {} }); toast("Could not reach the box. It is tried again by itself.", { tone: "error" });
      const t = document.querySelector(".c-toasts");
      t.classList.add("kg-still");
      for (const x of t.children) x.style.animation = "none";
      shown.replaceWith(t.cloneNode(true));
      t.remove();
    });
    return ["toast", shown, row(b("Say it", () => toast("Saved")), b("With undo", () => toast("Moved to Trash", { undo: () => toast("Put back") })), b("An error", () => toast("Could not save", { tone: "error" })))];
  },

  tip: () => ["tooltip", row(one("shown to a resting mouse, or the keyboard", el("span", { className: "c-tip kg-still", text: "Rotate left" })), one("rest on it", el("c-iconbutton", { icon: "reply", label: "Rotate left" })))],
};

// the kit's rules for a pointer and a keyboard, on classes that hold still
function states() {
  // each copy right behind its rule, or it would win where the rule does not
  const walk = (sheet) => {
    for (let i = sheet.cssRules.length - 1; i >= 0; i--) {
      const r = sheet.cssRules[i];
      if (!r.selectorText || !/:(hover|active|focus-visible|focus)\b/u.test(r.selectorText)) continue;
      const css = r.cssText;
      sheet.insertRule(r.selectorText.replace(/:hover/gu, ".is-hover").replace(/:active/gu, ".is-active").replace(/:focus-visible|:focus\b(?!-)/gu, ".is-focus") + css.slice(css.indexOf("{")), i + 1);
    }
  };
  walk(document.styleSheets[0]);
  for (const s of document.adoptedStyleSheets) walk(s);
  const s = new CSSStyleSheet();
  s.replaceSync(`.is-within c-search .box { border-color: var(--focus); outline: 1px solid var(--focus); }`);
  document.adoptedStyleSheets = [...document.adoptedStyleSheets, s];
}

// gallery-test.sh reads this in its server's log
const done = (says) => fetch(`gallery.css?done=${encodeURIComponent(says)}`).catch(() => {});

if (asked.has("test")) done(await (await import("./gallery-test.js")).run(view));
else {
  view.append(el("h1", { text: "The UI kit" }));
  for (const [name, make] of Object.entries(parts)) {
    if (only && !only.includes(name)) continue;
    const [title, ...body] = make();
    view.append(el("section", { className: "kg-part", id: `part-${name}` }, el("h2", { text: title }), ...body));
  }
  for (const f of after) f();
  states();
  await document.fonts.ready;
  document.body.dataset.drawn = "yes";
  done("drawn");
}
