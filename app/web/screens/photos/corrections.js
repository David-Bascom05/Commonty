// What Photos offers to correct of selected photos (docs/design/photos-dates.md).
// Each dialog comes with its first use.
"use strict";

import { addAct } from "./acts.js";

addAct({ title: "Change date", icon: "calendar", does: ({ ids }) => import("./dates.js").then((m) => m.correctDates(ids)) });
addAct({ title: "Change place", icon: "globe", does: ({ ids }) => import("./places.js").then((m) => m.correctPlaces(ids)) });
