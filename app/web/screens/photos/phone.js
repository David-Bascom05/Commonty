// Backup from this phone (photos_phone.rs): whether new photos go up by
// themselves, from which of the gallery's folders, and when
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/toggle.js";

export const onPhone = () => /Android/.test(navigator.userAgent);

// Whether Photos has its phone's pages: a narrow screen used by finger, upright
// or on its side. Said here alone. A computer's window, however narrow, has the
// desktop's (docs/design/photos.md, The editor on a phone)
export const phonePages = matchMedia("(pointer: coarse) and (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)");

// `ask(what, more)` asks the device's part; the parts of the card, `start`
// when the app is ready, `leave` when the page is left
export function phoneBackup({ ask, fail }) {
  const body = el("div", { className: "ph-phone" });
  let again = 0, left = false, was = "";
  const set = (more) => get("backupSet", more);
  const line = (label, on, change, note) => el("div", { className: "ph-line" },
    el("span", { text: label }), note ? el("small", { className: "ph-status", text: note }) : null,
    el("c-toggle", { label, checked: on, onchange: (e) => change(e.detail) }));
  const waits = (b) => (b.there >= b.total ? "" : b.waits === "wifi" ? "The rest go up on Wi-Fi" : b.waits === "charging" ? "The rest go up while the phone charges" : "");
  // how far it is, first and large
  const far = (b) => (b.total ? [el("b", { text: b.there >= b.total ? "All backed up" : `${b.there.toLocaleString()} of ${b.total.toLocaleString()} backed up` }),
    el("progress", { className: "ph-progress", max: b.total, value: b.there, ariaLabel: "Backed up" }), el("span", { className: "ph-status", text: waits(b) })] : []);
  const allow = (text, label, more) => el("div", { className: "ph-line" }, el("span", { text }),
    el("c-button", { label, variant: "secondary", size: "small", onclick: () => set({ on: true, ...more }) }));
  const show = (b) => {
    clearTimeout(again);
    if (left) return;
    const state = el("div", { className: "ph-far", role: "status" }, ...(b.on && b.allowed !== "none" ? far(b) : []));
    // only what is new is drawn: a switch keeps its focus while photos go up
    const now = JSON.stringify([b.on, b.allowed, b.wifi, b.charging, b.folders]);
    if (now === was) body.querySelector(".ph-far")?.replaceChildren(...state.childNodes);
    else {
      was = now;
      body.replaceChildren(state, line("Back up new photos and videos", b.on, (on) => set({ on })));
      if (b.on && b.allowed === "none") body.append(allow("Android does not let Commonty see this phone's photos", "Open Android's settings", { settings: true }));
      else if (b.on) {
        if (b.allowed === "some") body.append(allow("Android shows Commonty only the photos you picked", "Allow all"));
        body.append(line("Only on Wi-Fi", b.wifi, (wifi) => set({ wifi })),
          line("Only while charging", b.charging, (charging) => set({ charging })),
          el("div", { className: "ph-folders" }, ...b.folders.map((f) => line(f.name, f.on, (chosen) => set({ at: f.at, chosen }), f.count.toLocaleString()))));
      }
    }
    if (b.on) again = setTimeout(() => get("backupView"), b.running ? 2000 : 10000);
  };
  // a switch the phone did not take goes back to what is so
  const get = (what, more = {}) => ask(what, more).then(show, (e) => { fail(e); was = ""; if (what !== "backupView") return get("backupView"); });
  return { parts: [body], start: () => get("backupView"), leave() { left = true; clearTimeout(again); } };
}
