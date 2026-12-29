// Translate (docs/design/translator.md, The screen): two languages, one
// button, and what each of two people said in the other's. The app listens
// and translates; the page only asks what is new and draws it
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, fail, go, size, toast } from "../../app.js";
import { popup } from "../../kit/popup.js";
import { pickSpace } from "../../space.js";
import { GROUPS, phraseAt, phrasesFor } from "./phrases.js";
import { wordsOf } from "./words.js";

const ask = (action) => invoke("translate", { action });
const NAMES = { en: "English", zh: "中文" };
// how often the screen asks what is new while something moves
const EVERY = 200;

let page = null;
let seen = null; // the app's last answer
let lines = new Map(); // the talk's, by number
let opened = new Set(); // lines showing what was said, in the half they were tapped in
let timer = 0;
let drawn = "";
let talked = null; // the talk's two halves, while they show
let typing = null; // the typed text's box and what it means, while they show
let phrases = null; // the built-in phrases, while they show
let late = 0;
let warm = false; // the models were asked for since the screen came up
let warms = 0; // or are about to be: somebody after a phrase needs none
let far = ""; // the other language of typed text, not the person's own: Swap goes back to it

async function call(action) {
  const s = await ask({ talk: seen?.talk ?? 0, rev: seen?.rev ?? 0, ...action });
  if (s.saved) return s;
  if (!seen || s.talk !== seen.talk) {
    lines = new Map();
    // after a new Start the lines before it stand, and so does what was open in them
    opened = new Set([...opened].filter((key) => s.lines.some((l) => key.endsWith(` ${l.line}`))));
  }
  for (const l of s.lines) lines.set(l.line, l);
  seen = s;
  return s;
}

// one call and what it shows; asks again while there is something to come
async function act(action = { do: "state" }) {
  clearTimeout(timer);
  const at = page;
  try {
    await call(action);
  } catch (e) {
    if (at !== page) return;
    // a refused microphone is said on the screen, with the way out
    await call({ do: "state" }).catch(() => {}); // the first error is the one to say
    if (at !== page) return;
    if (action.do !== "start" || !seen?.refused) fail(e);
  }
  if (at !== page || !at) return;
  draw();
  if (seen?.running || seen?.models.downloading || seen?.models.adding || seen?.typed.working || seen?.typed.checking) timer = setTimeout(act, EVERY);
}

const button = (label, onclick, props = {}) => el("c-button", { label, onclick, ...props });

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return el("label", { className: "tr-switch" }, el("span", { text: label }), t);
}

// the voice's switch, and what to know while it is on
function voice(c) {
  const v = seen.voice;
  if (!v.can) return [];
  const missing = v.missing.map((l) => NAMES[l]).join(" and ");
  return [
    toggle("Speak", c.speak, (on) => act({ do: "set", speak: on })),
    c.speak && missing ? el("c-notice", { tone: "warn", text: `No offline voice for ${missing}.` }) : null,
    c.speak && missing ? button("Voice settings", () => act({ do: "voiceSettings" }), { variant: "secondary" }) : null,
    c.speak && !v.earbuds && !c.listenOnly ? toggle("Without earbuds, speak theirs on this phone", c.ownSpeaker, (on) => act({ do: "set", ownSpeaker: on })) : null,
  ];
}

// the files: downloaded, their size said first, or picked from a folder
function download(m) {
  const said = (text) => el("p", { className: "tr-said", text });
  if (!m.enoughMemory) return [said("This phone has too little memory to translate.")];
  if (m.adding) return [said("Adding files…")];
  const part = m.size ? Math.min(100, Math.floor(100 * m.here / m.size)) : 0;
  const problem = m.problem ? el("c-notice", { tone: "warn", text: m.problem }) : null;
  const pick = m.listed && !m.downloading ? button("Add from a folder", () => act({ do: "add" }), { variant: "secondary", full: true }) : null;
  if (!m.published) return [said("The translation files can't be downloaded yet."), problem, pick];
  const half = m.here > 0;
  return [
    said(m.downloading ? `Downloading: ${size(m.here)} of ${size(m.size)}`
      : half ? `Translation files: ${size(m.size - m.here)} of ${size(m.size)} still to download.`
        : `Translation files: ${size(m.size)} to download.`),
    m.downloading ? el("progress", { max: 100, value: part }) : null,
    problem,
    toggle("Use mobile data", seen.choices.mobileData, (on) => act({ do: "set", mobileData: on })),
    m.downloading ? button("Cancel", () => act({ do: "cancel" }), { variant: "secondary", full: true })
      : button(half ? "Resume" : "Download", () => act({ do: "download" }), { full: true }),
    pick,
    button("Phrases", openPhrases, { variant: "secondary", full: true }),
  ];
}

