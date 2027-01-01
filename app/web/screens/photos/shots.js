// What a phone's or a camera's shot has besides the photo shown (photos.md,
// Photo types): the short film of a motion photo, and the other files of the
// same shot, a RAW or what a portrait was made from.
"use strict";

import { addFact, addViewAct } from "./one.js";
import { noted } from "./photos.js";

addViewAct({ title: "Play the moment", icon: "play", fits: (o) => o.entry.media === 4, does: ({ one }) => {
  const film = one.play();
  // the photo again at its end. The player leaves a film open there, waiting
  // for more (shared/video), so that is an end too
  const over = () => { if (film.isConnected && !film.seeking && film.currentTime > 0 && film.duration - film.currentTime < 0.3) one.swap(one.entry); };
  for (const e of ["ended", "waiting"]) film?.addEventListener(e, over);
} });

addFact({ name: "Same shot", at: 85, shows: (d) => d.shots?.map((s) => s.name).join(", "),
  act: { title: "Show", about: "Show the next file of this shot", does: (one, d) => one.swap(noted([d.shots[0]])[0]) } });
