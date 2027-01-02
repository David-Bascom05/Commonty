// A camera's raw file in the editor (docs/design/photos-types.md): whether it
// is developed near its camera's own picture, or plain. The device says which
// an edit has where the edit does not (photos-core, developed.rs), and the same
// is worked out here for what is shown.
"use strict";

import { plain, same } from "./steps.js";

const none = (r) => same(r, plain());
// an edit saved without a word of it is as it was then
export const lookOfRaw = (recipe, saved) => none(recipe) ? "camera" : recipe.tools?.raw?.look ?? (none(saved) || saved.tools?.raw ? "camera" : "plain");
// the tools the editor's picture is drawn with: the one kept of a photo with a
// plain edit is plain, so without that edit it has to be drawn
export const toolsOfRaw = (recipe, saved) => none(recipe) && !none(saved) && lookOfRaw(saved, saved) === "plain" ? { raw: { v: 1, look: "camera" } } : recipe.tools;
