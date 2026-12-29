// What a file is, by its name, for the page a link opens (app/links-site),
// which draws these kinds alone. The app's own list: file/kinds.js
"use strict";

const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp bmp avif heic svg" },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi" },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac" },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown" },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql" },
  { kind: "text", said: "Text", icon: "file", ends: "txt log csv ini conf" },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf" },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
// a name that says nothing
const OTHER = { kind: "other", said: "File", icon: "file" };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
export const endOf = (name) => name.slice(name.lastIndexOf(".") + 1).toLowerCase();

const of = (name) => byEnd.get(endOf(name)) ?? OTHER;
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[endOf(name)] ?? "";
