// Notes, the example app of layers.md, shows a stored photo above a note, by
// a part Photos and Pages use too. In its screen (example_screen.js):
//   render() { return el("div", {}, picture(note.photo), ...); }
"use strict";
import { el } from "../../shared/kit/dom.js";
import { ready, screenUrl } from "../../shared/photo/photo.js";
import { invoke, fail } from "../../app.js";

// the shared part knows no app and sends nothing itself: it is handed the call
const session = () => ready(() => invoke("photos", { action: { do: "session" } }));

export function picture(id) {
  const place = el("div", {});
  session().then(() => { place.replaceChildren(el("img", { alt: "", src: screenUrl(id) })); }, fail);
  return place;
}
