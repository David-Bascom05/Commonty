// Settings, Apps (docs/design/app.md, Apps): each app on or off for the
// person, on every device of the account. Off hides it and stops its
// background work; nothing is deleted
"use strict";

import { el } from "../../kit/dom.js";
import { toast, fail } from "../../app.js";
import { built, appOn, setMine, running, stop } from "../../apps.js";

const KEPT = "Nothing is deleted: data, servers and sites are kept. Turning it back on restores it as it was.";

// what is still running, read when the tab opens and again at each ask
let still = null;

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

// one app's row, its switch, and the ask under it when it is turned off
function item(a, on, ask, change) {
  const toggle = el("c-toggle", { label: a.name, checked: on });
  const row = el("c-row", { icon: a.icon, title: a.name, meta: a.about, end: toggle });
  row.dataset.app = a.key;
  const asking = el("div", { className: "app-ask", hidden: true });
  const close = () => { asking.hidden = true; asking.replaceChildren(); toggle.checked = true; };
  toggle.addEventListener("change", async (e) => {
    if (e.detail) { change(true).catch(() => { toggle.checked = false; }); return; }
    // off is asked first; the switch stays on until it is
    toggle.checked = true;
    for (const other of document.querySelectorAll(".apps-tab .app-ask:not([hidden])")) other.closeAsk?.();
    asking.closeAsk = close;
    asking.replaceChildren(...await ask(a, async (how) => {
      asking.hidden = true;
      toggle.checked = false;
      await change(false, how).catch(() => { toggle.checked = true; });
    }, close));
    asking.hidden = false;
    asking.querySelector("c-button.keep button")?.focus();
  });
  return el("div", { className: "app-item" }, row, asking);
}

const buttons = (...b) => el("div", { className: "buttons" }, ...b);
const keep = (close) => el("c-button", { label: "Keep it on", variant: "secondary", size: "small", className: "keep", onclick: close });

// the person's own: what stops, what is kept, what still runs
async function askMine(a, off, close) {
  // from what was read when the tab opened, read again behind
  if (still) running().then((r) => { still = r; }).catch(() => {});
  else try { still = await running(); } catch { /* none known */ }
  const runs = still?.[a.key] ?? [];
  const words = [el("p", { className: "words", text: `${a.name} leaves Home and search on all your devices.${a.background ? ` ${a.background}` : ""}` }),
    el("p", { className: "kept", text: KEPT })];
  if (!runs.length) return [...words, buttons(keep(close), el("c-button", { label: `Turn ${a.name} off`, size: "small", className: "off", onclick: () => off(null) }))];
  const names = runs.map((r) => r.name).join(", ");
  const one = runs.length === 1;
  return [...words,
    el("p", { className: "running", text: `Still running: ${names}. Stop ${one ? "it" : "them"}, or leave ${one ? "it" : "them"} running?` }),
    buttons(keep(close),
      el("c-button", { label: "Turn off, leave running", variant: "secondary", size: "small", className: "leave", onclick: () => off("leave") }),
      el("c-button", { label: "Turn off and stop", size: "small", className: "stop", onclick: () => off("stop") }))];
}

async function changeMine(a, on, how) {
  try {
    const saving = setMine(a.key, on);
    saving.catch(() => {});
    if (how === "stop") {
      const ids = (still?.[a.key] ?? []).map((r) => r.id);
      await stop(a.key, ids);
      still = { ...still, [a.key]: [] };
      toast(`${a.name} is off, and what it ran is stopped`);
    } else {
      toast(`${a.name} is ${on ? "on" : "off"}`);
    }
    await saving;
  } catch (e) { fail(e); throw e; }
}

export function appsTab() {
  const apps = built();
  running().then((r) => { still = r; }).catch(() => {});
  return el("div", { className: "tab apps-tab" }, section("Your apps", el("div", { className: "card rows" },
    ...apps.map((a) => item(a, appOn(a.key), askMine, (on, how) => changeMine(a, on, how))))));
}