// why there is no talk, where there is a reason
function stopped() {
  if (seen.refused) return [el("c-notice", { tone: "warn", text: "Commonty may not use the microphone. In the phone's settings: Permissions, Microphone, Allow." }),
    button("Phone settings", () => act({ do: "micSettings" }), { variant: "secondary", size: "small", className: "tr-allow" })];
  return seen.error ? [el("c-notice", { tone: "warn", text: seen.error })] : [];
}

const SPOKEN = ["en", "zh"];
// a language in its own words, and in English
const named = ([value, name, english]) => ({ value, label: value === "zh" ? `${name} (Mandarin)` : name === english ? name : `${name} (${english})` });

const write = () => { typing = typed(); drawn = ""; draw(); typing.box.focus(); };

// one of the two: whose half of the screen it is, and the language
function who(label, half, lang, options, pick) {
  const s = el("c-select", { label: `${label}: language`, bare: true, value: lang, options });
  s.addEventListener("change", (e) => pick(e.detail));
  return el("div", { className: "tr-who" }, el("div", {}, el("b", { text: label }), half ? el("span", { text: half }) : null), s);
}

function setup() {
  const c = seen.choices;
  const theirs = c.yours === "en" ? "zh" : "en";
  const all = seen.typed.tongues;
  const spoken = all.filter((t) => SPOKEN.includes(t[0])).map(named);
  // the two sit as the talk shows them: theirs above, yours below. With a language
  // that cannot be listened to, a talk opens that both type
  const pickTheirs = async (lang) => {
    if (SPOKEN.includes(lang)) { if (lang === c.yours) act({ do: "set", yours: theirs }); return; }
    await act({ do: "set", into: lang });
    act({ do: "open", with: lang });
  };
  const start = button("Start", async () => {
    // the models take a few seconds to load
    start.disabled = true;
    start.label = "Starting…";
    await act({ do: "start" });
    // the line to tell the other person was read
    if (seen?.running && !c.told) act({ do: "set", told: true });
    start.disabled = false;
    start.label = "Start";
  }, { full: true });
  return [
    el("div", { className: "tr-langs" },
      who("Them", c.listenOnly ? "" : c.beside ? "Top half" : "Top half, turned to them", theirs,
        [{ title: "To talk", options: spoken }, { title: "To type", options: all.filter((t) => !SPOKEN.includes(t[0])).map(named) }], pickTheirs),
      button("Swap", () => act({ do: "set", yours: theirs }), { variant: "quiet", size: "small", className: "tr-swap" }),
      who("You", c.listenOnly ? "" : "Bottom half", c.yours, spoken, (lang) => { if (lang !== c.yours) act({ do: "set", yours: lang }); })),
    toggle("Listen only", c.listenOnly, (on) => act({ do: "set", listenOnly: on })),
    ...voice(c),
    ...stopped(),
    c.told ? null : el("p", { className: "tr-said", text: "Tell the other person that this phone listens and translates." }),
    start,
    button("Type text", write, { variant: "secondary", full: true, className: "tr-type" }),
    button("Phrases", openPhrases, { variant: "secondary", full: true }),
    button("Saved talks", () => openSaved().catch(fail), { variant: "quiet", full: true, className: "tr-saved" }),
  ];
}

// how long nothing is typed before it is translated
const PAUSE = 400;

