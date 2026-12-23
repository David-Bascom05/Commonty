import test from "node:test";
import assert from "node:assert/strict";
import { PLACES, placeOfTab, target, stateFor } from "./monty-w9.js";

test("a place goes to its screen and tab", () => {
  assert.deepEqual(target("settings.apps"), { screen: "settings", params: { tab: "apps" } });
  assert.deepEqual(target("devices.add"), { screen: "addDevice", params: {} });
});

test("a place that is not this workstream's, or a screen the window lacks, goes nowhere", () => {
  assert.equal(target("files.trash"), null);
  assert.equal(target("home.whats-new", (s) => s !== "whatsNew"), null);
  assert.deepEqual(target("home.bug-report"), { screen: "bugReport", params: {} });
  assert.equal(target("games.library", (s) => s !== "games"), null);
  assert.equal(target("__proto__"), null);
  assert.equal(target("constructor"), null);
});

test("each Settings tab has its place, and an unknown tab is Account", () => {
  assert.equal(placeOfTab("storage"), "settings.storage");
  assert.equal(placeOfTab("nope"), "settings.account");
  for (const [id, [s, t]] of Object.entries(PLACES)) if (s === "settings" && id.startsWith("settings.")) assert.equal(placeOfTab(t), id);
});

test("the state is the page and the apps that are off, nothing else", () => {
  const s = stateFor("settings", "settings.apps", "Apps", ["games", "sites"]);
  assert.equal(s.summary, "Apps; apps off: games, sites");
  assert.deepEqual(s.fields.map((f) => f.name), ["page", "apps-off"]);
  assert.ok(s.fields.every((f) => f.origin === "app" && f.share === "decide"));
  assert.equal(stateFor("home", "home.start", "Home", []).fields[1].value, "none");
});
