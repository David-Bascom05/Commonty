// Lines kept as Markdown (a button's in Pages), as what is put into a page: kinds,
// words with their marks, ticks and depth
"use strict";

import { lines } from "./lines.js";

export const LINES = ["text", "h1", "h2", "h3", "todo", "bullet", "number", "quote", "code", "divider"];

export const adds = (markdown) => lines(markdown).blocks.filter((b) => LINES.includes(b.type)).map((b) => ({ type: b.type, text: b.text ?? "",
  ...(b.spans ? { spans: b.spans } : {}), ...(b.depth ? { depth: b.depth } : {}), ...(b.type === "todo" ? { checked: Boolean(b.checked) } : {}) }));
