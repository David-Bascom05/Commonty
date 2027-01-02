// What a part of Photos adds to what can be done with selected photos
// (docs/design/photos-everyday.md). The part's own file says it once, as it
// is read, and nothing in select.js changes:
//   addAct({ title: "Collage", icon: "grid", most: 200, does: ({ ids }) => go("photoCollage", { ids }) });
"use strict";

const ALL = ["timeline", "favourites", "search", "person", "hidden"];
const acts = [];

// `title`, `icon`: words and a kit icon, or `(entries) => ` either, when they
//   follow what is selected;
// `views`: where it is offered, of "timeline", "favourites", "search",
//   "person" (one's photos), "hidden", "trash", "hiddenTrash" or a view of one's own. Left out: all but
//   the two of Trash;
// `least`, `most`: how many photos it takes, 1 and no end when left out. With
//   fewer or more it stands there and cannot be pressed;
// `bar`: on a computer it has a button of its own in the bar. Without, and on
//   a phone, it is under More;
// `foot`: on a phone it is one of those along the foot of the open photo;
// `one`: also in the viewer, for the one photo shown (one.js says what such
//   an act can have besides: `fits`, `on`, `key`);
// `does({ ids, entries, view, at, move, done })`: the photos in the order they were
//   taken up, the view as `go("photos", { view, at })` takes it, and how far
//   it is scrolled; `move("archive", { on })` is what many.js knows done to
//   them, those that leave the view gone from it at once. Selecting ends once
//   it is done, unless it gives false (the person thought better of it, or is
//   asked first: then `done` ends it). What it throws is shown.
export function addAct({ title, icon, views = ALL, least = 1, most = Infinity, bar = false, foot = false, one = false, many = true, fits: has = () => true, on = null, key = null, does }) {
  if (!title || !icon || typeof does !== "function") throw new Error("an act has a title, an icon and what it does");
  acts.push({ title, icon, views, least, most, bar, foot, one, many, has, on, key, does });
}

// those of a view, for many photos or for the one shown; a search is one
// whatever was typed, and a person whoever it is
const of = (view) => acts.filter((a) => a.views.includes(/^(search|person)\//.exec(view)?.[1] ?? view));
export const actsFor = (view) => of(view).filter((a) => a.many);
export const actsForOne = (view) => of(view).filter((a) => a.one && a.least <= 1);
export const fits = (a, n) => n >= a.least && n <= a.most;
export const said = (what, entries) => (typeof what === "function" ? what(entries) : what);
