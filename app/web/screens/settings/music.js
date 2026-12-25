// Settings, Music (docs/design/music.md): one column inside Commonty's
// Settings, with a way back to Music. What is here is what Music does now:
// the small copies Import makes, and what this device holds.
"use strict";

import { el } from "../../shared/kit/dom.js";
import { says } from "../../shared/kit/failure.js";
import { invoke, go, fail, take } from "../../app.js";

const ask = (action, pin) => invoke("music", { action, pin: pin ?? null });

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  // shown as the app has it, whatever became of the change
  t.addEventListener("change", (e) => change(e.detail).then((now) => { t.checked = now; }));
  return t;
}

export function musicTab() {
  const body = el("div", { className: "tab music-tab" }, el("div", { className: "empty", text: "Loading…" }));
  ask({ do: "prefs" }).then((p) => {
    const save = (key, on) => ask({ do: "prefs", [key]: on }).then((n) => (p = n)[key], (e) => { fail(e); return p[key]; });
    body.replaceChildren(
      el("button", { type: "button", className: "link-back", onclick: () => go("music"), text: "← Back to Music" }),
      section("Import", el("div", { className: "card rows" },
        el("c-row", { icon: "music", title: "Make a small copy of each song", meta: "A smaller Ogg Opus copy for phones and mobile data; the original is always kept",
          end: toggle("Make a small copy of each song", p.smallCopies !== false, (on) => save("smallCopies", on)) }))),
      section("Look-ups", el("div", { className: "card rows" },
        el("c-row", { icon: "globe", title: "Look up lyrics and covers", meta: "Asks LRCLIB, MusicBrainz and the Cover Art Archive with a song's or album's names; off, nothing is asked",
          end: toggle("Look up lyrics and covers", p.lookups === true, (on) => save("lookups", on)) }))),
      section("In your library", el("div", { className: "card rows" },
        el("c-row", { icon: "folder", title: "Songs", meta: `${p.songs} song${p.songs === 1 ? "" : "s"}${p.trash ? `, ${p.trash} in Trash for 30 days` : ""}` }))),
      serverSection());
  }).catch((e) => { body.replaceChildren(says(el("div", { className: "empty" }), `Music could not be read: ${e}`)); });
  return body;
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
  return section("Subsonic apps", box);
}
