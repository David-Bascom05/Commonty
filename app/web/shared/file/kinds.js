// What a file is, by its name, and the viewer that opens it: the one place
// that says so, for every app. A new viewer is its line here; its module gives
// `show(stage, file, cannot)` (file.js)
"use strict";

const shows = () => import("./shows.js");
const own = (name) => () => shows().then((m) => m[name]);
const drawn = own("drawn");
const KINDS = [
  { kind: "picture", said: "Picture", icon: "photos", ends: "jpg jpeg png gif webp bmp ico avif svg", small: "jpg jpeg png gif webp", view: drawn },
  // what the page can't read itself, as the device draws it
  { kind: "picture", said: "Picture", icon: "photos", ends: "heic", view: own("picture") },
  { kind: "video", said: "Video", icon: "film", ends: "mp4 mov m4v mkv webm avi", view: own("video") },
  { kind: "audio", said: "Audio", icon: "sound", ends: "mp3 m4a flac wav ogg opus aac", view: own("audio") },
  { kind: "model", said: "3D model", icon: "cube", ends: "stl obj 3mf urdf step stp iges igs x_t x_b xmt_txt xmt_bin", view: drawn },
  { kind: "model", said: "3D model", icon: "cube", ends: "fg", words: true, view: drawn },
  { kind: "drawing", said: "Drawing", icon: "retype", ends: "dxf dwg", view: drawn },
  { kind: "drawing", said: "Circuit board", icon: "retype", ends: "kicad_pcb kicad_mod kicad_sch kicad_sym gbr ger gtl gbl gts gbs gto gbo gtp gbp gko gml gm1 gm2 g1 g2 g3 g4 gp1 gp2 drl xln exc", view: drawn },
  { kind: "table", said: "Table", icon: "grid", ends: "csv tsv", words: true, view: drawn },
  { kind: "sheets", said: "Spreadsheet", icon: "grid", ends: "xlsx xlsm ods", view: drawn },
  { kind: "document", said: "Document", icon: "file", ends: "docx docm odt", view: drawn },
  { kind: "markdown", said: "Markdown", icon: "file", ends: "md markdown", view: own("markdownText") },
  { kind: "code", said: "Code", icon: "code", ends: "js mjs ts rs py nix sh toml yaml yml json c h cpp hpp go java rb lua lean css html sql", view: own("code") },
  { kind: "text", said: "Text", icon: "file", ends: "txt log ini conf", view: own("text") },
  { kind: "pdf", said: "PDF", icon: "file", ends: "pdf", view: own("pdf") },
  { kind: "mail", said: "Mail", icon: "mail", ends: "eml" },
];
// a name that says nothing: text when it is text
const OTHER = { kind: "other", said: "File", icon: "file", view: own("text") };
const LANGUAGE = { nix: "Nix", sh: "Shell", py: "Python", yaml: "YAML", yml: "YAML", toml: "TOML", rb: "Ruby", lean: "Lean", sql: "SQL", lua: "Lua" };
const byEnd = new Map(KINDS.flatMap((k) => k.ends.split(" ").map((x) => [x, k])));
// (a second version in a shared space may have a number behind its ending)
const end = (name) => { const n = name.replace(/\.conflict-[0-9a-f]{64}$/, ""); return n.slice(n.lastIndexOf(".") + 1).toLowerCase(); };

const of = (name) => byEnd.get(end(name)) ?? OTHER;
export const kindOf = (name, words = false) => (words ? of(name).said : of(name).kind);
/// Whether a small picture of it can be drawn
export const isDrawn = (name) => (of(name).small ?? "").split(" ").includes(end(name));
/// Whether its text is worth reading beside what is drawn of it
export const hasWords = (name) => of(name).words === true || end(name) === "svg";
export const viewerOf = (name) => of(name).view;
export const iconOf = (name) => of(name).icon;
export const languageOf = (name) => LANGUAGE[end(name)] ?? "";

// names in the person's own order. A computer with no language set (C.UTF-8)
// puts every capital before the small letters: there it is English's
export function inOrder(Collator = Intl.Collator) {
  return new Collator(new Collator().compare("a", "B") > 0 ? "en" : undefined, { numeric: true });
}
