// The pen of a canvas that a person looks at. Android's web view does not
// always paint one that the graphics card keeps, though its pixels are right:
// there it is kept in memory, and is painted.
"use strict";

import { onPhone } from "./phone.js";

export const pen = (canvas) => canvas.getContext("2d", { willReadFrequently: onPhone() });
