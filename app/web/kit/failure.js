// What went wrong, the same everywhere: a failure is { text, plain, code,
// where, causes, id, log, stack, at, screen, action }. `text` is what is
// shown and may name a file or a person; `plain` is the same with those left
// out, and the only one ever copied. Whoever makes the failure writes both:
// nothing here guesses what in a text is private. One made from a bare string
// has no `plain`, and what is copied says so
"use strict";

import { el, icon } from "./dom.js";
import { adopt } from "./style.js";
import "./tip.js";

adopt("failure", `
.c-copy { display: inline-grid; place-items: center; flex: none; width: 30px; height: 30px; padding: 0; border: 0; border-radius: var(--r-sm); background: none; color: inherit; cursor: pointer; }
.c-copy:hover { background: rgba(143, 50, 21, .1); }
.c-copy:active { background: rgba(143, 50, 21, .2); }
.c-copy .icon { width: 16px; height: 16px; color: inherit; }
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
let kept = [];
// where the page is and what it is: the app says (about(() => ({ version,
// commit, system, screen })))
let about = () => ({});
export function tells(f) { about = f; }

// where in our own pages it was: a stack's places, never its message, which
// a stack repeats, nor an address's query
export function places(stack) {
  return String(stack ?? "").split("\n").map((l) => /^\s*(?:at (?:async )?(?:([\w$.<> ]+?) \()?|([\w$.<>/]*)@)(?:[a-z]+:\/\/[^/\s)]*)?\/?([\w./-]+\.m?js)[^:\s)]*:(\d+):(\d+)\)?\s*$/u.exec(l))
    .filter(Boolean).slice(0, 20).map((m) => `${m[1] ?? m[2] ?? ""} ${m[3]}:${m[4]}:${m[5]}`.trim());
}

// from what was caught: the engine's own { text, plain, .. }, an Error, or a
// string while an app still gives one. `more`: { action: { name, fields } }
export function failure(e, more = {}) {
  if (e?.isFailure) return e;
  const made = e !== null && typeof e === "object" && typeof e.text === "string";
  const f = { isFailure: true, at: new Date(), screen: about().screen, stack: e instanceof Error ? places(e.stack) : places(new Error().stack).slice(1),
    ...(made ? { text: e.text, plain: e.plain, code: e.code, where: e.where, causes: e.causes, id: e.id, log: e.log } : { text: e instanceof Error ? e.message : String(e), code: e instanceof Error ? e.name : undefined }),
    ...more };
  f.id ??= Math.random().toString(36).slice(2, 8).padEnd(6, "0");
  return f;
}
// the last ones, newest first; the same one again counts up instead
export function keep(f) {
  const same = kept.find((k) => k.text === f.text && k.where === f.where);
  f.times = (same?.times ?? 0) + 1;
  kept = [f, ...kept.filter((k) => k !== same && k !== f)].slice(0, KEEP);
  return f;
}
export function recent() { return [...kept]; }
// at the lock: what is shown in them is the person's
export function forget() { kept = []; }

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

async function toClipboard(text) {
  try { await navigator.clipboard.writeText(text); return true; } catch { /* no clipboard for this page: the older way */ }
  const t = el("textarea", { value: text, className: "sr", ariaHidden: "true" }), on = document.activeElement;
  document.body.append(t);
  t.select();
  const did = document.execCommand("copy");
  t.remove();
  on?.focus({ preventScroll: true });
  return did;
}

// the small button every error has: Copy details, then a tick
export function copyDetails(f) {
  const said = el("span", { className: "sr", role: "status" });
  let timer = 0;
  const b = el("button", { type: "button", className: "c-copy", ariaLabel: "Copy details", dataset: { tip: "Copy details" }, onclick: async (e) => {
    e.stopPropagation();
    const did = await toClipboard(details(f));
    b.classList.toggle("done", did);
    b.firstChild.replaceWith(icon(did ? "check" : "x"));
    b.dataset.tip = said.textContent = did ? "Copied" : "Could not copy";
    clearTimeout(timer);
    timer = setTimeout(() => { b.classList.remove("done"); b.firstChild.replaceWith(icon("copy")); b.dataset.tip = "Copy details"; said.textContent = ""; }, 2000);
  } }, icon("copy"), said);
  return b;
}

// the last ones as a list, for a popup or a page of Settings
export function failures() {
  if (!kept.length) return el("p", { className: "c-popup-text", text: "Nothing has gone wrong since you unlocked." });
  return el("ul", { className: "c-failures" }, kept.map((f) => el("li", {}, el("span", { className: "words" }, f.text,
    el("small", { text: [f.at.toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" }), f.screen, f.times > 1 ? `${f.times} times` : null, f.id].filter(Boolean).join(" · ") })), copyDetails(f))));
}
