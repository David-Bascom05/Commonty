// Which of the person's own templates a page is offered (start.js draws them)
"use strict";

export const blank = (page, tree) => page.blocks.every((b) => b.type === "text" && !b.text?.trim()) && !tree.some((n) => n.parent === page.id);
// those a page can be made of: they stand in the same part of the list
export const mine = (tree, page) => { const at = tree.find((n) => n.id === page); return at && !at.row && !at.template ? tree.filter((n) => n.template && n.section === at.section && n.id !== page) : []; };
