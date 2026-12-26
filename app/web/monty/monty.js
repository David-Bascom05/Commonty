"use strict";

// The corner: a round button in every app once unlocked, a small panel that
// continues the conversation, the face's eyes, hats and tuck. The window runs
// only its own code and asks the shell for words and button ids (docs/design/
// monty.md). Text from Monty is drawn with textContent only.

import { el, icon } from "../kit/dom.js";
import { empty, member, words, guided, applyAll, chip } from "./model.js";
import { helps } from "./help.js";
import { guides } from "../screens/docs/stub.js";
import { unpack } from "../screens/docs/guide.js";
import { runnable, stops, label, here, offered, ring } from "./tours.js";
import { findControl } from "../kit/monty.js";
import { lift, hides, gutter, SIZE, STRIP, EDGE } from "./place.js";

const reduced = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
const touch = () => window.matchMedia?.("(pointer: coarse)").matches === true;

// Tucked away or not: this device's, kept over a restart in the window's own
// storage (webdata.rs), and for this run where that is refused
const KEY = "monty-tucked";
// from this width on the panel leaves the page beside it to be seen
const WIDE = 900;
let tuckedNow = false;
const kept = {
  get() { try { return localStorage.getItem(KEY) === "1"; } catch { return tuckedNow; } },
  set(t) {
    tuckedNow = t;
    try { if (t) localStorage.setItem(KEY, "1"); else localStorage.removeItem(KEY); } catch { /* this run only */ }
  },
};

const part = (className, ...children) => el("span", { className, ariaHidden: "true" }, ...children);
const eye = () => part("m-eye", part("m-pupil"), part("m-lid"));

// what a press is meant for (a video's row of controls is one, its time too)
const CONTROL = ".ph-time, button, a[href], input, select, textarea, summary, label, [role=button], [role=menuitem], [role=slider], [role=tab]";
const scrolls = (e) => /auto|scroll/.test(getComputedStyle(e).overflowY) && e.scrollHeight > e.clientHeight + 1;

