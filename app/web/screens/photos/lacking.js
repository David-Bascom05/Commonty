// What this system lacks to show a photo (docs/design/photos-types.md, HEIC):
// said where the photo would be and in its details, and pressed it opens where
// to get it.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";

const need = () => el("c-button", { label: "Needs Microsoft\u2019s HEVC extension", variant: "secondary", size: "small",
  onclick: () => invoke("photos", { action: { do: "hevcStore" } }).catch(fail) });

// of what `shot` says, for the details
export const lacks = (s) => s.needs === "hevc" ? el("div", { className: "ph-fact" }, el("span", { text: "HEIC" }), need()) : null;
// and in place of the photo; null where nothing is lacking
export const lacking = (id) => invoke("photos", { action: { do: "shot", id } }).then((s) => s.needs === "hevc" ? el("div", { className: "empty" }, need()) : null, () => null);
