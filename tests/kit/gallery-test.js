// The parts' behaviour in a real browser (gallery.js, ?test): keys, focus,
// what is said to a screen reader, what fires, and how much a long list
// draws. Writes a line per test, then "all passed" or "FAILED"
"use strict";

import { el } from "./kit/dom.js";
import { adopt, rules } from "./kit/style.js";
import { contextMenu, menuButton } from "./kit/menu.js";
import { details, failure, forget, keep, places, recent } from "./kit/failure.js";
import "./kit/notice.js";
import { popover } from "./kit/popover.js";
import { confirmPopup, popup } from "./kit/popup.js";
import { toast } from "./kit/toast.js";

const $ = (q, at = document) => at.querySelector(q);
const all = (q, at = document) => [...at.querySelectorAll(q)];
const is = (got, want, why) => { if (got !== want) throw new Error(`${why}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`); };
const ok = (x, why) => { if (!x) throw new Error(why); };
const key = (k, more = {}, at = document.activeElement) => at.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more }));
const press = (at) => at.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true, pointerId: 1 }));
const frame = () => new Promise((f) => { requestAnimationFrame(() => requestAnimationFrame(f)); });
const heard = (at, ...kinds) => { const got = []; for (const k of kinds) at.addEventListener(k, (e) => got.push([k, e.detail])); return got; };
const at = () => document.activeElement;

