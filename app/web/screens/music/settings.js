// Music's own settings page (docs/design/music.md), opened from Music's side bar,
// with a way back to Music: the small copies Import makes, what is looked up,
// what this device holds, and the Subsonic server. Moved out of Commonty's
// Settings: an app's settings live inside the app.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, take, when } from "../../app.js";
import { appSettings, section, block, toggle } from "../appsettings.js";
import { watched } from "../../shared/take/watched.js";

const ask = (action, pin) => invoke("music", { action, pin: pin ?? null });

export const musicSettings = appSettings({ app: "music", label: "Music", load: async () => {
  let p = await ask({ do: "prefs" });
  const save = (key, on) => ask({ do: "prefs", [key]: on }).then((n) => (p = n)[key], (e) => { fail(e); return p[key]; });
  return [
    section("Import", el("c-row", { icon: "music", title: "Make a small copy of each song", meta: "A smaller Ogg Opus copy for phones and mobile data; the original is always kept",
      end: toggle("Make a small copy of each song", p.smallCopies !== false, (on) => save("smallCopies", on)) })),
    p.folders ? foldersSection() : null,
    section("Playing", el("c-row", { icon: "music", title: "Play the original on mobile data", meta: "Off, the small copy of a song plays where the network is metered",
      end: toggle("Play the original on mobile data", p.originalOnData === true, (on) => save("originalOnData", on)) })),
    section("Look-ups", el("c-row", { icon: "globe", title: "Look up lyrics and covers", meta: "Asks LRCLIB, MusicBrainz and the Cover Art Archive with a song's or album's names; off, nothing is asked",
      end: toggle("Look up lyrics and covers", p.lookups === true, (on) => save("lookups", on)) })),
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
  return block("Folders whose new songs are added", el("div", { className: "mu-watched" }, ...folders.parts));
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
