// Where collages start from outside their own page (docs/design/photos.md,
// Collages): selected photos, and an album.
"use strict";

import { go, invoke } from "../../../app.js";
import { addAct } from "../acts.js";
import { some, said } from "./good.js";

const MOST = 200; // on one page (core/photos/collage, MOST_TILES)

addAct({ title: "Collage", icon: "grid", most: MOST,
  does: ({ ids, view, at }) => go("photoCollage", { ids, hidden: view === "hidden", back: { name: "photos", params: { view, at } } }) });

// What is said as photos go to Trash, of the collages that have them: those
// keep their picture of each.
export async function keptIn(ids) {
  const has = [];
  for (let i = 0; i < ids.length; i += MOST) has.push(...await invoke("photos", { action: { do: "collagesWith", ids: ids.slice(i, i + MOST) } }));
  return said(has);
}

export const ofAlbum = (id, name, entries) => go("photoCollage", { ids: some(entries), title: name, back: { name: "photoAlbum", params: { album: id } } });
