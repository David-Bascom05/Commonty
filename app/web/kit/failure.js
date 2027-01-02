// What went wrong, the same everywhere: a failure is { text, plain, code,
// where, causes, id, log, stack, at, screen, action }. `text` is what is
// shown and may name a file or a person; `plain` is the same with those left
// out, and the only one ever copied. Nothing here guesses what in a text is
// private: the app says what is its own (tells), and where it cannot, what is
// copied says that the message is left out. String(f) is its text, so what
// was written for an error in words takes one too
// Nobody answered: `kind` is "connection" then, `text` one plain line, and
// `raw` what the app said, for the copy alone. The app says so itself, by a
// mark at the end of its words (core/accounts/client/src/away.rs), which are
// not read for it
"use strict";

import { el, icon } from "./dom.js";
import { adopt } from "./style.js";

adopt("failure", `
.c-copy { display: inline-grid; place-items: center; flex: none; width: 30px; height: 30px; padding: 0; border: 0; border-radius: var(--r-sm); background: none; color: inherit; cursor: pointer; }
.c-copy:hover { background: rgba(143, 50, 21, .1); }
.c-copy:active { background: rgba(143, 50, 21, .2); }
.c-copy .icon { width: 16px; height: 16px; color: inherit; }
.c-copy { vertical-align: middle; margin: -6px 0; }
.c-again { flex: none; min-height: 30px; margin: -6px 0 -6px var(--s2); padding: 0 var(--s2); border: 0; border-radius: var(--r-sm); background: none; color: inherit; font: 700 var(--t-sm) var(--sans); text-decoration: underline; cursor: pointer; }
.c-again:hover { background: rgba(143, 50, 21, .1); }
@media (pointer: coarse) { .c-again { min-height: 44px; } }
.c-copy.done .icon { color: var(--green); }
.c-dark .c-copy:hover { background: var(--panel); }
@media (pointer: coarse) { .c-copy { width: 44px; height: 44px; } }
.c-failures { display: flex; flex-direction: column; margin: 0; padding: 0; list-style: none; }
.c-failures li { display: flex; align-items: center; gap: var(--s3); padding: 10px 0; }
.c-failures li + li { border-top: 1px solid var(--line-soft); }
.c-failures .words { flex: 1; min-width: 0; overflow-wrap: anywhere; }
.c-failures small { display: block; font-size: var(--t-xs); color: var(--ink-4); }
`);

const KEEP = 20;
let kept = [], made = [];
// each belongs to the time the app was open when it was made, and goes with it
let time = 0;
// where the page is and what it is, { version, commit, system, screen }; and
// `explain(text)`, which answers { plain, where, causes } for the app's words
// `again(f, inPage)`: what tries again what failed, or null
let about = () => ({}), explain = null, again = () => null;
export function tells(f, words = null, retry = () => null) { about = f; explain = words; again = retry; }

const AWAY = "\u2063\u2060\u2063";
const NONE = "No connection";

// whether one may be kept now (app.js: only while the app is open): some come to
// be kept a moment after they were shown, and the app may be locked by then
let may = () => true;
export function keepWhile(f) { may = f; }

class Failure {
  constructor(o) { Object.assign(this, o); }
  toString() { return this.text; }
  get message() { return this.text; }
}

// where in our own pages it was: a stack's places, never its message, which
// a stack repeats, nor an address's query
export function places(stack) {
  return String(stack ?? "").split("\n").map((l) => /^\s*(?:at (?:async )?(?:([\w$.<> ]+?) \()?|([\w$.<>/]*)@)(?:[a-z]+:\/\/[^/\s)]*)?\/?([\w./-]+\.m?js)[^:\s)]*:(\d+):(\d+)\)?\s*$/u.exec(l))
    .filter(Boolean).slice(0, 20).map((m) => `${m[1] ?? m[2] ?? ""} ${m[3]}:${m[4]}:${m[5]}`.trim());
}

// from what was caught: { text, plain, .. }, an Error, or a string. A string
// that is one made before, or ends with one ("Not saved: <e>"), has what that
// one knew. `more`, from where it is made: { action: { name, fields }, stack }
export function failure(e, more = null) {
  if (e instanceof Failure) return e;
  const told = e !== null && typeof e === "object" && typeof e.text === "string";
  let text = told ? e.text : e instanceof Error ? e.message : String(e);
  const known = typeof e === "string" && !more ? made.find((m) => text === m.text) ?? made.find((m) => m.text && text.endsWith(m.text)) : null;
  if (known?.text === text) return known;
  const away = text.endsWith(AWAY), of = known?.kind === "connection" ? known : null;
  const raw = away ? text.slice(0, -AWAY.length) : of ? text.slice(0, -of.text.length) + of.raw : undefined;
  if (raw !== undefined) text = NONE;
  const { id, action, code, tried, stack = e instanceof Error ? places(e.stack) : places(new Error().stack).slice(1) } = known ?? {};
  const f = new Failure({ id, at: new Date(), screen: about().screen, action, tried, stack, code: e instanceof Error && e.name !== "Error" ? e.name : code,
    ...(told ? e : {}), ...more, text, time, raw, kind: raw === undefined ? undefined : "connection" });
  f.id ??= Math.random().toString(36).slice(2, 8).padEnd(6, "0");
  made = [f, ...made].slice(0, KEEP);
  return f;
}
// what the app knows of its words, asked for when it is copied and only once:
// the app reads all its texts for an answer, and few errors are ever copied
function learn(f) {
  if (f.plain === undefined && explain) f.asked ??= explain(f.raw ?? f.text).then((x) => { Object.assign(f, x); }, () => { /* it is copied without */ });
  return f.asked;
}
// the last ones, newest first; the same one again counts up instead, and one
// said in more words ("Not saved: <e>") takes the place of what it is from
export function keep(f) {
  if (!may()) return f;
  if (kept.includes(f) || past(f)) return f;
  const same = (k) => (k.raw ?? k.text) === (f.raw ?? f.text);
  f.times = (kept.find(same)?.times ?? 0) + 1;
  kept = [f, ...kept.filter((k) => !same(k) && k.id !== f.id)].slice(0, KEEP);
  return f;
}
export function recent() { return [...kept]; }
// at the lock: what is shown in them is the person's
export function forget() { kept = []; made = []; time++; }
// whether it is from before the last lock: neither kept nor shown any more
export function past(f) { return f.time !== time; }

