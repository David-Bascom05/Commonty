"use strict";

// The corner: a round button in every app once unlocked, a small panel that
// continues the conversation, the face's eyes, hats and tuck. The window runs
// only its own code and asks the shell for words and button ids (docs/design/
// monty.md). Text from Monty is drawn with textContent only.

import { el, icon } from "../kit/dom.js";
import { empty, member, applyAll, chip } from "./model.js";
import { lift, hides, gutter, SIZE, STRIP, EDGE } from "./place.js";

const reduced = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
const touch = () => window.matchMedia?.("(pointer: coarse)").matches === true;

// Tucked away or not: this device's, kept over a restart in the window's own
// storage (webdata.rs), and for this run where that is refused
const KEY = "monty-tucked";
let tuckedNow = false;
const kept = {
  get() { try { return localStorage.getItem(KEY) === "1"; } catch { return tuckedNow; } },
  set(t) {
    tuckedNow = t;
    try { if (t) localStorage.setItem(KEY, "1"); else localStorage.removeItem(KEY); } catch { /* this run only */ }
  },
};

// the counters of his looks and peeks, the shell's own, kept the same way
const COUNTS = "monty-face";
const counts = {
  get() { try { return JSON.parse(localStorage.getItem(COUNTS)); } catch { return null; } },
  set(k) { try { localStorage.setItem(COUNTS, JSON.stringify(k)); } catch { /* this run only */ } },
};

const part = (className, ...children) => el("span", { className, ariaHidden: "true" }, ...children);
const eye = () => part("m-eye", part("m-pupil"), part("m-lid"));

// what a press is meant for (a video's row of controls is one, its time too)
const CONTROL = ".ph-time, button, a[href], input, select, textarea, summary, label, [role=button], [role=menuitem], [role=slider], [role=tab]";
const scrolls = (e) => /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 1;