// text typed or pasted, in any language, and what it means in the one picked.
// The box stays the same while the rest is drawn: what is typed is not lost
function typed() {
  const box = el("c-field", { label: "Text", bare: true, lines: 6, maxlength: 5000, placeholder: "Type or paste text" });
  box.value = seen.typed.text;
  // from: what the other one writes in, when it goes into the person's own language
  const send = () => act({ do: "write", text: box.value, from: far });
  box.addEventListener("input", () => { clearTimeout(late); late = setTimeout(send, PAUSE); });
  const into = el("c-select", { label: "Translate into", bare: true, value: seen.typed.lang, options: seen.typed.tongues.map(named) });
  const others = (lang) => { if (lang !== seen.choices.yours) far = lang; };
  others(seen.typed.lang);
  // what was typed since the last pause goes first
  into.addEventListener("change", async (e) => { clearTimeout(late); others(e.detail); await act({ do: "write", text: box.value, from: far }); act({ do: "set", into: e.detail }); });
  const means = el("div", { className: "tr-means", dir: "auto" });
  // what that says in the person's own language: how they see a wrong word in one they don't read
  const back = el("p", { className: "tr-back" });
  const check = el("div", { className: "tr-check" });
  // the other one answers: what was meant is now the text, marked to be typed
  // over, and goes back into the first one's language
  const swap = button("Swap", async () => {
    clearTimeout(late);
    const { yours } = seen.choices;
    const back = seen.typed.lang !== yours ? yours : far || (yours === "en" ? "zh" : "en");
    if (seen.typed.said) box.value = seen.typed.said;
    await act({ do: "write", text: box.value, from: far });
    await act({ do: "set", into: back });
    box.querySelector("textarea")?.select();
  }, { variant: "quiet", size: "small", className: "tr-swap" });
  // for the person opposite to read
  const turn = button("Turn to them", () => { means.classList.toggle("turned"); turn.label = means.classList.contains("turned") ? "Turn back" : "Turn to them"; }, { variant: "secondary", full: true, className: "tr-turn" });
  const copy = button("Copy", async () => {
    try { await navigator.clipboard.writeText(seen.typed.said); toast("Copied"); } catch { fail("Could not copy"); }
  }, { full: true, className: "tr-copy" });
  const close = button("Close", () => { clearTimeout(late); typing = null; act({ do: "clear" }); }, { variant: "secondary", full: true });
  return { box, all: [box, el("div", { className: "tr-into" }, into, swap), means, check, back, turn, copy, close], draw() {
    const t = seen.typed;
    const none = !t.said && !t.draft;
    into.value = t.lang; // text that is in the picked language already goes into the other
    means.replaceChildren(...[
      el("span", { className: "solid", text: t.said }),
      el("span", { className: "grey", text: none && t.working ? "Translating…" : t.draft }),
      t.error ? el("c-notice", { tone: "warn", text: t.error }) : null].filter(Boolean));
    means.lang = none ? "" : t.lang;
    back.textContent = t.back ? `Translated back: ${t.back}` : "";
    back.hidden = !t.back && !t.checking; // its place is kept while it comes
    const yours = t.lang === seen.choices.yours; // read by the person themselves
    check.hidden = !t.doubts.length;
    check.replaceChildren(...(check.hidden ? [] : [el("span", { text: doubted(t.doubts, "en", yours ? "meant" : "both") }),
      ...(yours ? [] : offers(t.doubts, (at) => { openPhrases(); phrases.show(at); }))]));
    copy.disabled = turn.disabled = !t.said || t.working;
    swap.disabled = t.working;
  } };
}

// words that would hurt if they are wrong (docs/design/translator-app.md, Check
// this), in the reader's language: as said, as they should be read, or both
function doubted(doubts, lang, which) {
  const words = wordsOf(lang);
  const one = (d) => (which === "both" && d.said !== d.meant ? `${d.said} (${d.meant})` : d[which === "both" ? "said" : which]) + (d.not ? `, ${words.either}` : "");
  return `${words.check}: ${doubts.map(one).join("; ")}`;
}

// the fixed phrases that say it surely; `use` gets which one
const offers = (doubts, use) => [...new Set(doubts.filter((d) => d.phrase).map((d) => phraseAt(d.thing, d.phrase)))]
  .map((at) => button(`Show: ${phrasesFor(seen.choices.yours, seen.choices.yours)[at][0]}`, () => use(at), { variant: "secondary", size: "small" }));

