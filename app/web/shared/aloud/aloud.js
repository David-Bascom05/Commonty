// Reading a text aloud with the system's own voice (docs/design/ai.md, Voice):
// only one that needs no network, nothing of ours downloaded, and only when
// pressed. One text at a time; it stops at a lock, before the keys are gone
"use strict";

// what speaks where the window cannot: getVoices, speak and cancel, as the window's own has them
let other = null;
export function speakWith(it) { other = it; told(); }
const local = (s) => { try { return s?.getVoices().filter((v) => v.localService === true) ?? []; } catch { return []; /* a window that cannot speak */ } };
const synth = () => (other && !local(globalThis.speechSynthesis).length ? other : globalThis.speechSynthesis);
const base = (tag) => { const b = String(tag).toLowerCase().split(/[-_]/)[0]; return { cmn: "zh", zho: "zh", nb: "no", nn: "no", iw: "he" }[b] ?? b; };

// the voices on this device itself. `localService` false: its words go to a server
export const voices = () => local(synth());

const LETTERS = [["ja", /[\u3040-\u30ff]/g], ["ko", /[\uac00-\ud7af]/g], ["zh", /[\u4e00-\u9fff]/g], ["ru", /[\u0400-\u04ff]/g], ["ar", /[\u0600-\u06ff]/g],
  ["he", /[\u0590-\u05ff]/g], ["el", /[\u0370-\u03ff]/g], ["hi", /[\u0900-\u097f]/g], ["th", /[\u0e00-\u0e7f]/g]];
const WORDS = {
  en: "the and is are of to with you that this for it not can", de: "der die das und ist sind nicht mit ein eine zu auf für sie den",
  fr: "le les des et est une dans pour pas vous que qui avec du sur", es: "el los las y es una con por para que del se como más su",
  it: "il gli di e è una che per con non del della sono si come", pt: "o os as e é uma com para que não do da em você se",
  nl: "de het een en is van niet met je dat voor op zijn te ook",
};
// The language of a text by its letters, or by its small words; "" where they do not tell
export function languageOf(text) {
  const all = (text.match(/\p{L}/gu) ?? []).length;
  for (const [lang, of] of LETTERS) {
    const n = (text.match(of) ?? []).length;
    // Japanese is written with Chinese signs too: its own say it
    if (n && n > all * (lang === "ja" ? 0.1 : 0.4)) return lang === "ru" && /[іїєґ]/i.test(text) ? "uk" : lang;
  }
  const said = text.toLowerCase().match(/\p{L}+/gu) ?? [];
  const found = Object.entries(WORDS).map(([lang, w]) => { const set = new Set(w.split(" ")); return [lang, said.filter((x) => set.has(x)).length]; }).sort((a, b) => b[1] - a[1]);
  return found[0][1] >= 2 && found[0][1] > found[1][1] ? found[0][0] : "";
}

// The voice for a text in `lang`, the person's own way of speaking it first. A
// text whose language is not known is read by the voice of theirs, or the system's first
export function voiceFor(lang, all, own = globalThis.navigator?.language ?? "") {
  const best = (vs) => vs.find((v) => v.lang.replace("_", "-").toLowerCase() === own.toLowerCase()) ?? vs.find((v) => v.default) ?? vs[0];
  const of = (l) => all.filter((v) => base(v.lang) === l);
  return lang ? best(of(lang)) : best(of(base(own))) ?? best(all);
}

const BLOCKS = new Set(["P", "LI", "UL", "OL", "H1", "H2", "H3", "H4", "H5", "H6", "BLOCKQUOTE", "TABLE", "THEAD", "TBODY", "TR", "TD", "TH", "DIV", "HR", "BR"]);
const clean = (s) => s.replace(/\s*\(https?:\/\/[^)\s]*\)/g, "").replace(/https?:\/\/(?:www\.)?([^/\s)]+)\S*/g, "$1").replace(/\p{Extended_Pictographic}|\ufe0f/gu, "").replace(/\s+/g, " ").trim();
const LONG = 240;

// What is said of a drawn text, piece by piece: its words by paragraph and
// sentence. A program is not read, nor an address whole
export function pieces(node) {
  const out = [];
  let line = "";
  const flush = () => {
    let piece = "";
    for (const s of clean(line).split(/(?<=[.!?…])\s+|(?<=[。！？])/)) {
      if (piece && piece.length + s.length > LONG) { out.push(piece); piece = ""; }
      piece = piece ? `${piece} ${s}` : s;
    }
    if (/[\p{L}\p{N}]/u.test(piece)) out.push(piece);
    line = "";
  };
  const walk = (n) => {
    if (n.nodeType === 3) { line += n.data; return; }
    if (n.tagName === "PRE" || n.classList?.contains("ai-code")) { flush(); return; }
    const block = BLOCKS.has(n.tagName);
    if (block) flush();
    for (const c of n.childNodes) walk(c);
    if (block) flush();
  };
  walk(node);
  flush();
  return out;
}

let now = null; // { id, by, say }: `say` is kept, or a window may forget it half way
const told = () => globalThis.dispatchEvent?.(new Event("commonty-aloud"));
export const reads = (id) => now?.id === id;

export function hush() {
  if (!now) return;
  const { by } = now;
  now = null;
  by.cancel();
  told();
}

// Reads `texts` from the first to the last. `failed`: the voice gave up, or
// there is none for the language, which it is given then
export function read(id, texts, failed) {
  hush();
  if (!texts.length) return;
  const by = synth(), lang = languageOf(texts.join(" ")), voice = voiceFor(lang, voices());
  if (!voice) { failed(lang); return; }
  const mine = now = { id, by, say: null };
  let at = 0;
  const next = () => {
    if (now !== mine) return;
    if (at === texts.length) { now = null; told(); return; }
    mine.say = Object.assign(by === other ? { text: texts[at++] } : new SpeechSynthesisUtterance(texts[at++]), { voice, lang: voice.lang, onend: next,
      onerror() { if (now === mine) { hush(); failed(""); } } });
    by.speak(mine.say);
  };
  next();
  told();
}

// every lock and every closing from outside the page says so first; the page's own lock says it after
for (const e of ["commonty-ending", "commonty-locked"]) globalThis.addEventListener?.(e, hush);
// some windows learn of their voices only after they were asked
try { voices(); globalThis.speechSynthesis?.addEventListener?.("voiceschanged", told); } catch { /* a window that cannot speak */ }
