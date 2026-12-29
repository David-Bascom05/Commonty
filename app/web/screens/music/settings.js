// Music's own settings page (docs/design/music.md), opened from Music's side bar,
// with a way back to Music: the small copies Import makes, what is looked up,
// what this device holds, and the Subsonic server. Moved out of Commonty's
// Settings: an app's settings live inside the app.
"use strict";

import { el } from "../../kit/dom.js";
import { says } from "../../kit/failure.js";
import { invoke, fail, take, when } from "../../app.js";
import { confirmPopup } from "../../kit/popup.js";
import { appSettings, section, block, toggle, select } from "../appsettings.js";
import { watched } from "../../shared/take/watched.js";

const ask = (action, pin) => invoke("music", { action, pin: pin ?? null });

export const musicSettings = appSettings({ app: "music", label: "Music", load: async () => {
  let [p, sound] = await Promise.all([ask({ do: "prefs" }), ask({ do: "sound" }).catch((e) => ({ failed: e }))]);
  // how it sounds is a file of this device alone: one that does not read leaves the others where they are
  const save = (key, on) => ask({ do: "prefs", [key]: on }).then((n) => (p = n)[key], (e) => { fail(e); return p[key]; });
  return [
    section("Import", el("c-row", { icon: "music", title: "Make a small copy of each song", meta: "A smaller Ogg Opus copy for phones and mobile data; the original is always kept",
      end: toggle("Make a small copy of each song", p.smallCopies !== false, (on) => save("smallCopies", on)) })),
    p.folders ? foldersSection() : null,
    section("Playing", el("c-row", { icon: "music", title: "Play the original on mobile data", meta: "Off, the small copy of a song plays where the network is metered",
      end: toggle("Play the original on mobile data", p.originalOnData === true, (on) => save("originalOnData", on)) }), sound.failed ? null : fadeRow(sound)),
    sound.failed ? block("Sound", says(el("div", { className: "empty" }), `The sound settings of this device could not be read: ${sound.failed}`)) : equalizerSection(sound),
    section("Look-ups", el("c-row", { icon: "globe", title: "Look up missing covers", meta: "Asks MusicBrainz and the Cover Art Archive with an album's title and artist; off, nothing is asked",
      end: toggle("Look up missing covers", p.covers === true, (on) => save("covers", on)) }),
    el("c-row", { icon: "globe", title: "Look up lyrics", meta: "Asks LRCLIB with a song's title, artist, album and length; off, nothing is asked",
      end: toggle("Look up lyrics", p.lookups === true, (on) => save("lookups", on)) })),
    section("What you listen to", el("c-row", { icon: "clock", title: "Remember what you listen to", meta: "For your most played songs and your year; kept with your own things, for no one else",
      end: toggle("Remember what you listen to", p.history !== false, (on) => save("history", on)) }),
    el("c-row", { icon: "trash", title: "Forget what you listened to", meta: "On all your devices",
      end: el("c-button", { size: "small", label: "Forget…", onclick: () => confirmPopup({ title: "Forget what you listened to?", text: "Your most played songs and your year begin again. Your music and playlists stay.", yes: "Forget", onyes: () => ask({ do: "forgetListening" }) }) }) })),

    section("In your library", el("c-row", { icon: "folder", title: "Songs", meta: `${p.songs} song${p.songs === 1 ? "" : "s"}${p.trash ? `, ${p.trash} in Trash` : ""}` })),
    serverSection(),
  ];
} });

let leave = () => {};
musicSettings.leave = () => leave();

export const screens = { musicSettings };

// this computer's folders whose new songs come in by themselves (music_folders.rs)
function foldersSection() {
  const does = { view: "foldersView", add: "foldersAdd", remove: "foldersRemove", now: "foldersNow" };
  const folders = watched({ look: "mu-watched", when, fail,
    button: (text, onclick, { ariaLabel }) => el("button", { type: "button", className: "link-back", text, onclick, ariaLabel }),
    stopping: (name) => `Stop watching ${name}`, words: { going: "Adding", missed: "not added", now: "Look now" },
    ask: (what, more) => ask({ do: does[what], ...more }) });
  leave = folders.leave;
  folders.start();
  return block("Folders whose new songs are added", el("div", { className: "card mu-watched" }, ...folders.parts));
}

// one song into the next, on this device
function fadeRow(sound) {
  return el("div", { className: "mu-fade" },
    el("c-slider", { label: "Fade one song into the next", min: 0, max: sound.fadeMost, value: sound.fade, reset: 0, format: (v) => (v ? `${v} second${v === 1 ? "" : "s"}` : "Off"),
      onchange: (e) => ask({ do: "sound", fade: e.detail }).then(null, fail) }),
    el("small", { text: "An album played in its order is never faded. Not on a speaker the music is sent to." }));
}