export function mount(invoke, where = () => ({ app: "", place: "", title: "", summary: "" }), off = () => []) {
  if (document.getElementById("monty")) return null;
  let st = empty();
  let open = false;
  let tucked = false;
  const btn = el("button", { className: "m-btn", type: "button", ariaLabel: "Ask Monty", onclick: () => pressed() },
    part("m-mark"), part("m-eyes", eye(), eye()), part("m-o"), part("m-hat"), part("m-z", "z"));
  const arrow = el("button", { className: "m-arrow", type: "button", ariaLabel: "Hide Monty", onclick: (e) => tuck(!tucked, e.detail === 0) }, part("m-arrow-i"));
  const log = el("div", { className: "m-log", role: "log", ariaLive: "polite" });
  const input = el("input", { className: "m-in", type: "text", ariaLabel: "Message to Monty", placeholder: "Ask, or say where to go", autocomplete: "off", maxLength: 1000 });
  const chipEl = el("button", { className: "m-chip", type: "button", onclick: () => { chipEl.title = JSON.stringify(where()); } });
  const stop = el("button", { className: "m-x", type: "button", ariaLabel: "Close", onclick: () => toggle(false) }, icon("x"));
  const expand = el("button", { className: "m-x", type: "button", ariaLabel: "Open in the AI app", onclick: () => document.dispatchEvent(new CustomEvent("monty-expand", { detail: { chat: "monty" } })) }, icon("full"));
  const panel = el("div", { className: "m-panel", role: "dialog", ariaLabel: "Monty", hidden: true },
    el("div", { className: "m-head" }, el("h2", { text: "Monty" }), expand, stop), chipEl, log,
    el("form", { className: "m-form", onsubmit: (e) => { e.preventDefault(); send(input.value); input.value = ""; } }, input, el("button", { className: "m-send", type: "submit", text: "Send" })));
  const root = el("div", { id: "monty" }, panel, arrow, btn);
  // the listeners on the window go with him at a lock
  const gone = new AbortController();
  const on = (target, kind, fn, more) => target.addEventListener(kind, fn, { passive: true, signal: gone.signal, ...more });

  function draw() {
    log.replaceChildren(...st.lines.map((l) => el("p", { className: `m-line m-${l.who}`, text: l.text })));
    if (st.working) log.append(el("p", { className: "m-line m-step", text: "Working…" }));
    for (const b of st.buttons) log.append(el("button", { className: "m-opt", type: "button", text: b.label, onclick: () => press(b.id) }));
    if (st.ask) {
      const a = st.ask;
      log.append(el("div", { className: "m-card" }, el("p", { text: a.text }),
        el("button", { className: "m-opt", type: "button", text: "Do it", onclick: () => answer(a.id, "approve") }),
        el("button", { className: "m-opt", type: "button", text: "Cancel", onclick: () => answer(a.id, "cancel") })));
    }
    if (st.noModel) log.append(el("p", { className: "m-line m-step", text: "No model is available here right now. You can still use Search and the Settings pages." }));
    const w = where();
    chipEl.textContent = chip(w.app, w.title, w.selected);
    log.scrollTop = log.scrollHeight;
  }

  async function call(action) {
    try {
      const r = await invoke("monty", { action });
      st = applyAll(st, r.events || []);
      if (st.go) { document.dispatchEvent(new CustomEvent("monty-go", { detail: st.go })); st = { ...st, go: null }; }
    } catch (e) {
      st = { ...st, working: false, lines: [...st.lines, { who: "monty", text: "That didn't work." }] };
    }
    draw();
  }
  function send(text) {
    const t = text.trim();
    if (!t) return;
    st = member(st, t);
    draw();
    call({ do: "send", text: t, state: where(), off: off() });
  }
  function press(id) { st = { ...st, buttons: [] }; call({ do: "press", id }); }
  function answer(id, choice) { st = { ...st, ask: null }; call({ do: "answer", ask_id: id, choice }); }

  function toggle(want = !open) {
    open = want;
    panel.hidden = !open;
    if (open) { still(); input.focus(); draw(); } else { btn.focus(); call({ do: "close" }); }
  }
  root.addEventListener("keydown", (e) => { if (e.key === "Escape" && open) toggle(false); });

  // Tucked he is off the window; the strip at the edge, where he was, is the
  // way back. Neither it nor a press on him as he peeks opens the panel
  function pressed() { if (tucked) tuck(false); else toggle(); }
  let fresh = 0;
  function put(t, ms = 6000) {
    tucked = t;
    still();
    undress();
    root.classList.remove("m-peek");
    root.classList.toggle("m-tucked", t);
    arrow.ariaLabel = t ? "Show Monty" : "Hide Monty";
    btn.tabIndex = t ? -1 : 0;
    btn.ariaHidden = t ? "true" : null;
    // the arrow shows faintly at first, so the way back can be found
    clearTimeout(fresh);
    root.classList.toggle("m-fresh", t);
    if (t) fresh = setTimeout(() => root.classList.remove("m-fresh"), ms);
    place();
  }
  const told = (t) => invoke("monty", { action: { do: t ? "tuck" : "untuck" } }).catch(() => { /* he still moves */ });
  function tuck(t, keys = false) {
    if (open) toggle(false);
    // the keyboard stays with what brings him back; a pointer leaves no ring there
    if (keys) arrow.focus({ preventScroll: true });
    put(t);
    kept.set(t);
    return told(t);
  }

  // and after that whenever the pointer comes near the edge, at any height
  const near = (yes) => root.classList.toggle("m-near", yes);
  on(window, "pointermove", (e) => near(e.pointerType !== "touch" && innerWidth - e.clientX < 64));
  on(document.documentElement, "pointerleave", () => near(false));

  // Where he is: over nothing that is there to be pressed and cannot be
  // scrolled out from under him, and beside a scroll bar, not on it
  const under = (x, y) => document.elementsFromPoint(x, y).find((e) => !root.contains(e));
  function stays(e) {
    // a video is watched where it stands, whatever lies further down the page
    if (e.matches(".ph-time")) return true;
    for (let up = e; up && up !== document.body; up = up.parentElement) {
      if (/fixed|sticky/.test(getComputedStyle(up).position)) return true;
      if (up !== e && scrolls(up) && up.scrollTop + up.clientHeight < up.scrollHeight - 2) return false;
    }
    return true;
  }
  function edgeBar(y) {
    for (let e = under(innerWidth - 1, y); e && e !== document.body; e = e.parentElement) {
      if (e.getBoundingClientRect().right < innerWidth - 2) return 0;
      if (scrolls(e)) return gutter(e.offsetWidth - e.clientWidth - parseFloat(getComputedStyle(e).borderLeftWidth) - parseFloat(getComputedStyle(e).borderRightWidth), !touch());
    }
    return 0;
  }
  function place() {
    if (!root.isConnected) return;
    const bar = edgeBar(innerHeight - EDGE - SIZE / 2);
    const right = innerWidth - bar;
    const left = right - (tucked ? STRIP : EDGE + SIZE);
    const up = lift(innerHeight, (top) => {
      const his = { left, right, top, bottom: top + SIZE };
      const found = new Set();
      for (let x = left + 1; x < right; x += 10) {
        for (let y = top + 1; y < top + SIZE; y += 10) {
          const c = under(x, y)?.closest(CONTROL);
          if (c) found.add(c);
        }
      }
      return [...found].filter((c) => hides(c.getBoundingClientRect(), his) && stays(c)).map((c) => c.getBoundingClientRect().top);
    });
    root.style.setProperty("--m-gutter", `${bar}px`);
    root.style.setProperty("--m-lift", `${up}px`);
  }
  // looked at again once the page has settled, never while it moves
  let settle = 0;
  let changed = 0;
  const later = () => { clearTimeout(settle); clearTimeout(changed); changed = 0; settle = setTimeout(() => { settle = 0; place(); }, 150); };
  on(window, "resize", later);
  on(document, "scroll", later, { capture: true });
  // a list that brings rows as it scrolls changes all the while: the scroll's own look, once it rests, is enough
  const changes = new MutationObserver((list) => { if (!settle && !changed && list.some((m) => !root.contains(m.target))) changed = setTimeout(() => { changed = 0; place(); }, 150); });
  changes.observe(document.body, { childList: true, subtree: true, attributes: true, attributeFilter: ["class", "hidden", "open"] });

  // The face: the shell decides, no words. Now and then he looks up a few
  // seconds and his pupils follow the pointer; tucked, he peeks
  let lastInput = Date.now();
  let lastTyped = 0;
  on(window, "keydown", (e) => { if (e.target !== input && e.target.matches?.("input, textarea, [contenteditable]")) lastTyped = Date.now(); });
  for (const kind of ["pointerdown", "keydown", "pointermove", "wheel"]) on(window, kind, () => {
    const back = !here();
    lastInput = Date.now();
    if (back) tickFace();
  });
  on(window, "focus", () => { lastInput = Date.now(); tickFace(); });
  let looking = 0;
  function dress(look) { btn.dataset.face = look; }
  function undress() { delete btn.dataset.face; }
  // on its days the hat stays on, whatever his face does
  function wear(hat) { if (hat) btn.dataset.hat = hat; else delete btn.dataset.hat; }
  // the plain button again
  function still() {
    if (!looking) return;
    clearTimeout(looking);
    looking = 0;
    root.classList.remove("m-look");
    btn.style.removeProperty("--px");
    btn.style.removeProperty("--py");
    setTimeout(() => { if (!looking && !root.classList.contains("m-peek")) undress(); }, 400);
  }
  // true when he really looks up
  function show(e) {
    if (!e || reduced()) return false;
    if (e.t === "peek") {
      if (!tucked) return false;
      dress(e.look || "look");
      root.classList.add("m-peek");
      return false;
    }
    if (tucked || open || looking || busy()) return false;
    dress(e.t === "sleepy" ? "sleepy" : e.look || "look");
    root.classList.add("m-look");
    looking = setTimeout(still, e.ms || 5000);
    return true;
  }
  btn.addEventListener("animationend", (e) => {
    if (e.animationName !== "m-peek") return;
    root.classList.remove("m-peek");
    undress();
  });
  on(window, "pointermove", (e) => {
    if (!looking) return;
    const r = btn.getBoundingClientRect();
    const dx = e.clientX - (r.left + r.width / 2);
    const dy = e.clientY - (r.top + r.height / 2 - 14);
    const d = Math.hypot(dx, dy) || 1;
    const k = 3 * Math.min(1, d / 120);
    btn.style.setProperty("--px", `${((dx / d) * k).toFixed(2)}px`);
    btn.style.setProperty("--py", `${((dy / d) * k).toFixed(2)}px`);
  });
  // a film, a photo or a dialog has the window, or something lies over him
  const busy = () => {
    if (document.querySelector("dialog[open], .c-veil, .agent-ask, .ph-viewer, .ph-edit, .mv-player, .games-page .log") || ![null, document.documentElement].includes(document.fullscreenElement ?? null)) return true;
    const r = btn.getBoundingClientRect();
    return !tucked && !btn.contains(document.elementFromPoint(r.left + r.width / 2, r.top + r.height / 2));
  };
  const here = () => !document.hidden && document.hasFocus() && Date.now() - lastInput < 30000;
  // asked every five seconds while the window is used, at once when the member
  // comes back to it, and at the start
  async function tickFace(first) {
    if (looking || (!first && !here())) return;
    const d = new Date();
    try {
      const r = await invoke("monty", { action: { do: "face", visible: !document.hidden, idle_s: Math.floor((Date.now() - lastInput) / 1000),
        panel_open: open, modal: busy(), other_app_front: !document.hasFocus(), form_focus: Date.now() - lastTyped < 5000, kept: counts.get(),
        reduced_motion: reduced(), minute: d.getHours() * 60 + d.getMinutes(), month: d.getMonth() + 1, dom: d.getDate(), day: Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 86400000) } });
      if (r.kept) counts.set(r.kept);
      // the shell counts to his peeks from when he was tucked
      if (r.tucked !== undefined && tucked !== r.tucked) told(tucked);
      wear(r.hat);
      if (show(r.face)) counts.set((await invoke("monty", { action: { do: "shown" } })).kept);
    } catch { /* locked */ }
  }
  // at every start with him tucked, two seconds
  put(kept.get(), 2000);
  document.body.append(root);
  place();
  const timer = setInterval(tickFace, 5000);
  tickFace(true);
  return { unmount() { clearInterval(timer); for (const t of [settle, changed, fresh, looking]) clearTimeout(t); changes.disconnect(); gone.abort(); root.remove(); }, toggle, tuck };
}
