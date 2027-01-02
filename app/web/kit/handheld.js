// Whether this is a phone: a narrow screen used by a finger, upright or on its
// side. A phone's own layouts (a list over the whole screen, bars at the foot,
// sheets) are for it alone: a computer's window keeps the computer's pages
// however narrow it is. Style sheets ask in the same words; a width alone is
// only for what has to fit (tests/web/handheld.test.mjs)
"use strict";

export const HANDHELD = "(pointer: coarse) and (max-width: 720px), (pointer: coarse) and (max-width: 960px) and (max-height: 500px)";
export const handheld = () => matchMedia(HANDHELD).matches;