// the equalizer's presets, in tenths of a decibel
const PRESETS = [["Flat", [0, 0, 0, 0, 0, 0, 0, 0, 0, 0]], ["More bass", [60, 50, 40, 20, 0, 0, 0, 0, 0, 0]], ["Less bass", [-60, -50, -40, -20, 0, 0, 0, 0, 0, 0]],
  ["Voices", [-30, -20, -10, 10, 30, 40, 30, 10, 0, -10]], ["More treble", [0, 0, 0, 0, 0, 0, 20, 40, 50, 60]], ["Listening quietly", [50, 40, 20, 0, 0, 0, 10, 20, 40, 40]]];
const OWN = "Your own";
export const presetOf = (bands) => PRESETS.find(([, b]) => b.every((x, i) => x === bands[i]))?.[0] ?? OWN;

function equalizerSection(sound) {
  let s = sound;
  const set = (what) => ask({ do: "sound", ...what }).then((now) => { s = now; draw(); }, (e) => { fail(e); draw(); });
  const on = el("c-toggle", { label: "Equalizer", checked: s.on });
  on.addEventListener("change", (e) => set({ on: e.detail }));
  const names = el("span", {});
  const db = (v) => `${v > 0 ? "+" : ""}${(v / 10).toFixed(1).replace("-", "\u2212")} dB`;
  // a preset picked or a band moved is heard: it turns the equalizer on
  const bands = s.hz.map((hz, i) => el("c-slider", { label: hz < 1000 ? `${hz} Hz` : `${hz / 1000} kHz`, min: -s.most, max: s.most, step: 5, from: 0, value: s.bands[i], reset: 0, format: db,
    onchange: (e) => set({ on: true, bands: s.bands.map((b, j) => (j === i ? e.detail : b)) }) }));
  const draw = () => {
    const now = presetOf(s.bands);
    on.checked = s.on;
    bands.forEach((b, i) => { if (b.value !== s.bands[i]) b.value = s.bands[i]; });
    names.replaceChildren(select("Preset", [...PRESETS.map(([n]) => [n, n]), ...(now === OWN ? [[OWN, OWN]] : [])], now, (n) => { const p = PRESETS.find(([x]) => x === n); if (p) set({ on: true, bands: p[1] }); }));
  };
  draw();
  return block("Equalizer", el("div", { className: "card rows" }, el("c-row", { icon: "sliders", title: "Equalizer", meta: "For this device; not on a speaker the music is sent to", end: on }),
    el("c-row", { icon: "music", title: "Preset", end: names }), el("div", { className: "mu-bands" }, ...bands)));
}

// The Subsonic server (music.md, The in-app Subsonic server): off until the
// person turns it on with the device PIN, on this computer only
function serverSection() {
  const box = el("div", { className: "sub-box" });
  const draw = (st) => {
    if (!st.supported) {
      box.replaceChildren(el("div", { className: "card rows" }, el("c-row", { icon: "globe", title: "Subsonic apps", meta: "Not on this system yet" })));
      return;
    }
    const pin = el("c-pin", { id: "sub-pin", label: "Device PIN" });
    const act = (op, then) => invoke("music", { action: { do: "subsonic", op }, pin: take("sub-pin") }).then(then, fail);
    if (!st.on) {
      box.replaceChildren(
        el("p", { className: "sub-note", text: "Apps you connect can read your music and keep their own copies, outside Commonty's encryption. The server answers on this computer only." }),
        el("div", { className: "card rows" }, el("c-row", { icon: "globe", title: "Let Subsonic apps connect", meta: "Off", end: el("div", { className: "sub-pin" }, pin,
          el("button", { type: "button", className: "link-back", text: "Turn on", onclick: () => act("enable", draw) })) })));
      return;
    }
    const copy = (text) => el("button", { type: "button", className: "link-back", text: "Copy", onclick: () => navigator.clipboard.writeText(text).catch(() => fail("Could not copy")) });
    const row = (title, value) => el("c-row", { icon: "key", title, meta: value, end: copy(value) });
    const button = (text, op) => el("button", { type: "button", className: "link-back", text, onclick: () => act(op, draw) });
    const trusted = st.trust?.some((t) => t.trust === "trusted");
    box.replaceChildren(
      el("div", { className: "card rows" }, row("Address", st.address), row("User name", st.user), row("Password", st.password), row("API key", st.apiKey)),
      el("div", { className: "card rows" },
        el("c-row", { icon: "lock", title: "Device PIN", meta: "Asked for the changes below", end: pin }),
        st.hasCertificate && !trusted ? el("c-row", { icon: "lock", title: "Trust this computer's certificate", meta: "Apps that check certificates need it once", end: button("Trust", "trust") }) : null,
        el("c-row", { icon: "key", title: "New address and login", meta: "Ends every app's access", end: button("Replace", "replace") }),
        el("c-row", { icon: "x", title: "Turn off", meta: "Stops the server", end: el("button", { type: "button", className: "link-back", text: "Turn off", onclick: () => ask({ do: "subsonic", op: "disable" }).then(draw, fail) }) })));
  };
  ask({ do: "subsonic", op: "state" }).then(draw, () => box.replaceChildren(el("div", { className: "empty", text: "The Subsonic server could not be read" })));
  return block("Subsonic apps", box);
}
