// Reads a .fg file away from the page (open.js).
"use strict";

import { serve } from "./read/given.js";
import { fg } from "./read/fg.js";

serve(["fg"], ({ now }) => postMessage({ is: "done", ...fg(now) }));