export function mount(invoke, where = () => ({ app: "", place: "", title: "", summary: "" }), off = () => [], can = () => []) {
  if (document.getElementById("monty")) return null;
  let st = empty();
  let open = false;
  // the message being answered; what comes for an earlier one is dropped
  let turn = 0;
  let tucked = false;
  const btn = el("button", { className: "m-btn", type: "button", ariaLabel: "Ask Monty", onclick: () => pressed() },
    part("m-mark"), part("m-eyes", eye(), eye()), part("m-o"), part("m-hat"), part("m-z", "z"));
  const arrow = el("button", { className: "m-arrow", type: "button", ariaLabel: "Hide Monty", onclick: (e) => tuck(!tucked, e.detail === 0) }, part("m-arrow-i"));
  const log = el("div", { className: "m-log", role: "log", ariaLive: "polite" });
  const input = el("input", { className: "m-in", type: "text", ariaLabel: "Message to Monty", placeholder: "Ask, or say where to go", autocomplete: "off", maxLength: 1000 });
  const chipEl = el("button", { className: "m-chip", type: "button", onclick: () => { chipEl.title = JSON.stringify(where()); } });
  const stop = el("button", { className: "m-x", type: "button", ariaLabel: "Close", onclick: () => toggle(false) }, icon("x"));
  const expand = el("button", { className: "m-x", type: "button", ariaLabel: "Open in the AI app", onclick: () => document.dispatchEvent(new CustomEvent("monty-expand", { detail: { chat: "monty" } })) }, icon("full"));
  // while he writes it is Stop; typed words send, and end what he was writing
  const sendBtn = el("button", { className: "m-send", type: "submit", text: "Send" });
  const button = () => { sendBtn.textContent = st.working && !input.value.trim() ? "Stop" : "Send"; };
  const panel = el("div", { className: "m-panel", role: "dialog", ariaLabel: "Monty", hidden: true },
    el("div", { className: "m-head" }, el("h2", { text: "Monty" }), expand, stop), chipEl, log,
    el("form", { className: "m-form", onsubmit: (e) => { e.preventDefault(); if (st.working && !input.value.trim()) { halt(); return; } send(input.value); input.value = ""; button(); } }, input, sendBtn));
  const root = el("div", { id: "monty" }, panel, arrow, btn);
  // the listeners on the window go with him at a lock
  const gone = new AbortController();
  const on = (target, kind, fn, more) => target.addEventListener(kind, fn, { passive: true, signal: gone.signal, ...more });

  function draw() {
    log.replaceChildren(...st.lines.map((l) => el("p", { className: `m-line m-${l.who}`, text: l.text })));
    if (st.saying.trim()) log.append(el("p", { className: "m-line m-monty", text: st.saying.trimStart() }));
    else if (st.working) log.append(el("p", { className: "m-line m-step", text: "Working…" }));
    for (const b of st.buttons) log.append(el("button", { className: "m-opt", type: "button", text: b.label, onclick: () => press(b.id) }));
    if (st.ask) {
      const a = st.ask;
      log.append(el("div", { className: "m-card" }, el("p", { text: a.text }),
        el("button", { className: "m-opt", type: "button", text: "Do it", onclick: () => answer(a.id, "approve") }),
        el("button", { className: "m-opt", type: "button", text: "Cancel", onclick: () => answer(a.id, "cancel") })));
    }
    for (const g of st.guides) {
      log.append(el("c-button", { label: `Guide: ${g.title}`, icon: "file", variant: "secondary", size: "small", onclick: () => {
        // in a narrow window the panel would lie over the guide
        if (innerWidth < WIDE) toggle(false);
        document.dispatchEvent(new CustomEvent("monty-guide", { detail: g.id }));
      } }));
    }
    // a tour shows the page, which the panel hides in a narrow window
    if (innerWidth >= WIDE) for (const t of st.tours) log.append(el("c-button", { label: label(t), variant: "secondary", size: "small", onclick: () => play(t) }));
    if (st.tour) {
      log.append(el("div", { className: "m-card m-tour" }, el("p", { text: st.tour.text }),
        el("c-button", { label: st.tour.last ? "Done" : "Next", size: "small", onclick: () => stopAt(st.tour?.at + 1) }),
        st.tour.last ? null : el("c-button", { label: "Stop tour", variant: "quiet", size: "small", onclick: endTour })));
    }
    if (st.noModel) {
      log.append(el("p", { className: "m-line m-step", text: "Monty answers from a box of yours with a model on it. None can answer now." }),
        el("c-button", { label: "Models on your boxes", variant: "secondary", size: "small", onclick: () => document.dispatchEvent(new CustomEvent("monty-models")) }));
    }
    const w = where();
    chipEl.textContent = chip(w.app, w.title, w.selected);
    log.scrollTop = log.scrollHeight;
    button();
  }

  async function call(action) {
    const mine = ++turn;
    try {
      const r = await invoke("monty", { action: { ...action, turn: mine } });
      if (mine !== turn) return;
      st = applyAll(st, r.events || []);
      if (st.go) { document.dispatchEvent(new CustomEvent("monty-go", { detail: st.go })); st = { ...st, go: null }; }
    } catch (e) {
      if (mine !== turn) return;
      st = { ...st, working: false, saying: "", lines: [...st.lines, { who: "monty", text: "That didn't work." }] };
    }
    draw();
  }
  function send(text) {
    const t = text.trim();
    if (!t) return;
    endTour();
    st = member(st, t);
    draw();
    call({ do: "send", text: t, state: where(), off: off(), can: can() });
    const mine = turn;
    const shows = offered(tours, t, where().app);
    if (shows.length) { st = guided(st, [], shows); draw(); }
    guides().then(([, bundle]) => {
      const found = helps(unpack(bundle), t);
      if (mine !== turn || !found.length) return;
      st = guided(st, found, shows);
      draw();
    }).catch(() => { /* the guides did not open: Docs says so where they are read */ });
  }
  // the words so far stay; the answer's own end comes back to `call`
  function halt() { invoke("monty", { action: { do: "stop" } }).catch(() => { /* it ends by itself */ }); }
  function press(id) { st = { ...st, buttons: [] }; call({ do: "press", id }); }
  function answer(id, choice) { st = { ...st, ask: null }; call({ do: "answer", ask_id: id, choice }); }

  // The tour being shown: one stop at a time, ended by its buttons, a
  // message, the panel's close or a lock
  let playing = null;
  let unring = () => {};
  function endTour() {
    unring();
    playing = null;
    if (!st.tour) return;
    st = { ...st, tour: null };
    draw();
  }
  function play(t) {
    playing = stops(t);
    // an answer still coming would open its own page in the middle of it
    if (st.working) { turn++; halt(); }
    st = { ...st, working: false, saying: "", noModel: false, tours: [], guides: [] };
    stopAt(0);
  }
  async function stopAt(n) {
    const mine = playing;
    unring();
    const s = mine?.[n];
    if (!s) { endTour(); return; }
    if (s.place) document.dispatchEvent(new CustomEvent("monty-go", { detail: { place: s.place, item: null } }));
    if (s.control) {
      // the page may still be coming; one that has no such control now is passed over
      let at = null;
      for (let i = 0; i < 40 && !at && playing === mine; i++) {
        at = findControl(document, s.control);
        if (!at?.getClientRects().length) { at = null; await new Promise((go) => setTimeout(go, 100)); }
      }
      if (playing !== mine) return;
      if (!at) { stopAt(n + 1); return; }
      const off = ring(root, at);
      const pressed = (e) => { if (s.press && at.contains(e.target)) stopAt(n + 1); };
      document.addEventListener("click", pressed, true);
      unring = () => { unring = () => {}; off(); document.removeEventListener("click", pressed, true); };
    }
    st = { ...st, tour: { at: n, text: s.text, last: n === mine.length - 1 } };
    draw();
  }

  function toggle(want = !open) {
    open = want;
    panel.hidden = !open;
    if (open) { still(); input.focus(); draw(); ready(); } else { btn.focus(); endTour(); st = applyAll(st, [{ t: "done" }]); call({ do: "close" }); }
  }
  root.addEventListener("keydown", (e) => { if (e.key === "Escape" && open) toggle(false); });

  input.addEventListener("input", button);
  on(window, "commonty-monty", (e) => {
    if (e.detail?.turn !== turn || !st.working) return;
    st = words(st, e.detail.text);
    draw();
  });

  let tours = [];
  // the box is made ready, and this page's own tour offered in an empty panel
  async function ready() {
    try {
      const r = await invoke("monty", { action: { do: "open", off: off(), can: can() } });
      tours = runnable(r?.tours ?? [], can());
    } catch { return; /* the first message says it */ }
    if (!open || st.lines.length) return;
    st = guided(st, [], here(tours, where().app));
    draw();
  }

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

  // The face: one decision a minute from the shell, no words. Now and then he
  // looks up a few seconds and his pupils follow the pointer; tucked, he peeks
  let lastInput = Date.now();
  for (const kind of ["pointerdown", "keydown", "pointermove", "wheel"]) on(window, kind, () => { lastInput = Date.now(); });
  let looking = 0;
  function dress(look, hat) {
    btn.dataset.face = look;
    if (hat) btn.dataset.hat = hat; else delete btn.dataset.hat;
  }
  function undress() { delete btn.dataset.face; delete btn.dataset.hat; }
  // the plain button again: the eyes first, then the hat
  function still() {
    if (!looking) return;
    clearTimeout(looking);
    looking = 0;
    root.classList.remove("m-look");
    btn.style.removeProperty("--px");
    btn.style.removeProperty("--py");
    setTimeout(() => { if (!looking && !root.classList.contains("m-peek")) undress(); }, 400);
  }
  function show(e, hat) {
    if (!e || reduced()) return;
    if (e.t === "peek") {
      if (!tucked) return;
      dress(e.look || "look", hat);
      root.classList.add("m-peek");
      return;
    }
    if (tucked || open) return;
    still();
    dress(e.t === "sleepy" ? "sleepy" : e.look || "look", hat);
    root.classList.add("m-look");
    looking = setTimeout(still, e.ms || 5000);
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
  async function tickFace() {
    const d = new Date();
    try {
      const r = await invoke("monty", { action: { do: "face", visible: !document.hidden, idle_s: Math.floor((Date.now() - lastInput) / 1000),
        panel_open: open, modal: Boolean(document.querySelector("dialog[open]")), other_app_front: !document.hasFocus(), form_focus: ["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName) && document.activeElement !== input,
        reduced_motion: reduced(), minute: d.getHours() * 60 + d.getMinutes(), month: d.getMonth() + 1, dom: d.getDate(), day: Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 86400000) } });
      // tucked in an earlier run: the shell counts to his peeks from now
      if (tucked && r.tucked === false) told(true);
      show(r.face, r.hat);
    } catch { /* locked */ }
  }
  // at every start with him tucked, two seconds
  put(kept.get(), 2000);
  document.body.append(root);
  place();
  const timer = setInterval(tickFace, 60000);
  tickFace();
  return { unmount() { clearInterval(timer); for (const t of [settle, changed, fresh, looking]) clearTimeout(t); changes.disconnect(); playing = null; unring(); gone.abort(); root.remove(); }, toggle, tuck };
}
