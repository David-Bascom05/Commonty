"use strict";

// The corner: a round button in every app once unlocked, a small panel that
// continues the conversation, the face's eyes, hats and tuck. The window runs
// only its own code and asks the shell for words and button ids (docs/design/
// monty.md). Text from Monty is drawn with textContent only.

import { el } from "../kit/dom.js";
import { empty, member, words, guided, applyAll, asked, chip, failed } from "./model.js";
import { out, watch, wears } from "./corner.js";
import { barEnds } from "./bar.js";
import { helps } from "./help.js";
import { guides } from "../screens/docs/stub.js";
import { unpack } from "../screens/docs/guide.js";
import { able, asks, card, run } from "./does.js";
import { runnable, stops, label, here as toursHere, offered, ring } from "./tours.js";
import { findControl } from "../kit/monty.js";
import { own } from "./own.js";

const reduced = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;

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

// the counters of his looks and peeks, the shell's own, kept the same way
const COUNTS = "monty-face";
const counts = {
  get() { try { return JSON.parse(localStorage.getItem(COUNTS)); } catch { return null; } },
  set(k) { try { localStorage.setItem(COUNTS, JSON.stringify(k)); } catch { /* this run only */ } },
};

const part = (className, ...children) => el("span", { className, ariaHidden: "true" }, ...children);
const eye = () => part("m-eye", part("m-pupil"), part("m-lid"));