// one line: what it means to the one reading, solid then grey; before any
// translation, what is being heard. A tap shows what was said, to hear or copy.
// The reader's own (`mine`): what was understood, small; a tap shows what the
// other reads. The same elements for as long as it stands: a press is not lost to a new word
function line(number, lang, from, mine) {
  const key = `${mine} ${number}`; // open in this half, not in the other person's
  const words = wordsOf(lang);
  const said = el("button", { type: "button", dir: "auto", // a whole line of words, tapped for its original
    onclick: () => { if (opened.has(key)) opened.delete(key); else opened.add(key); drawn = ""; draw(); } });
  const acts = el("div", { className: `tr-acts${mine ? " mine" : ""}`, lang },
    seen.voice.can ? button(words.again, () => act({ do: "again", line: number }), { variant: "secondary", size: "small" }) : null,
    button(words.copy, async () => {
      try { await navigator.clipboard.writeText(lines.get(number).said); toast("Copied"); } catch { fail("Could not copy"); }
    }, { variant: "quiet", size: "small" }));
  const node = el("div", {}, said);
  const sure = el("div", { className: "tr-check mine" }); // to be shown instead
  return { node, draw(l) {
    const meant = l.said || l.draft;
    const own = mine || !meant; // as it was said
    const tapped = opened.has(key) && meant;
    // typed: an address is read as it was written too
    const open = (tapped || (l.typed && !mine && meant)) && l.said !== l.heard;
    said.className = `tr-line${mine ? " mine" : meant ? "" : " waiting"}`;
    said.ariaExpanded = String(!!tapped);
    said.lang = mine || meant ? lang : from;
    said.replaceChildren(el("span", { className: "solid", text: own ? l.heard : l.said }), el("span", { className: "grey", text: own ? l.hearing : l.draft }),
      mine && l.back ? el("span", { className: "tr-original", text: `Translated back: ${l.back}` }) : "",
      open ? el("span", { className: "tr-original", text: mine ? l.said + l.draft : l.heard + l.hearing }) : "",
      l.doubts.length ? el("span", { className: "tr-doubt", text: doubted(l.doubts, lang, mine ? "both" : "meant") }) : "");
    const phrases = mine && l.side === "yours" ? offers(l.doubts, async (at) => {
      const [text, fixed] = phrasesFor(lang, from)[at];
      try { await call({ do: "tell", text, fixed, of: l.line }); } catch (e) { fail(e); return; }
      act();
    }) : [];
    if (phrases.length) { sure.replaceChildren(...phrases); node.append(sure); } else sure.remove();
    if (!tapped || !l.said) acts.remove(); else if (!acts.isConnected) node.append(acts);
  } };
}

// what one of the two reads: what the other said, and small between it what was
// understood of their own words, as they speak. It stays the same element
// for the whole talk, and only the lines that changed are drawn again: one who
// went back to an earlier line stays there, also with a finger on it
function pane(reader, lang, from) {
  const list = el("div", { className: "tr-lines" });
  const newest = el("div", { className: "tr-newest", hidden: true }, button(wordsOf(lang).newest, () => { follows = true; toEnd(); }, { variant: "secondary", size: "small" }));
  const node = el("div", { className: `tr-pane ${reader}` }, list, newest);
  newest.lang = lang;
  const shown = new Map(); // line number: what draws it, and what it was drawn from
  let follows = true; // the newest line stays in view
  const toEnd = () => { node.scrollTop = node.scrollHeight; newest.hidden = follows; };
  node.addEventListener("scroll", () => {
    follows = node.scrollHeight - node.clientHeight - node.scrollTop < 24;
    newest.hidden = follows;
  });
  // nothing yet: that it listens, in the reader's language
  const waits = el("p", { className: "tr-listening", lang, text: lang === "zh" ? "正在听…" : "Listening…" });
  // what the phone says aloud itself it does not hear, nor who talks over it. Its
  // place is kept while it may come: the lines do not jump at every sentence
  const speaks = el("p", { className: "tr-speaking", lang, text: lang === "zh" ? "正在朗读，请稍等。" : "Speaking. Please wait a moment." });
  return { node, draw(writes) {
    // who types has the phone in hand
    node.classList.toggle("beside", reader === "theirs" && (seen.choices.beside || writes));
    for (const l of lines.values()) {
      if (!l.side || (l.side === reader && alone())) continue;
      const now = JSON.stringify([l, opened.has(`${l.side === reader} ${l.line}`)]), was = shown.get(l.line);
      if (was?.from === now) continue;
      const it = was?.it ?? line(l.line, lang, from, l.side === reader);
      if (!was) list.append(it.node);
      it.draw(l);
      shown.set(l.line, { it, from: now });
    }
    if (!shown.size && seen.running && !seen.held) list.append(waits); else waits.remove();
    if (seen.running && (seen.speaking || (seen.choices.speak && !seen.voice.earbuds))) list.append(speaks); else speaks.remove();
    speaks.classList.toggle("on", seen.speaking);
    if (follows) toEnd();
  } };
}

