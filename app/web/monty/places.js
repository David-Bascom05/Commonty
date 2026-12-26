"use strict";

// Where Monty's places are in this window (docs/design/monty.md, Places): each
// one's screen and what it is given. A place of the registry that is not here
// needs something named first (a file, an album, a repository) or has no page
// of its own: he is not told of it, so he never offers what does not open. A
// test in app/tauri/src/monty.rs holds every line to the registry.

import { PLACES as OWN } from "../screens/monty-w9.js";

export const PLACES = {
  "files.home": ["files", { folder: "" }],
  "photos.timeline": ["photos", {}],
  "photos.favourites": ["photos", { view: "favourites" }],
  "photos.hidden": ["photos", { view: "hidden" }],
  "photos.trash": ["photos", { view: "trash" }],
  "photos.albums": ["photoAlbums", {}],
  "photos.map": ["photoMap", {}],
  "photos.import": ["photoImport", {}],
  "photos.backup": ["photoSettings", {}],
  "movies.all": ["movies", { tab: "all" }],
  "movies.films": ["movies", { tab: "films" }],
  "movies.shows": ["movies", { tab: "shows" }],
  "mail.inbox": ["mail", { folder: "inbox" }],
  "mail.sent": ["mail", { folder: "sent" }],
  "mail.spam": ["mail", { folder: "spam" }],
  "mail.compose": ["compose", {}],
  "mail.aliases": ["addresses", {}],
  "git.repos": ["git", { to: "/" }],
  "git.new-repo": ["git", { to: "/new" }],
  "music.home": ["music", { view: { kind: "home" } }],
  "music.settings": ["musicSettings", {}],
  "pages.home": ["pages", {}],
  "pages.settings": ["pagesSettings", {}],
  "projects.my-issues": ["projects", { place: { kind: "mine" } }],
  "projects.inbox": ["projects", { place: { kind: "inbox" } }],
  "projects.roadmap": ["projects", { place: { kind: "roadmap" } }],
  "projects.time": ["projects", { place: { kind: "time" } }],
  "projects.reports": ["projects", { place: { kind: "reports" } }],
  "projects.notifications": ["projects", { place: { kind: "notify" } }],
  "passwords.browse": ["passwords", { tab: "items" }],
  "passwords.sends": ["passwords", { tab: "sends" }],
  "passwords.emergency": ["passwords", { tab: "emergency" }],
  "passwords.settings": ["passwordsSettings", {}],
  "passwords.import-export": ["passwordsSettings", { page: "import" }],
  "passwords.bitwarden-apps": ["passwordsSettings", { page: "apps" }],
};

// the places this window can open
export function can(has) {
  return [...Object.keys(OWN).filter((id) => has(OWN[id][0])), ...Object.keys(PLACES).filter((id) => has(PLACES[id][0]))];
}

export function target(place, has = () => true) {
  if (typeof place !== "string" || !Object.hasOwn(PLACES, place) || !has(PLACES[place][0])) return null;
  const [screen, params] = PLACES[place];
  return { screen, params: { ...params } };
}

export function install(go, has) {
  document.addEventListener("monty-go", (e) => {
    const t = target(e.detail?.place, has);
    if (t) go(t.screen, t.params);
  });
}
