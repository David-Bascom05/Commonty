// What fits something read in a picture, for every app that shows one: a
// number is called, an address shown, a date saved (app/tauri/src/fits_open.rs)
"use strict";

import { fail, go, invoke, toast } from "./app.js";

export const openFit = (kind, value, line) => (kind === "mail" ? go("compose", { to: value, title: "New email" }) : invoke("open_fit", { asked: { kind, value, line } }).then((r) => r?.saved && toast("Saved. Open it to add it to your calendar.", "long"), fail));