// what is copied, ready to paste
export function details(f) {
  const a = about(), { name, fields } = f.action ?? {};
  const lines = [f.plain ?? "(The message is left out: it may hold a name.)", "",
    ["Id", f.id], ["Code", f.code], ["Time", f.at.toISOString()], ["App", [a.version, a.commit].filter(Boolean).join(" ")], ["System", a.system],
    ["Screen", f.screen], ["Action", name && `${name}${fields?.length ? ` (${fields.join(", ")})` : ""}`], ["Raised at", f.where], ["Times", f.times > 1 ? f.times : null]]
    .filter((l) => !Array.isArray(l) || l[1]).map((l) => (Array.isArray(l) ? `${l[0]}: ${l[1]}` : l));
  for (const [title, all] of [["Because", f.causes], ["Page", f.stack], ["Log", f.log]]) if (all?.length) lines.push("", `${title}:`, ...all.map((x) => `  ${x}`));
  return `${lines.join("\n")}\n`;
}

// Text to the clipboard, or the promise of it: whether it got there. A page may
// write there only straight after a press, so the promise is handed over in it,
// not the text a moment later
export async function copyText(text) {
  try {
    if (text instanceof Promise) await navigator.clipboard.write([new ClipboardItem({ "text/plain": text.then((t) => new Blob([t], { type: "text/plain" })) })]);
    else await navigator.clipboard.writeText(text);
    return true;
  } catch { /* no clipboard for this page: the older way */ }
  const t = el("textarea", { value: await text, className: "sr", ariaHidden: "true" }), on = document.activeElement;
  document.body.append(t);
  t.select();
  const did = document.execCommand("copy");
  t.remove();
  on?.focus({ preventScroll: true });
  return did;
}

const toClipboard = (f) => { const ready = learn(f); return copyText(ready ? ready.then(() => details(f)) : details(f)); };

// how a copy went, for a screen reader: one place for the page, there before
// the first words are, and outside every button, whose name would hide it
let place = null;
function status() {
  if (!place?.isConnected) document.body.append(place = el("div", { className: "sr", role: "status" }));
  return place;
}

// the small button every error has: Copy details, then a tick
export function copyDetails(f) {
  // only once something is wrong: the page starts without it
  import("./tip.js");
  const said = status();
  let timer = 0;
  const b = el("button", { type: "button", className: "c-copy", ariaLabel: "Copy details", dataset: { tip: "Copy details" }, onclick: async (e) => {
    e.stopPropagation();
    const did = await toClipboard(f);
    b.classList.toggle("done", did);
    b.firstChild.replaceWith(icon(did ? "check" : "x"));
    b.dataset.tip = said.textContent = did ? "Copied" : "Could not copy";
    clearTimeout(timer);
    timer = setTimeout(() => { b.classList.remove("done"); b.firstChild.replaceWith(icon("copy")); b.dataset.tip = "Copy details"; said.textContent = ""; }, 2000);
  } }, icon("copy"));
  return b;
}

// what stands after an error's words: Try again where nobody answered and it
// can be, and Copy details. `inPage`: not in a toast; `did`: once pressed;
// `retry`: the page's own way to try again, whatever it was
export function beside(f, { inPage = true, did = null, retry: own = null } = {}) {
  const retry = own ?? (f.kind === "connection" ? again(f, inPage) : null);
  return [retry ? el("button", { type: "button", className: "c-again", text: "Try again", onclick: (e) => { e.stopPropagation(); did?.(); retry(); } }) : null, copyDetails(f)].filter(Boolean);
}

// what went wrong as the words of a node of the page, the buttons after them
export function says(node, e) {
  const f = failure(e);
  node.replaceChildren(f.text, ...beside(keep(f)));
  return node;
}

// the last ones as a list, for a popup or a page of Settings
export function failures() {
  if (!kept.length) return el("p", { className: "c-popup-text", text: "Nothing has gone wrong since you unlocked." });
  return el("ul", { className: "c-failures" }, kept.map((f) => el("li", {}, el("span", { className: "words" }, f.text,
    el("small", { text: [f.at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }), f.screen, f.times > 1 ? `${f.times} times` : null, f.id].filter(Boolean).join(" · ") })), copyDetails(f))));
}
