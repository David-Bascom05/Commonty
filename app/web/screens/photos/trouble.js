// What went wrong in Photos, where it went wrong: a few words, Try again and
// the kit's Copy details.
"use strict";

import { beside, failure, keep } from "../../kit/failure.js";

export function trouble(node, words, e, retry) {
  node.replaceChildren(words, ...beside(keep(failure(e)), { retry }));
  return node;
}
