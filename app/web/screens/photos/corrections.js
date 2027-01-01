// What Photos offers to correct, of selected photos and in a photo's details
// (docs/design/photos-dates.md). Each dialog comes with its first use.
"use strict";

import { addAct } from "./acts.js";
import { addFact, drawAgain } from "./one.js";
import { full } from "./said.js";

addAct({ title: "Change date", icon: "calendar", does: ({ ids }) => import("./dates.js").then((m) => m.correctDates(ids)) });
addFact({ name: "Taken", at: 10, shows: (d) => full({ taken: d.taken, offset: d.offset_minutes, sure: d.sure }),
  act: { title: "Change", about: "Change the date", does: ({ id }) => import("./dates.js").then((m) => m.correctDates([id], { done: () => drawAgain(id) })) } });
