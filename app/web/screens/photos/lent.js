// What Monty does in the photo that is open (docs/design/photos.md, Monty in
// the editor): the editor's own tools, as if the person had pressed them, each
// one step that Undo takes back and nothing saved. What is to be taken out is
// only selected: Remove is the person's own press. A photo in Hidden
// or Trash lends him nothing.
"use strict";

import { monty } from "../../kit/monty.js";

const ALL = ["photos.select-in", "photos.take-out", "photos.background", "photos.sharper", "photos.light"];
const STEP = 0.5; // one step of light, in stops
const MOST = 5;

// pressed as the person would: the tab it is done in is the one that is seen
function show(ed, name) {
  const tab = [...ed.stage.parentNode.querySelectorAll(".ph-ed-parts button")].find((b) => b.textContent === name);
  if (tab && tab.getAttribute("aria-selected") !== "true") tab.click();
}

const PLACE = { app: "photos", place: "photos.timeline", title: "Photos", summary: "Photos, one photo open in the editor" };

// `tab`: the Remove tab's own ways; `hidden`: whether it is in Hidden or Trash; `ask`: the device
export function lend(ed, tab, hidden, ask) {
  // nothing done is thrown: he is not to say that he did it
  const none = (why) => { throw new Error(why); };
  async function done(action, { what, how }) {
    if (tab.busy()) none("The photo is busy: ask again in a moment");
    if (action === "photos.light") {
      show(ed, "Adjust");
      const was = ed.tool("exposure")?.amount ?? 0, to = Math.min(MOST, Math.max(-MOST, was + (how === "darker" ? -STEP : STEP)));
      if (to === was) none(`It can't get ${how}.`);
      const { recipe } = await ask({ do: "asked", id: ed.id, recipe: ed.recipe, tools: { adjust: { exposure: to } } });
      const { v, ...set } = recipe.tools?.exposure ?? {};
      ed.use("exposure", v ? set : null, v);
      ed.done();
      return `Made it ${how}. Undo takes it back.`;
    }
    show(ed, "Remove");
    if (action === "photos.sharper") return await tab.sharper() ? "Made it clearer. Undo takes it back." : none("This photo is clear already.");
    if (action === "photos.background") {
      const to = { blur: { blur: 50 }, white: { colour: "#ffffff" }, black: { colour: "#000000" }, own: null }[how];
      if (to === undefined) none("That can't be done here");
      if (!await tab.background(to)) none("I can't tell who stays in front. Select them first.");
      return "Changed the background. Undo takes it back.";
    }
    const n = await tab.select(what, action === "photos.take-out");
    if (!n) none(`I found no “${what}” in this photo.`);
    return `${n} found.${action === "photos.take-out" ? " Press Remove to take out what is shown." : ""}`;
  }
  const off = [monty.hands({ can: () => (hidden() ? [] : ALL), do: done }), monty.state(() => (hidden() ? null : PLACE))];
  return () => off.forEach((f) => f());
}