// now, as the person's own clock says it, for a saved talk's name; to the second,
// so that two talks saved in one minute are two files
function when() {
  const d = new Date();
  const two = (n) => String(n).padStart(2, "0");
  return `${d.getFullYear()}-${two(d.getMonth() + 1)}-${two(d.getDate())} ${two(d.getHours())}.${two(d.getMinutes())}.${two(d.getSeconds())}`;
}

// where saved talks are found again: Files, in the person's own
async function openSaved(sel) {
  await pickSpace(null);
  go("files", { folder: "Translations", ...(sel ? { sel } : {}) });
}

async function save(closing, called = "") {
  const s = await call({ do: "save", when: when(), called });
  act(closing ? { do: "clear" } : undefined);
  toast(`Saved to Files: ${s.saved}`, "long", [["Open", () => openSaved(s.saved)]]);
}

// asked once what the talk is called; more said in it later goes into the same
// file. `closing`: the words are gone after it, so they can be left too
function saving(closing) {
  if (seen.file) { save(closing).catch(fail); return; }
  const name = el("c-field", { label: "Name (optional)", placeholder: "Hotel, doctor…", maxlength: 60 });
  const keep = button("Save", async () => {
    keep.disabled = true;
    try { await save(closing, name.value); } catch (e) { keep.disabled = false; fail(e); return; }
    p.close();
  });
  name.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing && !keep.disabled) keep.onclick(); });
  const p = popup({ title: closing ? "Save this talk before it closes?" : "Save this talk", className: "small", body: name, foot: [
    closing ? button("Don't save", () => { p.close(); act({ do: "clear" }); }, { variant: "danger" }) : button("Cancel", () => p.close(), { variant: "quiet" }), keep] });
}

// a lecture is listened to: one half, and no second person
const alone = () => seen.choices.listenOnly && !seen.with;

// the talk on the screen: a half for each, and between them what changes
function talk() {
  const c = seen.choices;
  const theirs = seen.with ?? (c.yours === "en" ? "zh" : "en");
  const top = alone() ? null : pane("theirs", theirs, c.yours);
  const between = el("div", { className: "tr-between" }), own = pane("yours", c.yours, theirs);
  // its box stays the same element while the talk goes on around it
  const tell = alone() ? null : tells("yours", wordsOf("en"));
  const answer = seen.with ? tells("theirs", wordsOf(seen.with), seen.with) : null;
  // both type: the first word is the person's own
  if (seen.with && !lines.size) setTimeout(() => { if (talked?.tell === tell && tell.node.hidden) tell.open(); }, 0);
  return { id: seen.talk, tell, answer, all: [top?.node, between, answer?.node, tell?.node, own.node].filter(Boolean), draw() {
    between.replaceChildren(...middle().filter(Boolean));
    top?.draw(answer && !answer.node.hidden);
    own.draw();
  } };
}

// a line typed into the talk by one of the two (`side`), for the other one to read
let telling = {}; // what stands in each one's box, over a Stop and a Start; none once shown
function tells(side, words, lang = "") {
  const box = el("c-field", { label: side === "yours" ? "To show them" : words.write, bare: true, lines: 2, maxlength: 500, placeholder: words.here });
  box.value = telling[side] ?? "";
  box.addEventListener("input", () => { telling[side] = box.value; });
  const hide = () => { node.hidden = true; drawn = ""; draw(); };
  const node = el("div", { className: `tr-tell ${side}`, lang, hidden: !telling[side] }, box, el("div", { className: "tr-acts" },
    button(words.show, async () => {
      if (!box.value.trim()) return;
      const text = box.value;
      try { await call({ do: "tell", text, side }); } catch (e) { fail(e); return; }
      box.value = telling[side] = "";
      hide();
      act();
    }, { size: "small" }),
    button(words.cancel, () => { box.value = telling[side] = ""; hide(); }, { variant: "quiet", size: "small" })));
  return { node, open() {
    node.hidden = !node.hidden;
    // one at a time has the phone
    const others = side === "yours" ? talked?.answer : talked?.tell;
    if (!node.hidden && others) others.node.hidden = true;
    drawn = "";
    draw();
    if (!node.hidden) box.focus();
  } };
}

