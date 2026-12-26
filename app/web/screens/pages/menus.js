// The kit's menu, read when one is first opened and not before login
"use strict";

import { fail } from "../../app.js";

export const menu = (...a) => import("../../kit/menu.js").then((m) => m.menu(...a)).catch(fail);
