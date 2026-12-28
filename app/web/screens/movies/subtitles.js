// Subtitles as a player draws them, and languages by their names
"use strict";

// Our own WebVTT (subtitles.rs `vtt`): its cues' times and text
export function parseVtt(text) {
  const secs = (s) => { const p = s.trim().split(":").map(Number); return p.reduce((a, x) => a * 60 + x, 0); };
  const out = [];
  for (const block of String(text).replace(/\r/g, "").split(/\n\n+/)) {
    const lines = block.split("\n");
    const i = lines.findIndex((l) => l.includes("-->"));
    if (i < 0) continue;
    const [a, b] = lines[i].split("-->");
    const from = secs(a), to = secs(b.trim().split(/\s/)[0]);
    const words = lines.slice(i + 1).join("\n").replace(/<[^>]*>/g, "").trim();
    if (words && Number.isFinite(from) && to > from) out.push({ from, to, text: words });
  }
  return out;
}

// a language as video files name it ("eng"), whether a file said "en" or "eng"
const THREE = { en: "eng", fr: "fre", fra: "fre", de: "ger", deu: "ger", es: "spa", it: "ita", pt: "por", nl: "dut", nld: "dut", sv: "swe",
  no: "nor", nb: "nor", da: "dan", fi: "fin", pl: "pol", ru: "rus", zh: "chi", zho: "chi", ja: "jpn", ko: "kor", ar: "ara", hi: "hin",
  tr: "tur", el: "gre", ell: "gre", he: "heb" };
const lang3 = (c) => { const l = (c || "").toLowerCase(); return THREE[l] ?? l; };
// "fre" or "fr": the language's own name, as the system names it
// Matroska names languages by their bibliographic codes ("ger"), which the
// system's names know by their terminology codes ("deu")
const TERM = { ger: "deu", fre: "fra", dut: "nld", chi: "zho", gre: "ell", cze: "ces", rum: "ron", per: "fas", arm: "hye", baq: "eus",
  bur: "mya", geo: "kat", ice: "isl", mac: "mkd", mao: "mri", may: "msa", slo: "slk", tib: "bod", wel: "cym", alb: "sqi" };
// and in English where the system has no names (a window without its
// locale data said "eng" and "ger")
const NAMES = { eng: "English", deu: "German", fra: "French", spa: "Spanish", ita: "Italian", nld: "Dutch", pol: "Polish", por: "Portuguese",
  rus: "Russian", vie: "Vietnamese", zho: "Chinese", jpn: "Japanese", kor: "Korean", ara: "Arabic", hin: "Hindi", tur: "Turkish", ell: "Greek",
  heb: "Hebrew", swe: "Swedish", nor: "Norwegian", dan: "Danish", fin: "Finnish", ces: "Czech", hun: "Hungarian", ron: "Romanian", ukr: "Ukrainian" };
export function langName(code) {
  if (!code || code === "und") return "";
  const c = TERM[code.toLowerCase()] ?? code.toLowerCase();
  const own = NAMES[c] ?? NAMES[lang3(c)];
  let named = "";
  try { named = new Intl.DisplayNames([navigator.language || "en", "en"], { type: "language" }).of(c) || ""; } catch { /* no names here */ }
  return named && named.toLowerCase() !== c ? named : own ?? code;
}
