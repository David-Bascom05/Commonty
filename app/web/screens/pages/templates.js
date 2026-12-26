// Ready-made lines for "/template": each a kind and words
"use strict";

const h = (text) => ({ type: "h2", text }), t = (text = "") => ({ type: "text", text }), todo = (text = "") => ({ type: "todo", text }), dot = (text = "") => ({ type: "bullet", text });
const days = () => Array.from({ length: 7 }, (_, i) => new Date(2024, 0, 1 + i).toLocaleDateString(undefined, { weekday: "long" }));

export const READY = [
  { sign: "comment", name: "Meeting notes", lines: () => [t(new Date().toLocaleDateString(undefined, { dateStyle: "long" })), h("Who was there"), dot(), h("What we talked about"), dot(), h("What we decided"), dot(), h("What to do"), todo()] },
  { sign: "clock", name: "Week plan", lines: () => days().flatMap((d) => [h(d), todo()]) },
  { sign: "check", name: "Project plan", lines: () => [h("Goal"), t(), h("Steps"), todo(), todo(), todo(), h("Open questions"), dot(), h("Links"), dot()] },
  { sign: "file", name: "Trip", lines: () => [h("When and where"), t(), h("Booked"), todo("Travel"), todo("Place to stay"), h("To pack"), todo(), h("Things to see"), dot()] },
  { sign: "menu", name: "Recipe", lines: () => [h("Ingredients"), dot(), h("Steps"), { type: "number", text: "" }, h("Notes"), t()] },
];
