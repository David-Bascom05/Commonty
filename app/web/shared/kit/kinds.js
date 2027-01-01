// What a file is, by its name: the one place that says so, for every app and
// for the page a link opens (app/links-site). What opens it is shared/file/kinds.js
"use strict";

const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp bmp ico avif svg", small: "jpg jpeg png gif webp" },
  // what the page can't read itself, as the device draws it
  { kind: "picture", said: "Picture", icon: "photos", ends: "heic" },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi" },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac" },
  { kind: "model", said: "3D model", icon: "cube", ends: "stl obj 3mf urdf step stp iges igs x_t x_b xmt_txt xmt_bin" },
  { kind: "model", said: "3D model", icon: "cube", ends: "fg", words: true },
  { kind: "drawing", said: "Drawing", icon: "retype", ends: "dxf dwg" },
  { kind: "drawing", said: "Circuit board", icon: "retype", ends: "kicad_pcb kicad_mod kicad_sch kicad_sym gbr ger gtl gbl gts gbs gto gbo gtp gbp gko gml gm1 gm2 g1 g2 g3 g4 gp1 gp2 drl xln exc" },
  { kind: "table", said: "Table", icon: "grid", ends: "csv tsv", words: true },
  { kind: "sheets", said: "Spreadsheet", icon: "grid", ends: "xlsx xlsm ods" },
  { kind: "document", said: "Document", icon: "file", ends: "docx docm odt" },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown" },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql" },
  { kind: "text", said: "Text", icon: "file", ends: "txt log ini conf" },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf" },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
// a name that says nothing
const OTHER = { kind: "other", said: "File", icon: "file" };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
// (a second version in a shared space may have a number behind its ending)
export const endOf = (name) => { const n = name.replace(/\.conflict-[0-9a-f]{64}$/, ""); return n.slice(n.lastIndexOf(".") + 1).toLowerCase(); };

const of = (name) => byEnd.get(endOf(name)) ?? OTHER;
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
/// Whether a small picture of it can be drawn
export const isDrawn = (name) => (of(name).small ?? "").split(" ").includes(endOf(name));
/// Whether its text is worth reading beside what is drawn of it
export const hasWords = (name) => of(name).words === true || endOf(name) === "svg";
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[endOf(name)] ?? "";
