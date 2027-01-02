// What Photos offers to correct, of selected photos and in a photo's details
// (docs/design/photos-dates.md). Each dialog comes with its first use.
"use strict";

import { el } from "../../kit/dom.js";
import { fail, invoke, toast } from "../../app.js";
import { addAct } from "./acts.js";
import { addFact, drawAgain } from "./one.js";
import { place } from "./facts.js";
import { full } from "./said.js";

const views = ["timeline", "favourites", "search", "archive", "hidden"];
addAct({ title: "Change date", icon: "calendar", views, does: ({ ids }) => import("./dates.js").then((m) => m.correctDates(ids)) });
addAct({ title: "Change place", icon: "globe", views, does: ({ ids }) => import("./places.js").then((m) => m.correctPlaces(ids)) });
addFact({ name: "Taken", at: 10, shows: (d) => full({ taken: d.taken, offset: d.offset_minutes, sure: d.sure }),
  act: { title: "Change", about: "Change the date", does: ({ id }) => import("./dates.js").then((m) => m.correctDates([id], { done: () => drawAgain(id) })) } });
addFact({ name: "Place", at: 40, shows: (d, one) => place(d) || (one.readOnly ? "" : "Not known"),
  act: { title: "Change", about: "Change the place", does: ({ id }) => import("./places.js").then((m) => m.correctPlaces([id], { done: () => drawAgain(id) })) } });
// what the file itself says, once something else was said, and a copy of it that says the new
const copy = (id) => invoke("photos", { action: { do: "download", id, what: "corrected" } }).then((r) => { if (r?.saved) toast("Saved"); }, fail);
addFact({ name: "In the file", at: 41, shows: ({ inFile: f }, one) => f && el("span", {}, `${full(f)}, ${place(f) || "no place"}`,
  f.copy && !one.readOnly ? el("c-button", { label: "Save a corrected copy", size: "small", variant: "quiet", onclick: () => copy(one.id) }) : null) });
