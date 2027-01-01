// The viewer that opens a file, by its kind (shared/kit/kinds.js), for every app. A
// new viewer is its line here; its module gives `show(stage, file, cannot)`
// (file.js)
"use strict";

import { kindOf, endOf } from "../kit/kinds.js";

export { kindOf, iconOf, languageOf, isDrawn, hasWords } from "../kit/kinds.js";

const shows = () => import("./shows.js");
const own = (name) => () => shows().then((m) => m[name]);
const drawn = own("drawn");
const VIEWS = {
  picture: drawn, model: drawn, drawing: drawn, table: drawn, sheets: drawn, document: drawn,
  video: own("video"), audio: own("audio"), markdown: own("markdownText"), code: own("code"), text: own("text"), pdf: own("pdf"),
  // text when it is text
  other: own("text"),
};
// what the page can't read itself, as the device draws it
const picture = own("picture");
export const viewerOf = (name) => (endOf(name) === "heic" ? picture : VIEWS[kindOf(name)]);

// names in the person's own order. A computer with no language set (C.UTF-8)
// puts every capital before the small letters: there it is English's
export function inOrder(Collator = Intl.Collator) {
  return new Collator(new Collator().compare("a", "B") > 0 ? "en" : undefined, { numeric: true });
}
