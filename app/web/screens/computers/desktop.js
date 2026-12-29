// A computer's desktop in the app (app/computers/src/desktop.rs): installed
// there at the person's word, and its screen drawn by noVNC. Leaving the page
// closes the screen; what runs on the desktop goes on
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail, toast } from "../../app.js";

const ask = (action) => invoke("computers", { action });
let shown = null; // the Screen on the page

/** What noVNC takes in a WebSocket's place: the app's own calls, by the screen's number */
class Way {
  onopen = null;
  onmessage = null;
  onclose = null;
  onerror = null;

  constructor(number) {
    this.number = number;
    this.binaryType = "arraybuffer";
    this.protocol = "";
    this.readyState = "open";
    this.typed = [];
    this.sending = this.taking = this.again = false;
    this.why = null;
  }

  send(data) {
    this.typed.push(new Uint8Array(data.buffer ?? data, data.byteOffset ?? 0, data.byteLength).slice());
    this.type();
  }

  // one after the other, as the app may answer two calls in any order
  async type() {
    if (this.sending) return;
    this.sending = true;
    try {
      while (this.typed.length && this.readyState === "open") {
        const all = new Uint8Array(await new Blob(this.typed.splice(0)).arrayBuffer());
        for (let i = 0; i < all.length; i += 512 * 1024) await ask({ do: "terminalType", terminal: this.number, data: base64(all.subarray(i, i + 512 * 1024)) });
      }
    } catch (e) { this.over(String(e)); }
    this.sending = false;
  }

  // what it sent, until there is no more: the computer waits for the page
  async take() {
    if (this.taking) { this.again = true; return; }
    this.taking = true;
    try {
      do {
        this.again = false;
        const { data, ended, why } = await ask({ do: "terminalTake", terminal: this.number });
        if (this.readyState !== "open") break;
        if (data) { this.onmessage?.({ data: Uint8Array.from(atob(data), (c) => c.charCodeAt(0)).buffer }); this.again = true; }
        if (ended !== null) this.over(ended === 0 ? "The desktop was closed" : why || "The connection ended");
      } while (this.again && this.readyState === "open");
    } catch (e) { this.over(String(e)); }
    this.taking = false;
  }

  over(why) {
    if (this.readyState !== "open") return;
    this.why = why;
    this.close();
  }

  close() {
    if (this.readyState !== "open") return;
    this.readyState = "closed";
    this.typed = [];
    ask({ do: "terminalClose", terminal: this.number }).catch(() => { /* a lock has ended it already */ });
    // told afterwards, as a WebSocket does: noVNC is in the middle of it now
    setTimeout(() => this.onclose?.({ code: 1000, reason: "" }));
  }
}

function base64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 8192) s += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(s);
}

class Screen {
  constructor(id, name) {
    this.id = id;
    this.name = name;
    this.gone = false;
    this.timer = 0;
    this.copied = ""; // what was copied there last
    this.place = el("div", { className: "cp-desk" });
    this.paste = el("c-button", { variant: "secondary", size: "tiny", label: "Paste text", hidden: true, onclick: () => this.give() });
    this.copy = el("c-button", { variant: "secondary", size: "tiny", label: "Copy text", hidden: true, onclick: () => this.get() });
    this.whole = el("c-button", { variant: "secondary", size: "tiny", label: "Full screen", hidden: true, onclick: () => this.place.requestFullscreen().catch(fail) });
    this.end = el("c-button", { variant: "secondary", size: "tiny", label: "End desktop", hidden: true, onclick: () => this.askEnd() });
  }

  say(...what) {
    this.paste.hidden = this.copy.hidden = this.whole.hidden = this.end.hidden = true;
    this.place.replaceChildren(el("div", { className: "cp-desk-say", role: "status" }, ...what));
  }

  busy(text) { this.say(el("span", { className: "c-spin", ariaHidden: "true" }), el("p", { text })); }

  wrong(e, again) { this.say(el("c-notice", { tone: "warn", failure: e }), el("c-button", { label: "Try again", onclick: again })); }

  async look() {
    clearTimeout(this.timer);
    let v;
    try { v = await ask({ do: "desktop", id: this.id }); } catch (e) { if (!this.gone) this.wrong(e, () => { this.busy("Connecting…"); this.look(); }); return; }
    this.is(v);
  }

