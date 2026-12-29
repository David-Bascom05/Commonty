// Whom a chat can be shared with (app/web/screens/ai/share.js), cut from it:
// only a space that takes files from this person
//   node --test tests/web/ai_share.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";

const text = readFileSync(new URL("../../app/web/screens/ai/share.js", import.meta.url), "utf8");
const cut = text.slice(text.indexOf("const spaces = "), text.indexOf("const some = ")).replace("export ", "");
const of = (...list) => new Function("spaceList", `${cut}; return [canShare(), spaces().map((s) => s.title)];`)(() => list);

test("a chat is offered only to a space that takes files", () => {
  const own = { id: null, title: "sam", sections: ["files"] };
  const home = { id: "b1", title: "home", sections: ["files", "git"], adds: true };
  assert.deepEqual(of(own, home, { ...home, title: "looks", adds: false }, { ...home, title: "code", sections: ["git"] }), [true, ["home"]]);
  assert.deepEqual(of(own, { ...home, adds: false }), [false, []]);
});
