// A computer's terminal in the app (docs/design/terminal.md): what the
// command on its Connect panel would show in the person's own. It goes on
// while another page is open, until the person closes it, it ends, or a lock
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";

const ask = (action) => invoke("computers", { action });
const open = new Map(); // a computer's id -> its Session
// a paste goes in parts the app takes
const MOST = 512 * 1024;

class Session {
  constructor(id, name) {
    this.id = id;
    this.name = name;
    this.number = null;
    this.over = null; // why it is over, in words
    this.typed = [];
    this.taking = this.again = this.sending = false;
    this.place = el("div", { className: "cp-term" });
    this.said = el("p", { className: "cp-term-over", role: "status", hidden: true });
  }

  // when its place is on the page, so it starts at the size it has there
  async start() {
    try {
      const { Terminal } = await import("../../shared/terminal/view.js");
      if (open.get(this.id) !== this) return;
      this.view = new Terminal({ label: `${this.name}: terminal`, send: (b) => { this.typed.push(b); this.type(); },
        resized: (cols, rows) => { if (this.number !== null && !this.over) this.tell({ do: "terminalSize", cols, rows }); } });
      this.place.replaceChildren(this.view.el);
      this.view.fit();
      const { cols, rows } = this.view.reader;
      const { terminal } = await ask({ do: "terminalHere", id: this.id, cols, rows });
      if (open.get(this.id) !== this) { ask({ do: "terminalClose", terminal }).catch(fail); return; }
      this.number = terminal;
      const now = this.view.reader;
      if (now.cols !== cols || now.rows !== rows) this.tell({ do: "terminalSize", cols: now.cols, rows: now.rows });
      this.view.focus();
      this.type();
      this.take();
    } catch (e) { this.end(`Could not open a terminal: ${e}`); }
  }

  tell(action) { ask({ ...action, terminal: this.number }).catch((e) => { if (!this.over) fail(e); }); }

  // one after the other, as the app may answer two calls in any order
  async type() {
    if (this.sending || this.number === null || this.over) return;
    this.sending = true;
    try {
      while (this.typed.length && !this.over) {
        const all = new Uint8Array(await new Blob(this.typed.splice(0)).arrayBuffer());
        for (let i = 0; i < all.length; i += MOST) await ask({ do: "terminalType", terminal: this.number, data: base64(all.subarray(i, i + MOST)) });
      }
    } catch (e) { if (!this.over) fail(e); }
    this.sending = false;
  }

  // what it printed, until there is no more: the program waits for the page
  async take() {
    if (this.number === null || this.over) return;
    if (this.taking) { this.again = true; return; }
    this.taking = true;
    try {
      do {
        this.again = false;
        const { data, ended } = await ask({ do: "terminalTake", terminal: this.number });
        if (data) { await this.view.write(Uint8Array.from(atob(data), (c) => c.charCodeAt(0))); this.again = true; }
        if (ended !== null) { this.end(ended === 0 ? "The connection was closed" : "The connection ended"); break; }
      } while (this.again && !this.over);
    } catch (e) { if (!this.over) this.end(String(e)); }
    this.taking = false;
  }

  end(why) {
    this.over = why;
    this.said.textContent = why;
    this.said.hidden = false;
    if (this.number !== null) ask({ do: "terminalClose", terminal: this.number }).catch(fail);
  }

  close() {
    open.delete(this.id);
    if (!this.over && this.number !== null) ask({ do: "terminalClose", terminal: this.number }).catch(fail);
    this.over ??= "closed";
    this.view?.close();
  }
}

function base64(bytes) {
  let s = "";
  for (let i = 0; i < bytes.length; i += 8192) s += String.fromCharCode(...bytes.subarray(i, i + 8192));
  return btoa(s);
}

window.addEventListener("commonty-changed", (e) => { if (e.detail?.services?.includes("computers-terminal")) for (const s of open.values()) s.take(); });
// the app has ended them itself: what they showed goes too
export function forgetSession() {
  for (const s of open.values()) { s.over = "locked"; s.view?.close(); s.place.replaceChildren(); }
  open.clear();
}
window.addEventListener("commonty-locked", forgetSession);

export const computerTerminal = {
  frame: "app",
  service: "Computers",
  search: false,
  changed() { /* nothing here is read again: the terminal draws itself */ },
  render({ id, name }) {
    let s = open.get(id);
    if (s?.over) { s.close(); s = null; }
    const old = Boolean(s);
    if (!s) { s = new Session(id, name); open.set(id, s); }
    const back = () => go("computer", { id });
    const root = el("div", { className: "cp-page cp-terminal" },
      el("div", { className: "cp-term-head" },
        el("c-button", { variant: "secondary", size: "tiny", icon: "back", label: name, onclick: back }),
        el("c-button", { variant: "secondary", size: "tiny", label: "Close terminal", onclick: () => { s.close(); back(); } })),
      s.place, s.said);
    queueMicrotask(() => { if (old) s.view?.focus(); else s.start(); });
    return root;
  },
};
