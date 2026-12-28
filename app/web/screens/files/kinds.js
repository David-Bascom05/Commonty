// The viewer that opens a file, by its kind (shared/kinds.js). A new viewer is
// its line here; its module gives `show(stage, t, cannot)` and may return its
// stop
"use strict";

import { kindOf } from "../../shared/kinds.js";

export { kindOf, iconOf, languageOf } from "../../shared/kinds.js";

const shows = () => import("./shows.js");
const VIEWS = {
  markdown: () => shows().then((m) => m.markdownText),
  code: () => shows().then((m) => m.code),
  text: () => shows().then((m) => m.text),
  pdf: () => import("./pdf.js").then((m) => m.pdf),
  // text when it is text
  other: () => shows().then((m) => m.text),
};
export const viewerOf = (name) => VIEWS[kindOf(name)];
