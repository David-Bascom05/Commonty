// Archive (docs/design/photos-archive.md): what is done with photos selected,
// and with the one shown.
"use strict";

import { addAct } from "./acts.js";
import { drawAgain } from "./one.js";
import { many } from "./many.js";
import { forgetMonths } from "./photos.js";
import { ARCHIVED, archiveWords, every, kept, stays } from "./leaves.js";

// for many and for the one shown (one.js). In an album, in Favourites and in a
// search it stays where it is, and says what it is now
addAct({ title: archiveWords, icon: "archive", bar: true, one: true, views: ["timeline", "favourites", "search", "archive"],
  on: ({ entry }) => Boolean(entry.flags & ARCHIVED),
  does: async ({ entries, view, move, one }) => {
    const on = !kept(entries);
    if (!one) return move("archive", { on });
    if (!one.album && !stays("archive", view, on)) return one.away("archive", on, every([one.entry])); // a closed series whole
    const e = one.entry, now = (is) => { e.flags = is ? e.flags | ARCHIVED : e.flags & ~ARCHIVED; forgetMonths(); drawAgain(e.id); };
    if ((await many("archive", [e.id], { on, undone: () => now(!on) })).length) now(on);
  } });
