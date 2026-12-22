"use strict";

// The corner: a round button in every app once unlocked, a small panel that
// continues the conversation, the face's eyes, hats and tuck. The window runs
// only its own code and asks the shell for words and button ids (docs/design/
// monty.md). Text from Monty is drawn with textContent only.

import { el } from "../kit/dom.js";
import { empty, member, applyAll, chip } from "./model.js";

const NS = "http://www.w3.org/2000/svg";
const reduced = () => window.matchMedia?.("(prefers-reduced-motion: reduce)").matches === true;
const touch = () => window.matchMedia?.("(pointer: coarse)").matches === true;

function svg(tag, attrs = {}, ...kids) {
  const e = document.createElementNS(NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, v);
  e.append(...kids);
  return e;
}

// the chat mark is the mouth; eyes are drawn over it by face events
function face() {
  const eyes = svg("g", { class: "m-eyes", hidden: "" },
    svg("circle", { class: "m-eye m-l", cx: 14, cy: 15, r: 3.2 }),
    svg("circle", { class: "m-eye m-r", cx: 26, cy: 15, r: 3.2 }));
  const z = svg("text", { class: "m-z", x: 30, y: 10, hidden: "" }, "z");
  const hat = svg("path", { class: "m-hat", d: "M8 10 L20 -2 L32 10 Z", hidden: "" });
  const root = svg("svg", { viewBox: "-2 -6 44 50", width: 44, height: 50, "aria-hidden": "true" },
    svg("path", { class: "m-mark", d: "M6 8h28a4 4 0 0 1 4 4v14a4 4 0 0 1-4 4H20l-8 7v-7H6a4 4 0 0 1-4-4V12a4 4 0 0 1 4-4z" }),
    eyes, z, hat);
  return { root, eyes, z, hat };
}

export function mount(invoke, where = () => ({ app: "", place: "", title: "", summary: "" })) {
  if (document.getElementById("monty")) return null;
  let st = empty();
  let open = false;
  let tucked = false;
  const f = face();
  const btn = el("button", { className: "m-btn", type: "button", ariaLabel: "Ask Monty", onclick: () => toggle() }, f.root);
  const arrow = el("button", { className: "m-arrow", type: "button", ariaLabel: "Hide Monty", onclick: () => tuck(!tucked) }, el("span", { className: "m-arrow-i", text: "›" }));
  arrow.style.opacity = touch() ? "0.7" : "";
  const log = el("div", { className: "m-log", role: "log", ariaLive: "polite" });
  const input = el("input", { className: "m-in", type: "text", ariaLabel: "Message to Monty", autocomplete: "off", maxLength: 1000 });
  const chipEl = el("button", { className: "m-chip", type: "button", onclick: () => { chipEl.title = JSON.stringify(where()); } });
  const stop = el("button", { className: "m-x", type: "button", ariaLabel: "Close", text: "×", onclick: () => toggle(false) });
  const expand = el("button", { className: "m-x", type: "button", ariaLabel: "Open in the AI app", text: "⤢", onclick: () => document.dispatchEvent(new CustomEvent("monty-expand", { detail: { chat: "monty" } })) });
  const panel = el("div", { className: "m-panel", role: "dialog", ariaLabel: "Monty", hidden: true },
    el("div", { className: "m-head" }, chipEl, expand, stop), log,
    el("form", { className: "m-form", onsubmit: (e) => { e.preventDefault(); send(input.value); input.value = ""; } }, input));
  const root = el("div", { id: "monty" }, panel, arrow, btn);
  document.body.append(root);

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
    call({ do: "send", text: t, state: where() });
  }
  function press(id) { st = { ...st, buttons: [] }; call({ do: "press", id }); }
  function answer(id, choice) { st = { ...st, ask: null }; call({ do: "answer", ask_id: id, choice }); }

  function toggle(want = !open) {
    open = want;
    panel.hidden = !open;
    if (open) { input.focus(); draw(); } else { btn.focus(); call({ do: "close" }); }
  }
  root.addEventListener("keydown", (e) => { if (e.key === "Escape" && open) toggle(false); });

  async function tuck(t) {
    tucked = t;
    root.classList.toggle("m-tucked", t);
    arrow.ariaLabel = t ? "Show Monty" : "Hide Monty";
    try { await invoke("monty", { action: { do: t ? "tuck" : "untuck" } }); } catch { /* the face still moves */ }
  }

  // the face: one decision a minute from the shell, shown as classes, no words
  let lastInput = Date.now();
  for (const ev of ["pointerdown", "keydown", "pointermove"]) window.addEventListener(ev, () => { lastInput = Date.now(); }, { passive: true });
  function show(e) {
    if (!e) return;
    if (e.t === "peek") {
      root.classList.add("m-peek");
      setTimeout(() => root.classList.remove("m-peek"), e.ms);
      return;
    }
    f.eyes.hidden = e.t !== "eyes" && e.t !== "sleepy";
    f.z.hidden = !(e.t === "sleepy" && e.z);
    f.eyes.dataset.look = e.look || "sleepy";
    f.eyes.dataset.follow = e.follow ? "1" : "";
    btn.classList.toggle("m-sleepy", e.t === "sleepy");
    if (e.t === "eyes") setTimeout(() => { f.eyes.hidden = true; }, e.ms);
  }
  const follow = (ev) => {
    if (f.eyes.dataset.follow !== "1") return;
    const r = btn.getBoundingClientRect();
    const dx = Math.max(-1, Math.min(1, (ev.clientX - (r.left + r.width / 2)) / 200));
    const dy = Math.max(-1, Math.min(1, (ev.clientY - (r.top + r.height / 2)) / 200));
    f.eyes.style.transform = `translate(${dx * 2}px, ${dy * 2}px)`;
  };
  window.addEventListener("pointermove", follow, { passive: true });
  async function tickFace() {
    const d = new Date();
    try {
      const r = await invoke("monty", { action: { do: "face", visible: !document.hidden, idle_s: Math.floor((Date.now() - lastInput) / 1000),
        panel_open: open, modal: Boolean(document.querySelector("dialog[open]")), form_focus: ["INPUT", "TEXTAREA"].includes(document.activeElement?.tagName) && document.activeElement !== input,
        reduced_motion: reduced(), minute: d.getHours() * 60 + d.getMinutes(), month: d.getMonth() + 1, dom: d.getDate(), day: Math.floor((d.getTime() - d.getTimezoneOffset() * 60000) / 86400000) } });
      f.hat.hidden = !r.hat;
      if (r.hat) f.hat.dataset.hat = r.hat;
      show(r.face);
    } catch { /* locked */ }
  }
  const timer = setInterval(tickFace, 60000);
  tickFace();
  return { unmount() { clearInterval(timer); root.remove(); }, toggle, tuck };
}
