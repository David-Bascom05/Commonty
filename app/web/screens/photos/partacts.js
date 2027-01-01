// What the parts of Photos add to what can be done with selected photos
// (acts.js), in one list: this is the order of More.
"use strict";

import { addAct } from "./acts.js";
import { go, fail } from "../../app.js";

const SHOWN = ["timeline", "favourites", "search", "archive"];
addAct({ title: "Date", icon: "calendar", views: SHOWN, does: ({ ids, done }) => { import("./dates.js").then((m) => m.correctDates(ids, { done })).catch(fail); return false; } });
addAct({ title: "Place", icon: "globe", views: SHOWN, does: ({ ids, done }) => { import("./places.js").then((m) => m.correctPlaces(ids, { done })).catch(fail); return false; } });
addAct({ title: "Compare", icon: "board", least: 2, views: SHOWN, does: ({ ids, view, at }) => { go("photoCompare", { groups: [{ ids }], back: ["photos", { view, at }] }); } });
