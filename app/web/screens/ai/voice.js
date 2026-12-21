// Voice mode (docs/design/ai.md, Voice): dark and full-bleed, the orb in the
// middle, what was heard and what is being said under it. The app hears and
// speaks on the device (Dictation's recogniser, the neural voice) and tells
// the page the real audio level, whose voice it is and the words
// ('commonty-voice' events); the page only draws. Offered once this device
// has voice (status.voice)
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { orb } from "./orb.js";

let running = null;

export const aiVoice = {
  frame: "app",
  service: "AI",
  search: false,
  render(p) {
    const canvas = el("canvas", { className: "ai-orb", role: "img", ariaLabel: "Voice" });
    const heard = el("div", { className: "ai-heard-you" });
    const said = el("div", { className: "ai-heard-said" });
    const who = el("button", { type: "button", className: "ai-voice-btn", text: "Listening" });
    const page = el("div", { className: "ai-voice" }, canvas, el("div", { className: "ai-heard" }, heard, said),
      el("div", { className: "ai-voice-bar" }, who,
        el("button", { type: "button", className: "ai-voice-end", text: "End", onclick: () => go("ai", p.chat ? { chat: p.chat } : {}) })));
    const onEvent = (e) => {
      const d = e.detail ?? {};
      running?.o.level(d.level ?? 0);
      if (d.speaking !== undefined) who.textContent = d.speaking ? "Speaking" : "Listening";
      if (d.heard !== undefined) heard.textContent = d.heard ? `You: ${d.heard}` : "";
      if (d.said !== undefined) said.textContent = d.said;
    };
    requestAnimationFrame(() => {
      running = { o: orb(canvas), onEvent };
      window.addEventListener("commonty-voice", onEvent);
      invoke("ai", { action: { do: "voice", on: true, chat: p.chat ?? null } }).catch(fail);
    });
    return page;
  },
  leave() {
    if (!running) return;
    running.o.stop();
    window.removeEventListener("commonty-voice", running.onEvent);
    running = null;
    invoke("ai", { action: { do: "voice", on: false } }).catch(() => {});
  },
};