// `speak` makes the button that speaks into a field (screens/dictation/talk.js)
export function mount(invoke, where = () => ({ app: "", place: "", title: "", summary: "" }), off = () => [], can = () => [], page = () => "", minds = null, has = () => ({ on: () => false }), speak = () => null, isOpen = () => false) {
  if (document.getElementById("monty")) return null;
  asks(invoke);
  let st = empty();
  let open = false;
  // the message being answered; what comes for an earlier one is dropped
  let turn = 0;
  let tucked = false;
  const btn = el("button", { className: "m-btn", type: "button", ariaLabel: "Ask Monty", onclick: () => pressed() },
    part("m-mark"), part("m-eyes", eye(), eye()), part("m-o"), part("m-wand"), part("m-hat"), part("m-z", "z"));
  const arrow = el("button", { className: "m-arrow", type: "button", ariaLabel: "Hide Monty", onclick: (e) => tuck(!tucked, e.detail === 0) }, part("m-arrow-i"));
  // the way to the setting of who answers
  const withEl = el("c-button", { className: "m-with", label: "", variant: "quiet", size: "small", hidden: true, onclick: () => document.dispatchEvent(new CustomEvent("monty-models")) });
  const log = el("div", { className: "m-log", role: "log", ariaLive: "polite" });
  const input = el("input", { className: "m-in", type: "text", ariaLabel: "Message to Monty", placeholder: "Ask, or say where to go", autocomplete: "off", maxLength: 1000 });
  let who = null;
  // a company is told the open app's name alone, and not Passwords'
  const sees = () => { const app = page(); return who?.away ? { app: app === "Passwords" ? "" : app, title: app } : where(); };
  const chipEl = el("button", { className: "m-chip", type: "button", onclick: () => { chipEl.title = JSON.stringify(sees()); } });
  const stop = el("c-iconbutton", { className: "m-x", icon: "x", label: "Close", size: "small", onclick: () => toggle(false) });
  const expand = el("c-iconbutton", { className: "m-x", icon: "full", label: "Open in the AI app", size: "small", onclick: () => document.dispatchEvent(new CustomEvent("monty-expand", { detail: { chat: "monty" } })) });
  // while he writes it is Stop; typed words send, and end what he was writing
  const sendBtn = el("c-button", { type: "submit", label: "Send", size: "small" });
  const button = () => { sendBtn.label = st.working && !input.value.trim() ? "Stop" : "Send"; };
  const panel = el("div", { className: "m-panel", role: "dialog", ariaLabel: "Monty", hidden: true },
    el("div", { className: "m-head" }, el("h2", { text: "Monty" }), expand, stop), chipEl, withEl, log,
    el("form", { className: "m-form", onsubmit: (e) => { e.preventDefault(); if (st.working && !input.value.trim()) { halt(); return; } send(input.value); input.value = ""; button(); } }, input, speak(input), sendBtn));
  const root = el("div", { id: "monty" }, panel, arrow, btn);
  // the listeners on the window go with him at a lock
  const gone = new AbortController();
  const on = (target, kind, fn, more) => target.addEventListener(kind, fn, { passive: true, signal: gone.signal, ...more });

  function draw() {
    log.replaceChildren(...st.lines.map((l) => el("p", { className: `m-line m-${l.who}`, text: l.text })));
    if (st.saying.trim()) log.append(el("p", { className: "m-line m-monty", text: st.saying.trimStart() }));
    else if (st.working) log.append(el("p", { className: "m-line m-step", text: "Working…" }));
    for (const b of st.buttons) log.append(el("c-button", { className: "m-opt", label: b.label, variant: "secondary", size: "small", onclick: () => press(b.id) }));
    if (st.ask) {
      const a = st.ask;
      if (offer?.id !== a.id) offer = offering(a);
      log.append(offer.el);
    }
    if (st.open) log.append(el("c-button", { label: "Open", variant: "secondary", size: "small", onclick: () => lead(st.open) }));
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
      log.append(el("p", { className: "m-line m-step", text: "Monty answers with a model on this device or on a box of yours. None can answer now." }),
        el("c-button", { label: "Choose a model", variant: "secondary", size: "small", onclick: () => document.dispatchEvent(new CustomEvent("monty-models")) }));
    }
    for (const o of st.others) log.append(el("c-button", { label: `Ask ${o.label}`, variant: "secondary", size: "small", onclick: () => instead(o) }));
    if (st.others.length) log.append(el("c-button", { label: "Choose a model", variant: "quiet", size: "small", onclick: () => document.dispatchEvent(new CustomEvent("monty-models")) }));
    withEl.update({ label: `Answers with ${who?.name ?? ""}` });
    withEl.hidden = !who?.name;
    const w = sees();
    chipEl.textContent = chip(w.app, w.title, w.selected);
    chipEl.hidden = !w.app;
    log.scrollTop = log.scrollHeight;
    button();
  }

  // the card of what he would do, made once: a choice on it stays as the panel is drawn again
  let offer = null;
  function offering(a) {
    const c = card(a.action, a.args, has().on), no = el("c-button", { label: "Cancel", variant: "quiet", size: "small", onclick: () => answer(a.id, "cancel") });
    if (!c) return { id: a.id, el: el("div", { className: "m-card" }, el("p", { text: a.action ? "That can't be done here." : a.text }), no) };
    const yes = el("c-button", { label: c.button, size: "small", disabled: Boolean(c.pick), onclick: () => answer(a.id, "approve") });
    const choice = c.pick ? el("div", { className: "m-pick" }) : null;
    const mine = { id: a.id, a, c, picked: null, el: el("div", { className: "m-card m-does", role: "group", ariaLabel: c.title }, el("b", { text: c.title }), ...c.lines.map((t) => el("p", { text: t })),
      c.body ? el("pre", { className: "m-text", tabIndex: 0, text: c.body }) : null, choice, yes, no) };
    c.pick?.().then(({ label, options, value }) => {
      mine.picked = value;
      choice.append(el("c-select", { label, options, value, size: "small", onchange: (e) => { mine.picked = e.detail; } }));
      yes.disabled = false;
      // the buttons under it stay in sight
      if (offer === mine) log.scrollTop = log.scrollHeight;
    }).catch((e) => choice.append(el("p", { text: String(e?.message ?? e) })));
    return mine;
  }
  // in a narrow window the panel would lie over it
  function lead([screen, params]) { if (innerWidth < WIDE) toggle(false); document.dispatchEvent(new CustomEvent("monty-open", { detail: { screen, params } })); }
  // the member said yes: what the card said, and nothing else
  async function done(action, of) {
    let end = { text: "That didn't work." }, ok = false;
    try { if (of?.a?.action === action) { end = await run(action, of.a.args, of.c, of.picked); ok = true; } } catch (e) { end = { text: String(e?.message ?? e) }; }
    // he may say that it is done from here on, and not before
    if (of) await invoke("monty", { action: { do: "did", ask_id: of.id, ok } }).catch(() => { /* locked meanwhile: the conversation is gone */ });
    st = { ...st, lines: end.text ? [...st.lines, { who: "monty", text: end.text }] : st.lines, open: end.open ?? null, working: false };
    draw();
    if (end.go) lead(end.go);
  }

  async function call(action) {
    const mine = ++turn;
    try {
      const r = await invoke("monty", { action: { ...action, turn: mine } });
      if (mine !== turn) return;
      st = applyAll(st, r.events || []);
      if (r.why) {
        st = failed(st, r.why, []);
        const others = await minds?.others(who?.value ?? null).catch(() => []) ?? []; // his line stands, with the way to the setting
        if (mine !== turn) return;
        st = { ...st, others };
      }
      if (st.execute) { const what = st.execute; st = { ...st, execute: null, working: true }; draw(); await done(what, offer); return; }
      if (st.go) { document.dispatchEvent(new CustomEvent("monty-go", { detail: st.go })); st = { ...st, go: null }; }
    } catch (e) {
      if (mine !== turn) return;
      st = { ...st, working: false, saying: "", lines: [...st.lines, { who: "monty", text: "That didn't work." }] };
    }
    draw();
  }
  // whoever is asked now, and what a company gets is said before it gets it
  let last = "", nth = 0, preparing = false;
  async function begin(t) {
    const mine = ++turn;
    preparing = true;
    let told = [];
    try {
      who = (await invoke("monty", { action: { do: "who" } })).who ?? null;
      if (who?.away) told = [...unpack((await guides())[1]).values()].map(({ id, title, description }) => ({ id, title, description }));
    } catch { /* the message says what is wrong */ }
    if (mine !== turn) return;
    preparing = false;
    if (who) st = asked(st, who);
    draw();
    call({ do: "send", text: t, state: where(), page: page(), guides: told, off: off(), can: can(), does: who?.away ? able(...Object.values(has())) : [] });
  }
  // another one, by the person's press: his from now on
  async function instead(o) {
    st = { ...st, others: [], working: true };
    draw();
    try { await minds.use(o); } catch (e) { st = failed(st, String(e?.message ?? e), st.others); draw(); return; }
    begin(last);
  }
  function send(text) {
    const t = text.trim();
    if (!t) return;
    endTour();
    last = t;
    st = member(st, t);
    draw();
    begin(t);
    const mine = ++nth;
    const shows = offered(tours, t, where().app);
    if (shows.length) { st = guided(st, [], shows); draw(); }
    guides().then(([, bundle]) => {
      const found = helps(unpack(bundle), t);
      if (mine !== nth || !found.length || st.guides.length || st.tour) return;
      st = guided(st, found, shows);
      draw();
    }).catch(() => { /* the guides did not open: Docs says so where they are read */ });
  }
  // the words so far stay; the answer's own end comes back to `call`
  function halt() {
    // not asked of anyone yet
    if (preparing) { turn++; preparing = false; st = applyAll(st, [{ t: "done" }]); draw(); return; }
    invoke("monty", { action: { do: "stop" } }).catch(() => { /* it ends by itself */ }); }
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
    if (open) { mania.end(); still(); input.focus(); draw(); ready(); } else { btn.focus(); endTour(); st = applyAll(st, [{ t: "done" }]); call({ do: "close" }); }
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
      who = r?.who ?? null;
    } catch { return; /* the first message says it */ }
    if (!open || st.lines.length) return;
    st = guided(st, [], toursHere(tours, where().app));
    draw();
  }

  // Out he is always in the same place: the page makes room (corner.js).
  // Tucked he is off the window; the strip at the edge, where he was, is the
  // way back. Neither it nor a press on him as he peeks opens the panel
  function pressed() { if (tucked) tuck(false); else toggle(); }
  let fresh = 0;
  // the bar of the page he stands on ends above him
  const bar = barEnds(root, on, () => tucked);
  function put(t, ms = 6000) {
    tucked = t;
    mania?.end();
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
    came = performance.now();
    out(!t);
    bar.look();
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
  function wear(hat) { if (hat) btn.dataset.hat = hat; else delete btn.dataset.hat; wears(Boolean(hat)); }
  // the plain button again
  function still() {
    if (!looking) return;
    clearTimeout(looking);
    looking = 0;
    root.classList.remove("m-look", "m-scene", "m-up", "m-bar");
    root.querySelector(".m-sparks")?.remove();
    btn.style.removeProperty("--px");
    btn.style.removeProperty("--py");
    setTimeout(() => { if (!looking && !root.classList.contains("m-peek")) undress(); }, 400);
  }
  // He makes the page give way (corner.js): a button floats up at a flick of
  // his wand, a bar is shoved aside; the whole scene, or only its last bit
  let came = 0;
  let mania = null;
  function pushes(kind, whole) {
    if (tucked || open) return;
    mania?.end();
    if (looking) still();
    root.style.setProperty("--m-from", performance.now() - came > 200 ? "none" : "translateX(110px)");
    root.classList.add(`m-${kind}`);
    if (!whole) { looking = setTimeout(still, kind === "up" ? 550 : 400); return; }
    root.classList.add("m-scene", "m-look");
    dress(kind === "up" ? "wonder" : "grumpy");
    if (kind === "up") root.append(el("div", { className: "m-sparks", ariaHidden: "true" }, ...Array.from({ length: 6 }, () => el("i"))));
    looking = setTimeout(() => { dress("happy"); looking = setTimeout(still, 350); }, kind === "up" ? 1080 : 600);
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
    if (tucked || open || looking || mania.playing || busy()) return false;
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
    if (!looking || mania.playing) return;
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
  const today = () => { const d = new Date(); return Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 86400000); };
  async function tickFace(first) {
    mania.tick(here());
    if (looking || (!first && !here())) return;
    const d = new Date();
    try {
      const r = await invoke("monty", { action: { do: "face", visible: !document.hidden, idle_s: Math.floor((Date.now() - lastInput) / 1000),
        panel_open: open, modal: busy(), other_app_front: !document.hasFocus(), form_focus: Date.now() - lastTyped < 5000, kept: counts.get(),
        reduced_motion: reduced(), minute: d.getHours() * 60 + d.getMinutes(), month: d.getMonth() + 1, dom: d.getDate(), day: today() } });
      if (r.kept) counts.set(r.kept);
      // the shell counts to his peeks from when he was tucked
      if (r.tucked !== undefined && tucked !== r.tucked) told(tucked);
      wear(r.hat);
      if (show(r.face)) counts.set((await invoke("monty", { action: { do: "shown" } })).kept);
    } catch { /* locked */ }
  }
  // what he makes himself: a scene only where nothing of his own, a dialog or somebody typing is in its way
  mania = own({ root, btn, invoke, isOpen, reduced, idle: () => Date.now() - lastInput, days: today,
    can: (under) => (tucked ? "Monty is hidden. Bring him out first." : open ? "His panel is open." : (looking && !under) || root.classList.contains("m-scene") || busy() || (!under && Date.now() - lastTyped < 5000) ? "He is busy just now." : ""),
    still: () => { root.classList.remove("m-look"); undress(); } });
  // from Settings, Monty: { play: a thing } or { write: true }, with `done(why)`; or the wardrobe changed
  on(document, "monty-own", ({ detail: d }) => { if (d?.play) mania.show(d.play).then(d.done, (e) => d.done(String(e?.message ?? e))); else if (d?.write) mania.write().then(d.done); else mania.load(); });
  on(window, "commonty-changed", (e) => { if (e.detail?.services?.includes("ai")) mania.load(); });
  // at every start with him tucked, two seconds
  put(kept.get(), 2000);
  document.body.append(root);
  watch(on, pushes);
  bar.look();
  const timer = setInterval(tickFace, 5000);
  tickFace(true);
  return { unmount() { clearInterval(timer); mania.unmount(); for (const t of [fresh, looking]) clearTimeout(t); out(false); bar.stop(); playing = null; unring(); gone.abort(); root.remove(); }, toggle, tuck };
}