function middle() {
  const c = seen.choices;
  const bar = el("div", { className: "tr-bar" },
    seen.with ? button(wordsOf(seen.with).write, () => talked?.answer?.open(), { size: "small", className: "tr-answer", lang: seen.with, title: "They type" })
      : seen.running ? button("Stop", () => act({ do: "stop" }), { variant: "danger", size: "small" })
      : button("Start", () => act({ do: "start" }), { size: "small" }),
    button("Aa", () => act({ do: "set", textSize: (c.textSize + 1) % 4 }), { variant: "quiet", size: "small", className: "tr-size", title: "Text size" }),
    seen.unsaved ? button("Save", () => saving(false), { variant: "secondary", size: "small" }) : null,
    alone() ? null : button("Type", () => talked?.tell?.open(), { variant: seen.with ? "primary" : "quiet", size: "small", className: "tr-typing", title: "Type something for them to read" }),
    alone() ? null : button("Turn", () => act({ do: "set", beside: !c.beside }), { variant: "quiet", size: "small", className: "tr-turn", title: c.beside ? "Turn the top half to the person opposite" : "Turn the top half to you" }),
    seen.voice.can && !seen.with ? button("Speak", () => act({ do: "set", speak: !c.speak }), { variant: c.speak ? "primary" : "secondary", size: "small", className: "tr-speak" }) : null,
    seen.running && seen.voice.can && c.speak ? button("Faster", () => act({ do: "set", faster: !c.faster }), { variant: c.faster ? "primary" : "secondary", size: "small", className: "tr-faster" }) : null,
    seen.running ? null : button("Close", () => (seen.unsaved ? saving(true) : act({ do: "clear" })), { variant: "quiet", size: "small" }));
  return [
    bar,
    ...(seen.running ? [] : stopped()),
    seen.held ? el("c-notice", { tone: "warn", text: "A call or another app has the microphone. This goes on after it." }) : null,
    seen.voice.behind ? el("c-notice", { tone: "warn", text: "The voice is behind the text." })
      : seen.behind ? el("c-notice", { tone: "warn", text: "The phone is falling behind." }) : null,
    seen.battery !== null ? el("c-notice", { tone: "warn", text: `${seen.battery}% battery left. If the phone turns off, this talk is lost. To keep it: Stop, then Save.` }) : null,
    seen.noisy ? el("c-notice", { tone: "warn", text: "It is loud here. Move the phone closer to whoever speaks." }) : null,
    seen.lost ? el("c-notice", { tone: "warn", text: "Some speech was not heard." }) : null,
  ];
}

// Built in, so they are there before the download and while it runs: one
// tapped is large for the person opposite, and the phone says it
function phraseList() {
  const said = el("p", { className: "tr-said" });
  const list = el("div", { className: "tr-phrases" });
  const means = el("div", { className: "tr-means turned", dir: "auto" });
  const own = el("p", { className: "tr-said", dir: "auto" });
  let from = seen.choices.yours, to = seen.choices.into || (from === "en" ? "zh" : "en"); // whose words, and who reads them
  if (from === to) to = from === "en" ? "zh" : "en";
  const back = () => { phrases = null; drawn = ""; draw(); };
  const show = ([mine, theirs]) => {
    own.textContent = mine;
    means.textContent = theirs;
    means.lang = to;
    one.hidden = false;
    unsaid.hidden = true;
    all.hidden = true;
    page.scrollTop = 0;
  };
  const turn = button("Turn back", () => { means.classList.toggle("turned"); turn.label = means.classList.contains("turned") ? "Turn back" : "Turn to them"; }, { variant: "secondary", full: true });
  // why it was not said, and where a voice is added
  const unsaid = el("div", { className: "tr-phrase", hidden: true });
  const say = button("Say it", async () => {
    let why = "";
    try { await call({ do: "phrase", text: means.textContent, lang: to }); } catch (e) { why = String(e?.message ?? e); }
    unsaid.hidden = !why;
    unsaid.replaceChildren(...(why ? [el("c-notice", { tone: "warn", text: why }),
      button("Voice settings", () => act({ do: "voiceSettings" }), { variant: "secondary", full: true })] : []));
  }, { full: true, className: "tr-say" });
  const one = el("div", { className: "tr-phrase", hidden: true }, means, own, say, unsaid, turn,
    button("All phrases", () => { one.hidden = true; all.hidden = false; }, { variant: "secondary", full: true }));
  const into = el("c-select", { label: "Their language", bare: true, value: to, options: seen.typed.tongues.map(named) });
  const fill = () => {
    into.value = to;
    const rows = phrasesFor(from, to).map((p) => el("button", { type: "button", className: "tr-row", onclick: () => show(p) }, // two whole lines, each in its own language
      el("span", { dir: "auto", lang: from, text: p[0] }), el("span", { dir: "auto", lang: to, text: p[1] })));
    list.replaceChildren(...GROUPS.flatMap(([about, n]) => [el("h2", { className: "tr-about", text: about }), ...rows.splice(0, n)]));
  };
  const swap = () => { [from, to] = [to, from]; fill(); };
  into.addEventListener("change", (e) => { if (e.detail === from) swap(); else { to = e.detail; fill(); } });
  const all = el("div", { className: "tr-phrase" }, el("div", { className: "tr-into" }, into, button("Swap", swap, { variant: "quiet", size: "small", className: "tr-swap" })), list,
    button("Back", back, { variant: "secondary", full: true }));
  fill();
  return { all: [said, one, all], show: (at) => show(phrasesFor(from, to)[at]), draw() {
    const m = seen.models;
    said.textContent = m.downloading ? `Downloading: ${size(m.here)} of ${size(m.size)}` : "";
    said.hidden = !m.downloading;
    say.hidden = !seen.voice.can;
  } };
}
const openPhrases = () => { phrases = phraseList(); cool(); drawn = ""; draw(); };

