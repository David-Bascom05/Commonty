// What the parts of Photos add to what can be done with selected photos
// (acts.js), in one list: this is the order of More.
"use strict";

import { addAct } from "./acts.js";
import { go } from "../../app.js";

const SHOWN = ["timeline", "favourites", "search", "archive"];
addAct({ title: "Date", icon: "calendar", views: SHOWN, does: ({ ids, done }) => { import("./dates.js").then((m) => m.correctDates(ids, { done })); return false; } });
addAct({ title: "Compare", icon: "board", least: 2, views: SHOWN, does: ({ ids, view, at }) => { go("photoCompare", { groups: [{ ids }], back: ["photos", { view, at }] }); } });
