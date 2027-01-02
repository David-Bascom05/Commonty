// Sending photos to others (docs/design/photos-everyday.md, In and out): one
// list, from the viewer and for selected photos alike. It has the families'
// libraries and the shared albums, new or there already; other ways out add
// their row from a file of their own:
//   addWay({ title: "Copy link", icon: "link", does: ({ ids, entries }) => ... });
"use strict";

import { fail } from "../../app.js";
import { spaceList } from "../../space.js";
import { chooseAlbum } from "./pick.js";

const ways = [];

// `fits({ ids, entries })`: whether these can go that way at all
export function addWay({ title, icon, fits = () => true, does }) {
  if (!title || !icon || typeof does !== "function") throw new Error("a way out has a title, an icon and what it does");
  ways.push({ title, icon, fits, does });
}

const spaces = () => spaceList().filter((s) => s.id && s.sections.includes("photos"));
const of = (what) => ways.filter((w) => w.fits(what));
// whether there is anybody to send these to, or a way
export const shares = (what) => spaces().length > 0 || of(what).length > 0;

// `done()` once they are where they were sent
export function share(what, done = () => {}) {
  chooseAlbum(what.ids, done, { spaces: spaces(),
    ways: of(what).map((w) => ({ ...w, does: () => Promise.resolve().then(() => w.does(what)).then((r) => { if (r !== false) done(); }, fail) })) });
}
