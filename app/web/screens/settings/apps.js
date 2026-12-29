// Settings, Apps (docs/design/app.md, Apps): each app on or off for the
// person, on every device of the account; and, for an organisation the
// person manages, shown or hidden in its space for everyone in it. Off
// hides it and stops its background work; nothing is deleted. AI is not
// here: it is turned on and off in the app itself
"use strict";

import { el } from "../../kit/dom.js";
import { toast, fail } from "../../app.js";
import { spaceList } from "../../space.js";
import { built, mineOn, hiddenIn, setHidden, inSpace, HIDES, setMine, running, stop } from "../../apps.js";

const KEPT = "Nothing is deleted: data, servers and sites are kept. Turning it back on restores it as it was.";

// what is still running, read when the tab opens and again at each ask
let still = null;

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

// one app's row, its switch, and the ask under it when it is turned off. `note`
// stands under it while it is off
function item(a, on, ask, change, note = null) {
  const toggle = el("c-toggle", { label: a.name, checked: on });
  const row = el("c-row", { icon: a.icon, title: a.name, meta: a.about, end: toggle });
  row.dataset.app = a.key;
  const said = note ? el("p", { className: "app-note", text: note, hidden: on }) : null;
  const turned = (now) => { toggle.checked = now; if (said) said.hidden = now; };
  const asking = el("div", { className: "app-ask", hidden: true });
  const close = () => { asking.hidden = true; asking.replaceChildren(); toggle.checked = true; };
  toggle.addEventListener("change", async (e) => {
    if (e.detail) { turned(true); change(true).catch(() => turned(false)); return; }
    // off is asked first; the switch stays on until it is
    toggle.checked = true;
    for (const other of document.querySelectorAll(".apps-tab .app-ask:not([hidden])")) other.closeAsk?.();
    asking.closeAsk = close;
    asking.replaceChildren(...await ask(a, async (how) => {
      asking.hidden = true;
      turned(false);
      await change(false, how).catch(() => turned(true));
    }, close));
    asking.hidden = false;
    asking.querySelector("c-button.keep button")?.focus();
  });
  return el("div", { className: "app-item" }, row, said, asking);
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

// an organisation's space: everyone in it
function askSpace(title) {
  return async (a, off, close) => [
    el("p", { className: "words", text: `${a.name} leaves Home and search in ${title} for everyone in it.` }),
    el("p", { className: "kept", text: KEPT }),
    buttons(keep(close), el("c-button", { label: `Turn ${a.name} off`, size: "small", className: "off", onclick: () => off(null) }))];
}

export function appsTab() {
  const apps = built();
  running().then((r) => { still = r; }).catch(() => {});
  const mine = section("Your apps", el("div", { className: "card rows" },
    ...apps.filter((a) => !a.always).map((a) => item(a, mineOn(a.key), askMine, (on, how) => changeMine(a, on, how)))));
  // the organisations this person manages: the apps of their spaces
  const spaces = spaceList().filter((s) => s.id && s.canHide).map((s) => section(`In ${s.title}`, el("div", { className: "card rows" },
    ...apps.filter((a) => HIDES.includes(a.key) && inSpace(a.key, s.sections)).map((a) =>
      item(a, !hiddenIn(s).includes(a.key), askSpace(s.title), async (on) => {
        try { await setHidden(s, a.key, !on); toast(`${a.name} is ${on ? "on" : "off"} in ${s.title}`); }
        catch (e) { fail(e); throw e; }
      }, a.key === "pages" ? "Older versions of Commonty still show it." : null)))));
  return el("c-sections", { className: "tab apps-tab", dataset: { monty: "settings.apps-list" } }, mine, ...spaces);
}
