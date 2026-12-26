// A person's face in a list: the picture they set for their friends, or the
// first letter of their name
"use strict";

import { el } from "../../kit/dom.js";

export const avatar = (p) => el("span", { className: "avatar", ariaHidden: "true" }, p.face?.picture
  ? el("img", { className: "people-face", src: `data:image/jpeg;base64,${p.face.picture}`, alt: "" })
  : [...(p.face?.name || p.name || "?")][0].toUpperCase());
