// Backup from this phone (photos_phone.rs): whether new photos go up by
// themselves, from which of the gallery's folders, and when
"use strict";

import { el } from "../../kit/dom.js";
import "../../kit/button.js";
import "../../kit/toggle.js";

const onIPhone = () => /iPhone/.test(navigator.userAgent);
export const onPhone = () => /Android/.test(navigator.userAgent) || onIPhone();

// `ask(what, more)` asks the device's part; the parts of the card, `start`
// when the app is ready, `leave` when the page is left
export function phoneBackup({ ask, fail }) {
  const body = el("div", { className: "ph-phone" });
  let again = 0, left = false, was = "";
  const set = (more) => get("backupSet", more);
  const line = (label, on, change, note) => el("div", { className: "ph-line" },
    el("span", { text: label }), note ? el("small", { className: "ph-status", text: note }) : null,
    el("c-toggle", { label, checked: on, onchange: (e) => change(e.detail) }));
  const how = (b) => {
    if (!b.total) return "";
    if (b.there >= b.total) return "Everything is in Photos";
    const some = `${b.there.toLocaleString()} of ${b.total.toLocaleString()} are in Photos`;
    return b.waits === "wifi" ? `${some}. The rest go up on Wi-Fi` : b.waits === "charging" ? `${some}. The rest go up while the phone charges`
      : b.waits === "saver" ? `${some}. The rest go up once ${onIPhone() ? "Low Power Mode" : "battery saver"} is off` : some;
  };
  // what could not go up while Commonty was locked, and why
  const gaveUp = (b) => ["room", "away"].map((why) => {
    const of = (b.gaveUp ?? []).filter((f) => f.why === why);
    if (!of.length) return "";
    const what = of.length === 1 ? of[0].name : `${of.length.toLocaleString()} files`;
    return `${why === "room" ? `There was no room to send ${what} while Commonty was locked` : `No box took ${what} for a week`}. Keep Commonty open until ${of.length === 1 ? "it is" : "they are"} in Photos`;
  }).filter(Boolean).join(". ");
  const allow = (text, label, more) => el("div", { className: "ph-line" }, el("span", { text }),
    el("c-button", { label, variant: "secondary", size: "small", onclick: () => set({ on: true, ...more }) }));
  const show = (b) => {
    clearTimeout(again);
    if (left) return;
    const state = el("p", { className: "ph-status", text: b.on && b.allowed !== "none" ? how(b) : "" });
    const gave = el("p", { className: "ph-status gave", text: b.on && b.allowed !== "none" ? gaveUp(b) : "" });
    gave.hidden = !gave.textContent;
    // only what is new is drawn: a switch keeps its focus while photos go up
    const now = JSON.stringify([b.on, b.allowed, b.wifi, b.charging, b.folders]);
    if (now === was) {
      body.querySelector(".ph-status.how")?.replaceChildren(state.textContent);
      body.querySelector(".ph-status.gave")?.replaceWith(gave);
    } else {
      was = now;
      state.classList.add("how");
      body.replaceChildren(line("Back up new photos and videos", b.on, (on) => set({ on })));
      if (b.on && b.allowed === "none") body.append(onIPhone()
        ? allow("iOS does not let Commonty see this phone's photos", "Open Settings", { settings: true })
        : allow("Android does not let Commonty see this phone's photos", "Open Android's settings", { settings: true }));
      else if (b.on) {
        if (b.allowed === "some") body.append(onIPhone()
          ? allow("iOS shows Commonty only the photos you picked", "Pick photos")
          : allow("Android shows Commonty only the photos you picked", "Allow all"));
        body.append(state, gave,
          line("Only on Wi-Fi", b.wifi, (wifi) => set({ wifi })),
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
