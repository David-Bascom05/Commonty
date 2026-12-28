// The switches of an app's notifications on this device (docs/design/
// notifications.md), for that app's own settings: one for the app, and one
// for each of its kinds, which rest while the app's is off. `kinds` is
// [[kind, words]]; `settings` status.settings; `set` stores one change
"use strict";

import { el } from "../../kit/dom.js";

const on = (settings, key) => settings.notes?.[key] !== false;

export function noteSwitches({ app, kinds = [], settings, set }) {
  const box = el("div", { className: "c-note-switches" });
  const row = (key, title, icon) => {
    const t = el("c-toggle", { label: title, checked: on(settings, key), disabled: key !== app && !on(settings, app) });
    t.addEventListener("change", (e) => {
      const was = settings;
      settings = { ...settings, notes: { ...settings.notes, [key]: e.detail } };
      if (key === app) draw();
      Promise.resolve(set("notes", { [key]: e.detail })).catch(() => { settings = was; draw(); });
    });
    return el("c-row", { icon, title, end: t });
  };
  const draw = () => box.replaceChildren(row(app, "Notifications on this device", "bell"), ...kinds.map(([kind, words]) => row(`${app}:${kind}`, words)));
  draw();
  return box;
}
