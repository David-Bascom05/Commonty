// The kit's menu, read when one is first opened and not before login.
// `fail`: the host's, told when it cannot be read
"use strict";

export const menus = (fail) => (...a) => import("../../kit/menu.js").then((m) => m.menu(...a)).catch(fail);
