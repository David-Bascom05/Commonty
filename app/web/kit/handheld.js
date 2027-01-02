// Whether this is a phone: a narrow screen used by a finger. A phone's own
// layouts (a list over the whole screen, bars at the foot, sheets) are for it
// alone: a computer's window keeps the computer's pages however narrow it is.
// Style sheets ask the same words, `@media (max-width: 720px) and (pointer:
// coarse)`; a width alone is only for what has to fit (handheld.test.mjs)
"use strict";

export const HANDHELD = "(max-width: 720px) and (pointer: coarse)";
export const handheld = () => matchMedia(HANDHELD).matches;
