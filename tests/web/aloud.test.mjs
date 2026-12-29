// Reading aloud: which voice, which words, and that it stops
//   node --test tests/web/aloud.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";

const page = new EventTarget();
globalThis.addEventListener = page.addEventListener.bind(page);
globalThis.dispatchEvent = page.dispatchEvent.bind(page);
const voice = (name, lang, localService = true, dflt = false) => ({ name, lang, localService, default: dflt });
let have = [], said = [], cancelled = 0;
globalThis.SpeechSynthesisUtterance = class { constructor(text) { this.text = text; } };
globalThis.speechSynthesis = { getVoices: () => have, speak: (u) => said.push(u), cancel: () => { cancelled++; said.at(-1)?.onerror?.({ error: "interrupted" }); }, addEventListener() {} };
const { hush, languageOf, pieces, read, reads, speakWith, voiceFor, voices } = await import("../../app/web/shared/aloud/aloud.js");

const t = (data) => ({ nodeType: 3, data });
const n = (tagName, ...childNodes) => ({ nodeType: 1, tagName, childNodes: childNodes.map((c) => (typeof c === "string" ? t(c) : c)) });
const fresh = (...v) => { hush(); have = v; said = []; cancelled = 0; };
const never = () => assert.fail("nothing failed");

test("a voice that needs the network is never one of them", () => {
  fresh(voice("cloud", "en-US", false, true), { name: "silent about it", lang: "en-US" });
  assert.deepEqual(voices(), []);
  let failed = null;
  read("a", ["The shelf is level."], (l) => { failed = l; });
  assert.equal(failed, "en");
  assert.equal(said.length, 0);
  assert.equal(reads("a"), false);
});

test("a window that cannot speak has no voice", () => {
  const was = globalThis.speechSynthesis;
  delete globalThis.speechSynthesis;
  assert.deepEqual(voices(), []);
  hush();
  globalThis.speechSynthesis = was;
});

test("a text is read by a voice of its language", () => {
  assert.equal(languageOf("Miss zweimal, und dann ist das Regal nicht schief."), "de");
  assert.equal(languageOf("Measure it twice and mark the wall."), "en");
  assert.equal(languageOf("棚の高さを測ります。"), "ja");
  assert.equal(languageOf("先量两次。"), "zh");
  assert.equal(languageOf("Де моя полиця, і чому її немає?"), "uk");
  assert.equal(languageOf("OK"), "");
  const all = [voice("a", "en-US"), voice("b", "en-GB"), voice("c", "de_DE"), voice("d", "cmn-CN")];
  assert.equal(voiceFor("en", all, "en-GB").name, "b");
  assert.equal(voiceFor("de", all, "en-GB").name, "c");
  assert.equal(voiceFor("zh", all, "en-GB").name, "d");
  assert.equal(voiceFor("fr", all, "en-GB"), undefined);
  assert.equal(voiceFor("", all, "de-DE").name, "c");
  assert.equal(voiceFor("", all, "fr-FR").name, "a");
});

test("programs, whole addresses and little pictures are not read", () => {
  const code = { ...n("DIV", n("PRE", "x = 1")), classList: { contains: (c) => c === "ai-code" } };
  const drawn = n("DIV", n("H2", "Shelf 🔧"), n("P", "See ", n("B", "this"), " (https://example.org/a/b?c=1) or https://www.example.org/x."), code, n("UL", n("LI", "One"), n("LI", n("P", "Two"))), n("HR"), n("P", "—"));
  assert.deepEqual(pieces(drawn), ["Shelf", "See this or example.org", "One", "Two"]);
});

test("a long paragraph is said by its sentences, and no word is lost", () => {
  const long = Array.from({ length: 30 }, (_, i) => `Sentence ${i} is 3.5 cm long.`).join(" ");
  const got = pieces(n("P", long));
  assert.ok(got.length > 2 && got.every((p) => p.length <= 240));
  assert.equal(got.join(" "), long);
});

test("one piece after another, then it is over", () => {
  fresh(voice("a", "en-US"));
  read("a", ["One.", "Two."], never);
  assert.ok(reads("a"));
  said[0].onend();
  said[1].onend();
  assert.deepEqual(said.map((u) => [u.text, u.voice.name]), [["One.", "a"], ["Two.", "a"]]);
  assert.equal(reads("a"), false);
});

for (const how of ["commonty-ending", "commonty-locked"]) {
  test(`${how}: silent at once, and nothing more is said`, () => {
    fresh(voice("a", "en-US"));
    read("a", ["One.", "Two."], never);
    page.dispatchEvent(new Event(how));
    assert.equal(cancelled, 1);
    assert.equal(reads("a"), false);
    said[0].onend();
    assert.equal(said.length, 1);
  });
}

test("another text takes its place, and the old one says nothing more", () => {
  fresh(voice("a", "en-US"));
  read("a", ["One.", "Two."], never);
  read("b", ["Three."], never);
  said[0].onend();
  assert.deepEqual(said.map((u) => u.text), ["One.", "Three."]);
  assert.ok(reads("b") && !reads("a"));
});

test("a voice that gives up is told once", () => {
  fresh(voice("a", "en-US"));
  const failed = [];
  read("a", ["One."], (l) => failed.push(l));
  said[0].onerror({ error: "synthesis-failed" });
  assert.deepEqual(failed, [""]);
  assert.equal(reads("a"), false);
});

test("the system's speech service speaks where the window cannot, and only there", () => {
  fresh();
  const does = [], own = voice("espeak", "en-US");
  speakWith({ getVoices: () => [own], speak: (u) => does.push(u), cancel: () => does.push("cancel") });
  assert.deepEqual(voices(), [own]);
  read("a", ["One.", "Two."], never);
  does[0].onend();
  hush();
  assert.deepEqual(does.map((u) => u.text ?? u), ["One.", "Two.", "cancel"]);
  assert.equal(said.length + cancelled, 0);
  have = [voice("window", "en-US")];
  read("a", ["Three."], never);
  assert.equal(does.length, 3);
  assert.equal(said[0].voice.name, "window");
});