// nothing here needs the models now: not read, or their memory given back
function cool() {
  clearTimeout(warms);
  warms = 0;
  warm = false;
  ask({ do: "leave" }).catch(() => {}); // a lock gives them back too
}

function draw() {
  if (!page || !seen) return;
  const talking = seen.running || lines.size > 0 || !!seen.with;
  // drawn again only when what shows has changed: a tap is not lost
  const now = JSON.stringify([seen.choices, seen.models, seen.running, seen.unsaved, seen.with, seen.talk, seen.rev, seen.error, seen.refused, seen.held, seen.speaking, seen.battery, seen.noisy, seen.behind, seen.lost, seen.voice, seen.typed, lines.size]);
  if (now === drawn) return;
  drawn = now;
  const able = seen.models.ready && seen.models.enoughMemory;
  if (!talking && able && seen.typed.text) typing ??= typed(); // come back to
  if (talking || !able) typing = null;
  if (!talking) telling = {};
  if (!talking || talked?.id !== seen.talk) talked = null;
  // read while the languages are chosen: Start then waits for less, or nothing
  if (able && !warm && !phrases && !warms) warms = setTimeout(() => { warms = 0; warm = true; ask({ do: "warm" }).catch(() => {}); }, 1000); // Start says what is wrong
  if (talking) phrases = null;
  if (phrases) {
    page.className = `tr-screen size-${seen.choices.textSize}`;
    if (!page.contains(phrases.all[0])) page.replaceChildren(...phrases.all);
    phrases.draw();
    return;
  }
  if (typing) {
    page.className = `tr-screen typing size-${seen.choices.textSize}`;
    if (!page.contains(typing.box)) page.replaceChildren(...typing.all);
    typing.draw();
    return;
  }
  page.className = `tr-screen${talking ? " talking" : ""}${seen.running ? " running" : ""} size-${seen.choices.textSize}`;
  if (talking) {
    talked ??= talk();
    if (!page.contains(talked.all[0])) page.replaceChildren(...talked.all);
    talked.draw();
    return;
  }
  page.replaceChildren(...(able ? setup() : download(seen.models)).filter(Boolean));
}

// out of sight with nothing going on, their memory is the phone's
document.addEventListener("visibilitychange", () => {
  if (!page || !seen) return;
  if (!document.hidden) { act(); return; }
  if (seen.running) return;
  drawn = "";
  cool();
});

const translate = {
  settings: "translateSettings",
  frame: "app",
  service: "Translate",
  search: false,
  render() {
    page = el("div", { className: "tr-screen" });
    drawn = "";
    act();
    return page;
  },
  leave() {
    clearTimeout(timer);
    clearTimeout(late);
    page = null;
    talked = null;
    typing = null;
    phrases = null;
    // an idle engine gives its memory back; a running talk goes on
    cool();
    // the words stay in the app, not in the page
    seen = null;
    telling = {};
    lines = new Map();
    opened = new Set();
  },
};

export const screens = { translate };