const tests = {
  "a menu: keys, letters, the disabled left out, focus given back"(home) {
    const did = [];
    const b = menuButton(el("c-button", { label: "More" }), () => ["Open", "Rename", "Copy", "Remove"].map((label) => ({ label, disabled: label === "Copy", onpick: () => did.push(label) })));
    home.append(b);
    is(b.button.ariaHasPopup, "menu", "said to open a menu"); is(b.button.ariaExpanded, "false", "shut");
    b.focus(); b.button.click();
    is(b.button.ariaExpanded, "true", "open"); is(at().textContent, "Open", "the first has the focus");
    key("ArrowDown"); key("ArrowDown"); is(at().textContent, "Remove", "over the disabled one");
    key("ArrowDown"); is(at().textContent, "Open", "round"); key("End"); is(at().textContent, "Remove", "End");
    key("r"); is(at().textContent, "Rename", "a letter"); key("Escape");
    ok(!$(".c-menu"), "Esc shuts it"); is(at(), b.button, "focus back"); is(b.button.ariaExpanded, "false", "said shut");
    key("ArrowDown"); at().click(); is(did.join(), "Open", "picked"); ok(!$(".c-menu"), "shut once picked");
    b.button.click(); press(document.body); ok(!$(".c-menu"), "a press elsewhere shuts it");
    b.button.click(); press(b.button); b.button.click(); ok(!$(".c-menu"), "its button shuts it");
    b.button.click(); key("Tab"); ok(!$(".c-menu"), "Tab shuts it");
  },
  "a context menu stays in the window"(home) {
    const d = el("div", { text: "x", tabIndex: 0 }); home.append(d);
    contextMenu(d, (e) => (e.shiftKey ? null : [{ label: "A" }, { label: "B" }]));
    const right = (o) => d.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, button: 2, ...o }));
    right({ clientX: innerWidth - 2, clientY: innerHeight - 2 });
    const r = $(".c-menu").getBoundingClientRect();
    ok(r.right <= innerWidth && r.bottom <= innerHeight && r.left >= 0 && r.top >= 0, `in the window: ${JSON.stringify(r)}`);
    key("Escape"); ok(right({ shiftKey: true }), "none: the browser's own"); ok(!$(".c-menu"), "none shown");
  },
  "Esc shuts what is on top: the menu, the popover, then the popup"(home) {
    const opener = el("button", { type: "button", text: "o" }); home.append(opener); opener.focus();
    const inner = el("c-button", { label: "Adjust" }); popup({ title: "P", body: inner });
    inner.focus();
    const m = menuButton(el("c-button", { label: "More" }), [{ label: "A" }]);
    popover(inner, { label: "Adjust", body: m }); m.button.click();
    press($(".c-menu button")); ok($(".c-popover"), "a press in the menu keeps the popover");
    const box = $(".c-popover").getBoundingClientRect(), by = inner.getBoundingClientRect();
    ok(Math.abs(box.top - by.bottom) < 8 || Math.abs(box.bottom - by.top) < 8, "beside its anchor in a blurred popup");
    key("Escape"); ok(!$(".c-menu") && $(".c-popover") && $(".c-veil"), "the menu alone");
    key("Escape"); ok(!$(".c-popover") && $(".c-veil"), "the popover alone");
    key("Escape"); ok(!$(".c-veil"), "the popup"); is(at(), opener, "focus back where it began");
  },
  "a popup keeps Tab in"() {
    const p = confirmPopup({ title: "Delete?", text: "t", yes: "Delete", onyes: async () => {} });
    is(at().textContent, "Delete", "the answer has the focus"); key("Tab"); is(at().ariaLabel, "Close", "round to the first");
    key("Tab", { shiftKey: true }); is(at().textContent, "Delete", "and back"); p.close();
  },
  "an icon button: its name, its states, its focus kept"(home) {
    const b = el("c-iconbutton", { icon: "read", label: "Draw", pressed: false }); home.append(b); b.focus();
    is(b.button.ariaLabel, "Draw", "named"); is(b.button.ariaPressed, "false", "not down"); b.pressed = true; is(b.button.ariaPressed, "true", "down"); is(at(), b.button, "focus kept");
    ok($(".c-tip"), "the keyboard's focus shows its tooltip"); b.busy = true; ok(b.button.disabled && b.button.ariaBusy === "true", "busy");
  },
  "a slider: each move fires once, a double click puts it back"(home) {
    const s = el("c-slider", { label: "Light", min: -100, max: 100, from: 0, value: 30, reset: 0, format: (v) => `${v} %` }); home.append(s);
    const got = heard(home, "input", "change"), own = heard(s, "input", "change");
    s.input.value = 50; s.input.dispatchEvent(new Event("input", { bubbles: true })); s.input.dispatchEvent(new Event("change", { bubbles: true }));
    is(JSON.stringify(own), '[["input",50],["change",50]]', "fired"); is(got.length, 0, "nothing reaches a form around it");
    is(s.input.ariaValueText, "50 %", "its words are said"); s.input.dispatchEvent(new MouseEvent("dblclick")); is(s.value, 0, "back"); is(own.length, 4, "and told");
  },
  "a colour: typed, dragged, by keys; a grey keeps its hue"(home) {
    const c = el("c-colour", { value: "#1D5C42", alpha: true, saved: [] }); home.append(c);
    const got = heard(c, "input", "change", "saved");
    const type = (t) => { c.code.value = t; c.code.dispatchEvent(new Event("input", { bubbles: true })); };
    type("#E0A21B80"); is(c.value, "#E0A21B80", "with its alpha"); type("#E0"); is(c.value, "#E0A21B80", "half typed changes nothing"); is(c.code.ariaInvalid, "true", "and says so");
    type("#E0A21B"); c.code.dispatchEvent(new Event("change", { bubbles: true })); is(got[got.length - 1].join(), "change,#E0A21B", "let go"); is(c.recent[0], "#E0A21B", "recent");
    const h = c.hsv.h; c.value = "#808080"; is(c.hsv.h, h, "the hue stays");
    const r = c.field.getBoundingClientRect();
    c.field.dispatchEvent(new PointerEvent("pointerdown", { clientX: r.right, clientY: r.top, pointerId: 1, cancelable: true }));
    is(Math.round(c.hsv.s * 100) + Math.round(c.hsv.v * 100), 200, "the corner is full"); c.field.dispatchEvent(new PointerEvent("pointerup", { pointerId: 1 }));
    is(at(), c.field, "the field has the focus"); key("ArrowLeft", { shiftKey: true }); is(Math.round(c.hsv.s * 100), 90, "a key moves it"); ok(/Saturation 90/u.test(c.field.ariaValueText), "and it is said");
    $(".add", c).click(); is(got[got.length - 1][0], "saved", "saved is told"); is(c.saved.length, 1, "saved"); $(".add", c).click(); is(c.saved.length, 0, "taken off");
  },
  "a swatch makes its picker only when pressed"(home) {
    const b = el("c-colourbutton", { label: "Text", value: "#1D5C42" }); home.append(b); ok(!$("c-colour"), "none yet"); b.button.click(); ok($(".c-popover c-colour"), "one");
    const got = heard(b, "change"); $("c-colour").value = "#B3401F"; $("c-colour").tell("change"); is(got.join(), "change,#B3401F", "told"); is(b.value, "#B3401F", "kept"); is(b.button.ariaLabel, "Text: #B3401F", "said"); b.button.click(); ok(!$("c-colour"), "gone");
  },
  "a field says what is wrong and keeps what is typed; a check fires once"(home) {
    const f = el("c-field", { label: "Name", lines: 2, value: "a" }); home.append(f); is(f.input.localName, "textarea", "lines"); f.value = "b"; f.error = "No"; is(f.value, "b", "kept"); is(f.input.ariaInvalid, "true", "wrong"); ok($(".wrong", f).textContent.startsWith("No"), "said"); f.error = null; ok($(".wrong", f).hidden, "right again");
    const c = el("c-check", { label: "Hidden", some: true }); home.append(c); const got = heard(c, "change"), out = heard(home, "change"); ok(c.input.indeterminate, "some"); c.input.click(); is(got.join(), "change,true", "told"); is(out.length, 0, "once"); is(c.checked, true, "on");
    const [m, s] = ["m", "s"].map((value) => el("c-check", { label: value, group: "g", value, checked: value === "m" })); home.append(m, s); s.input.click(); is(`${m.checked} ${s.checked}`, "false true", "one of them");
  },
  "a select and a search fire their own, once"(home) {
    const s = el("c-select", { label: "W", options: [{ value: "a" }, { title: "G", options: [{ value: "b" }] }], value: "b" }); home.append(s); is(s.value, "b", "in a group");
    const got = heard(s, "change"); s.select.value = "a"; s.select.dispatchEvent(new Event("change", { bubbles: true })); is(got.join(), "change,a", "once");
    const f = el("c-search", { label: "Search" }); home.append(f); const h = heard(f, "input", "enter"); f.focus(); f.input.value = " in "; f.input.dispatchEvent(new Event("input", { bubbles: true })); key("Enter"); key("Escape");
    is(h.join(";"), "input,in;enter,in;input,", "typed, entered, emptied"); is(at(), f.input, "still in it");
  },
  async "a toolbar is one Tab stop"(home) {
    const t = el("c-toolbar", { label: "T", items: [1, 2, 3].map((n) => el("c-iconbutton", { icon: "x", label: String(n) })) }); home.append(t); await frame();
    is(all("button", t).map((b) => b.tabIndex).join(), "0,-1,-1", "one"); $("button", t).focus(); key("ArrowLeft"); is(at().ariaLabel, "3", "round"); is(all("button", t).map((b) => b.tabIndex).join(), "-1,-1,0", "it is where it was left");
  },
  async "a list of 100,000 draws a window's worth"(home) {
    const box = el("div"); box.style.cssText = "height:400px;overflow:auto"; home.append(box);
    const items = Array.from({ length: 100000 }, (_, id) => ({ id }));
    let drawn = 0;
    const l = el("c-list", { label: "L", row: 40, key: (x) => x.id, items, draw: (x) => { drawn++; return el("button", { type: "button", text: String(x.id) }); } }); box.append(l);
    ok(drawn >= 10 && drawn <= 32, `${drawn} drawn at first`); is(l.offsetHeight, 4000000, "as tall as all of them");
    box.scrollTop = 2000000; await frame(); ok(all(".c-at", l).length <= 45, `${all(".c-at", l).length} there`); ok(all("button", l).some((b) => b.textContent === "50005"), "the ones in sight");
    const kept = all(".c-at", l).find((n) => n.no === 50005); l.items = items.slice(5); await frame(); ok(kept.isConnected && kept.no === 50000, "the same thing keeps its elements");
    const b = $("button", kept); b.focus(); key("ArrowDown"); is(at().textContent, "50006", "down"); key("End"); is(at().textContent, "99999", "the last"); is(at().parentElement.ariaPosInSet, "99995", "its number is said"); key("Home"); is(at().textContent, "5", "the first");
    is(all('[tabindex="0"]', l).length, 1, "one Tab stop");
    box.scrollTop = 1000000; await frame(); is(at().textContent, "5", "the focus is not lost by a scroll");
    l.items = items.slice(0, 50).map((x) => ({ ...x })); await frame(); is(at().textContent, "5", "nor by reading the list again"); l.items = []; is(all(".c-at", l).length, 0, "none"); is(l.offsetHeight, 0, "no height");
  },
  async "a grid in groups follows its width"(home) {
    const box = el("div"); box.style.cssText = "height:400px;overflow:auto;width:460px"; home.append(box);
    const l = el("c-list", { min: 100, gap: 10, ratio: 1, row: 0, groups: [{ title: "A", items: [..."abcde"] }, { title: "B", items: [..."fgh"] }], draw: (x) => el("button", { type: "button", text: x }) }); box.append(l);
    is(l.cols, 4, "four"); is(all(".c-head", l).map((h) => h.textContent).join(), "A,B", "headings"); box.style.width = "250px"; await frame(); await frame(); is(l.cols, 2, "two when narrow");
    const [a, b] = all(".c-at", l).map((n) => n.getBoundingClientRect()); is(a.top, b.top, "side by side"); ok(b.left - a.right > 9, "apart");
    $("button", l).focus(); key("ArrowRight"); key("ArrowDown"); is(at().textContent, "d", "by the arrows");
  },
  "a list put away stops listening, and comes back"(home) {
    const l = el("c-list", { row: 40, items: ["a", "b"], draw: (x) => el("button", { type: "button", text: x }) }); home.append(l); l.remove(); home.append(l); is(all("button", l).length, 2, "each once");
  },
  async "a table says what it is, sorts and picks"(home) {
    const items = [{ n: "a" }, { n: "b" }];
    const t = el("c-table", { label: "Files", picks: true, items, sort: { key: "n" }, chosen: (x) => x.n === "b", columns: [{ key: "n", label: "Name", sort: true }] }); home.append(t); await frame();
    is(t.ariaRowCount, "3", "its rows"); is(all('[role="row"]', t).length, 3, "rows"); is($('[role="columnheader"]', t).ariaSort, "ascending", "sorted by"); is(all('[aria-selected="true"]', t).length, 1, "one chosen");
    const got = heard(t, "pick", "sort"); all(".pick", t)[1].click(); is(got[0][1], items[1], "picked"); $(".head button", t).click(); is(got[1][1].down, true, "the other way");
  },
  "a toast: undo, three at most, said"() {
    let undone = 0; for (const x of "abcd") toast(x, { undo: () => undone++ }); is(all(".c-toast").length, 3, "three"); is($(".c-toasts").getAttribute("aria-live"), "polite", "said"); all(".c-toast button")[0].click(); is(undone, 1, "undone"); is(all(".c-toast").length, 2, "and gone"); $(".c-toasts").remove();
  },
  async "an error can be copied wherever it shows, and only its plain words are"(home) {
    const SECRET = "marked-secret";
    const e = failure({ text: `Could not open ${SECRET}.pdf`, plain: "Could not open a file", code: "away", where: "a.rs:1", causes: ["no answer"], id: "abc123", log: ["l1"] }, { action: { name: "files", fields: ["do", "name"] } });
    const got = []; Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { got.push(t); } } });
    const thrown = new Error(`bad ${SECRET}`), field = el("c-field", { label: "N", error: e });
    home.append(el("c-notice", { failure: e }), field, el("c-empty", { failure: e }), el("c-notice", { failure: thrown }), el("c-notice", { failure: `no ${SECRET}` }));
    toast(e, { tone: "error" }); toast(thrown, { tone: "error" }); toast(`no ${SECRET}`, { tone: "error" });
    for (let i = 0; i < 50 && all(".c-copy").length < 8; i++) await frame();
    const buttons = all(".c-copy"); is(buttons.length, 8, "each has its button");
    for (const b of buttons) { is(b.ariaLabel, "Copy details", "named"); b.click(); }
    await frame(); is(got.length, 8, "each copied"); for (const t of got) ok(!t.includes(SECRET), `private: ${t}`);
    ok(["Could not open a file", "Id: abc123", "Code: away", "Raised at: a.rs:1", "no answer", "Action: files (do, name)", "l1"].every((x) => got[0].includes(x)), got[0]);
    is(buttons[0].dataset.tip, "Copied", "said so"); ok(buttons[0].classList.contains("done"), "a tick");
    ok(places(thrown.stack).some((p) => /gallery-test\.js:\d+:\d+$/u.test(p)), `its place: ${places(thrown.stack)}`); $(".c-toasts").remove();
  },
  "the last 20 errors, the same one once, none after the lock"() {
    forget(); for (let i = 0; i < 25; i++) keep(failure(`e${i}`)); is(recent().length, 20, "twenty"); is(recent()[0].text, "e24", "the newest first"); keep(failure("e10")); is(recent().length, 20, "still"); is(recent()[0].times, 2, "again"); forget(); is(recent().length, 0, "none");
  },
  "an error's toast stays, and the same one again is one"() { toast("x", { tone: "error" }); toast("x", { tone: "error" }); is(all(".c-toast").length, 1, "one"); $(".c-toasts").remove(); forget(); },
  "progress tells its value, and that it does not know"(home) { const p = el("c-progress", { label: "Up", value: 0.4 }); home.append(p); is(p.bar.ariaValueNow, "40", "40"); p.value = null; is(p.bar.getAttribute("aria-valuenow"), null, "not known"); },
  "a part's styles are taken in once, and without adoptedStyleSheets too"(home) {
    const n = document.adoptedStyleSheets.length; for (let i = 0; i < 50; i++) home.append(el("c-search"), el("c-slider")); is(document.adoptedStyleSheets.length, n, "no sheet an element"); is(all("style").length, 0, "no style element");
    is(rules("a { b: c } @media x { d { e: f } g { h: i } } j { k: l }").length, 3, "a rule in its media stays there");
    const S = window.CSSStyleSheet; window.CSSStyleSheet = class { constructor() { throw new TypeError("Illegal constructor"); } };
    try { adopt("old", ".kg-old { width: 7px; } @media all { .kg-old { height: 9px; } }"); } finally { window.CSSStyleSheet = S; }
    const o = el("div", { className: "kg-old" }); home.append(o); is(`${o.offsetWidth} ${o.offsetHeight}`, "7 9", "an older WebKit has them too");
  },
};

export async function run(view) {
  const out = el("pre", { id: "results" });
  let bad = 0;
  for (const [name, test] of Object.entries(tests)) {
    const home = el("div"); view.replaceChildren(home);
    try { await test(home); out.append(`ok ${name}\n`); } catch (e) { bad++; out.append(`not ok ${name}: ${e.message}\n`); }
    for (const x of all(".c-layer, .c-veil, .c-tip")) x.remove();
  }
  out.append(bad ? "FAILED" : `all passed: ${Object.keys(tests).length}`);
  view.replaceChildren(out);
  return out.textContent;
}