  is({ state, why }) {
    if (this.gone) return;
    if (state === "ready") { this.open(); return; }
    if (state === "installing") {
      this.busy("Installing the desktop. It takes a few minutes, and goes on if you leave.");
      this.timer = setTimeout(() => this.look(), 4000);
      return;
    }
    const b = el("c-button", { label: state === "failed" ? "Try again" : "Install desktop", variant: "primary", onclick: () => this.install() });
    this.say(state === "failed" ? el("c-notice", { tone: "warn", text: `The desktop could not be installed: ${why}` })
      : el("p", { text: `${this.name} has no desktop yet. It takes about 1 GB of its disk.` }), b);
  }

  async install() {
    this.busy("Installing the desktop…");
    try { this.is(await ask({ do: "desktopInstall", id: this.id })); } catch (e) { if (!this.gone) this.wrong(e, () => this.install()); }
  }

  async open() {
    this.busy("Opening the desktop…");
    try {
      const [{ default: RFB }, { terminal }] = await Promise.all([import("../../vendor/novnc/core/rfb.js"), ask({ do: "desktopOpen", id: this.id })]);
      if (this.gone) { ask({ do: "terminalClose", terminal }).catch(() => { /* a lock has ended it already */ }); return; }
      const way = this.way = new Way(terminal);
      this.place.replaceChildren();
      const r = this.rfb = new RFB(this.place, way, { shared: true });
      r.scaleViewport = true;
      r.resizeSession = true;
      r.background = "transparent";
      r.addEventListener("connect", () => { this.paste.hidden = this.whole.hidden = this.end.hidden = false; r.focus(); });
      r.addEventListener("clipboard", (e) => { this.copied = e.detail.text; this.copy.hidden = !this.copied; });
      r.addEventListener("disconnect", () => {
        this.rfb = null;
        if (!this.gone) this.wrong(way.why ?? "The connection ended", () => this.open());
      });
      way.take();
    } catch (e) { if (!this.gone) this.wrong(e, () => this.open()); }
  }

  // only at the person's word, either way: whatever runs there may read and
  // write its clipboard, and this device's holds more than what is for it
  async give() {
    let text;
    try { text = await navigator.clipboard.readText(); } catch { fail("Could not read this device's clipboard"); return; }
    if (!text) { toast("Nothing is copied"); return; }
    this.rfb?.clipboardPasteFrom(text);
    this.rfb?.focus();
    toast(`On ${this.name}'s clipboard: paste it there`);
  }

  get() { navigator.clipboard.writeText(this.copied).then(() => toast("Copied"), () => fail("Could not copy")); }

  askEnd() {
    confirmPopup({ title: "End desktop?", yes: "End desktop", text: `Every program open on ${this.name}'s desktop closes, and what is not saved there is lost.`,
      onyes: () => ask({ do: "desktopEnd", id: this.id }).then(() => go("computer", { id: this.id }), (e) => { fail(e); throw e; }) });
  }

  close() {
    this.gone = true;
    clearTimeout(this.timer);
    this.copied = "";
    this.rfb?.disconnect();
    this.way?.close();
    this.place.replaceChildren();
  }
}

window.addEventListener("commonty-changed", (e) => { if (e.detail?.services?.includes("computers-terminal")) shown?.way?.take(); });
export function forgetScreen() {
  shown?.close();
  shown = null;
}
window.addEventListener("commonty-locked", forgetScreen);

export const computerDesktop = {
  frame: "app",
  service: "Computers",
  search: false,
  changed() { /* nothing here is read again: the screen draws itself */ },
  render({ id, name }) {
    forgetScreen();
    const s = shown = new Screen(id, name);
    s.busy("Connecting…");
    queueMicrotask(() => s.look());
    return el("div", { className: "cp-page cp-terminal" },
      el("div", { className: "cp-term-head" },
        el("c-button", { variant: "secondary", size: "tiny", icon: "back", label: name, onclick: () => go("computer", { id }) }),
        el("span", { className: "cp-desk-acts" }, s.copy, s.paste, s.whole, s.end)),
      s.place);
  },
  leave() { forgetScreen(); },
};
