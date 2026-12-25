// What Settings, Devices, Backups, Network, Computers, Games and Home tell
// Monty from the window (docs/design/monty.md, W9): where each of their places
// is in this window, and the state Settings and Home share. The manifests are
// `core/monty/w9`; a test there holds this table equal to them.
"use strict";

import { monty } from "../shared/kit/monty.js";

// place id: [screen, Settings tab or null]. One line each: the Rust test
// reads this table.
export const PLACES = {
  "settings.account": ["settings", "account"],
  "settings.apps": ["settings", "apps"],
  "settings.movies": ["settings", "movies"],
  "settings.admin": ["settings", "admin"],
  "settings.storage": ["settings", "storage"],
  "settings.hardware": ["settings", "hardware"],
  "settings.device": ["settings", "device"],
  "settings.network": ["settings", "network"],
  "settings.orgs": ["settings", "orgs"],
  "settings.developer": ["settings", "developer"],
  "settings.licences": ["licences", null],
  "backups.status": ["settings", "storage"],
  "backups.photos": ["photoSettings", null],
  "network.settings": ["settings", "network"],
  "devices.this": ["settings", "device"],
  "devices.add": ["addDevice", null],
  "devices.add-passkey": ["addPasskey", null],
  "devices.add-key": ["addKey", null],
  "computers.open": ["computers", null],
  "games.library": ["games", null],
  "home.start": ["home", null],
  "home.search": ["search", null],
  "home.whats-new": ["whatsNew", null],
  "home.bug-report": ["bugReport", null],
};

// the Settings place a tab is, for the state
const TAB_PLACE = Object.fromEntries(
  Object.entries(PLACES).filter(([id, [s]]) => s === "settings" && id.startsWith("settings.")).map(([id, [, t]]) => [t, id]));

export function placeOfTab(tab) { return typeof tab === "string" && Object.hasOwn(TAB_PLACE, tab) ? TAB_PLACE[tab] : "settings.account"; }

// Monty's `go` to one of these places: the window's screen and its params, or
// null for a place that is not this workstream's (another app's own handler
// takes it). A screen the window does not have yet is not entered.
export function target(place, has = () => true) {
  if (typeof place !== "string" || !Object.hasOwn(PLACES, place)) return null;
  const row = PLACES[place];
  const [screen, tab] = row;
  if (!has(screen)) return null;
  return { screen, params: tab ? { tab } : {} };
}

// What the state says: the page, and the apps that are off. Words of the app
// only; nothing of the account (names, devices, keys) is ever a field.
export function stateFor(app, place, title, appsOff) {
  const off = appsOff.length ? appsOff.join(", ") : "none";
  return {
    app, place, title,
    summary: `${title}; apps off: ${off}`,
    selection: [], visible: [],
    fields: [
      { name: "page", value: place, origin: "app", share: "decide" },
      { name: "apps-off", value: off, origin: "app", share: "decide" },
    ],
    control_in_focus: null,
  };
}

// Settings and Home register their state; the hook comes off when they leave
export function shareState(app, place, title, appsOff) {
  return monty.state(() => stateFor(app, place, title, appsOff()));
}

// `monty-go` from the panel: take the member to one of this workstream's places
export function install(go, has) {
  document.addEventListener("monty-go", (e) => {
    const t = target(e.detail?.place, has);
    if (t) go(t.screen, t.params);
  });
}
