// The kit's menu, read when one is first opened and not before login
"use strict";

import { fail } from "../../app.js";

// (a function by name: a screen that is read before this one has it already)
export function menu(...a) { return import("../../kit/menu.js").then((m) => m.menu(...a)).catch(fail); }
