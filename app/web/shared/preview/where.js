// A link of a document: pressed, it says where it leads, to be copied. The
// words of a link are the file's own, and may say something else.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import "../../kit/button.js";
import { popover } from "../../kit/popover.js";

adopt("preview-where", `
.pv-where { display: flex; align-items: center; gap: var(--s3); max-width: min(440px, 86vw); padding: var(--s2) var(--s3); font-size: var(--t-sm); }
.pv-where span { min-width: 0; overflow-wrap: anywhere; user-select: text; }
`);

export function where(anchor, address) {
  const copy = el("c-button", { label: "Copy", size: "small", variant: "secondary", onclick: () => navigator.clipboard.writeText(address).then(() => { copy.label = "Copied"; }, () => getSelection().selectAllChildren(said)) });
  const said = el("span", { text: address });
  popover(anchor, { label: "Where this link leads", body: el("div", { className: "pv-where" }, said, copy) });
}
