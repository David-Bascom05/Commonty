import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync, readdirSync } from "node:fs";
import { CONTROLS, runnable, stops, label, offered } from "./tours.js";

const click = (control) => ({ step: "wait", event: { on: "clicked", control }, timeout_secs: 60 });
const go = (place) => ({ step: "go", place, params: {} });
const files = { id: "files.tour", title: "Tour of Files", description: "A short tour of the Files page: folders, search and opening a file",
  steps: [go("files.home"), { step: "say", text: "These are your files." }, { step: "point", control: "files.search", text: "Type here." }, { step: "end" }] };
const box = { id: "settings.connect-box", title: "Connect a box", description: "Walk through adding a box to the account",
  steps: [go("settings.hardware"), { step: "point", control: "settings.add-box-button", text: "Press Add a box" }, click("settings.add-box-button"), { step: "say", text: "Follow the steps." }] };
const all = [files, box];
const can = ["files.home", "settings.hardware"];

test("every control a tour may show is marked on a screen", () => {
  const web = new URL("../", import.meta.url);
  const js = readdirSync(web, { recursive: true }).filter((f) => /^(screens|kit)\b.*\.js$/.test(f)).map((f) => readFileSync(new URL(f.replace(/\\/g, "/"), web), "utf8")).join("\n");
  for (const c of CONTROLS) assert.ok(js.includes(`monty: "${c}"`) || js.includes(`dataset.monty = "${c}"`), c);
});

test("a tour is offered only if all of it plays here", () => {
  assert.deepEqual(runnable(all, can), all);
  assert.deepEqual(runnable(all, ["files.home"]), [files], "a page that is off");
  for (const s of [{ step: "point", control: "git.new-repo-button", text: "x" }, { step: "run", action: "a", args: {} }, { step: "ask", text: "x", buttons: [] }, click("git.new-repo-button"),
    { step: "wait", event: { on: "reached", place: "files.home" }, timeout_secs: 9 }, { step: "go", place: "files.home", params: { folder: "x" } }, { step: "dance" }]) {
    assert.deepEqual(runnable([{ ...files, steps: [...files.steps, s] }], can), [], s.step);
  }
});

test("a script is played by its stops", () => {
  assert.deepEqual(stops(files), [
    { place: "files.home", text: "These are your files.", control: null, press: false },
    { place: null, text: "Type here.", control: "files.search", press: false }]);
  assert.deepEqual(stops(box), [
    { place: "settings.hardware", text: "Press Add a box", control: "settings.add-box-button", press: true },
    { place: null, text: "Follow the steps.", control: null, press: false }]);
});

test("show me around is this page's tour, a question the one about it", () => {
  assert.deepEqual(offered(all, "show me around", "files"), [files]);
  assert.deepEqual(offered(all, "Give me a tour!", "home"), [files]);
  assert.deepEqual(offered(all, "how do I add a box?", "home"), [box]);
  assert.deepEqual(offered(all, "how long does an egg take?", "files"), []);
  assert.deepEqual(offered(all, "my files", "home"), []);
  assert.deepEqual([label(files), label(box)], ["Tour of Files", "Show me: Connect a box"]);
});
