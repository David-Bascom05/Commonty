// What a file is, by its name, and the viewer that opens it: the one place
// that says so. A new viewer is its line here; its module gives
// `show(stage, t, cannot)` and may return its stop
"use strict";

const shows = () => import("./shows.js");
const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp bmp avif heic svg", drawn: "jpg jpeg png gif webp", view: () => shows().then((m) => m.picture) },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi", view: () => shows().then((m) => m.video) },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac", view: () => shows().then((m) => m.audio) },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown", view: () => shows().then((m) => m.markdownText) },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql", view: () => shows().then((m) => m.code) },
  { kind: "text", said: "Text", icon: "file", ends: "txt log csv ini conf", view: () => shows().then((m) => m.text) },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf", view: () => import("./pdf.js").then((m) => m.pdf) },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
// a name that says nothing: text when it is text
const OTHER = { kind: "other", said: "File", icon: "file", view: () => shows().then((m) => m.text) };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
// (a second version in a shared space may have a number behind its ending)
const end = (name) => { const n = name.replace(/\.conflict-[0-9a-f]{64}$/, ""); return n.slice(n.lastIndexOf(".") + 1).toLowerCase(); };

const of = (name) => byEnd.get(end(name)) ?? OTHER;
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
/// Whether a small picture of it can be drawn
export const isDrawn = (name) => (of(name).drawn ?? "").split(" ").includes(end(name));
export const viewerOf = (name) => of(name).view;
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[end(name)] ?? "";

// names in the person's own order. A computer with no language set (C.UTF-8)
// puts every capital before the small letters: there it is English's
export function inOrder(Collator = Intl.Collator) {
  return new Collator(new Collator().compare("a", "B") > 0 ? "en" : undefined, { numeric: true });
}
