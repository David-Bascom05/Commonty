// The example of a shared part in docs/design/layers.md, on a stand-in for the
// page and with the shared part itself, so a change to that part shows here
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";

const calls = [], failed = [];
let answer;
globalThis.window = {};
globalThis.devicePixelRatio = 1;
const part = await import(`data:text/javascript,${encodeURIComponent(readFileSync(new URL("../../app/web/shared/photo/photo.js", import.meta.url), "utf8"))}`);
globalThis.page = {
  ...part,
  el: (_, props) => ({ ...props, children: [], replaceChildren(...c) { this.children = c; } }),
  invoke: async (command, { action }) => { calls.push(`${command} ${action.do}`); return answer(); },
  fail: (e) => failed.push(e.message),
};
const code = readFileSync(new URL("../../docs/design/example_shared.js", import.meta.url), "utf8")
  .replace(/^import \{(.*)\} from .*$/gm, "const {$1} = globalThis.page;");
assert.ok(!/^import /m.test(code));
const { picture } = await import(`data:text/javascript,${encodeURIComponent(code)}`);
const settled = () => new Promise((done) => setTimeout(done, 5));
const shown = (place) => place.children.map((i) => i.src);

test("a photo by the shared part: one session, a refusal said, none kept after a lock", async () => {
  answer = () => { throw new Error("locked"); };
  const refused = picture("p1");
  await settled();
  assert.deepEqual([shown(refused), failed], [[], ["locked"]]);

  // refused once, asked again; then one session for every picture
  answer = () => ({ token: "t1" });
  const [a, b] = [picture("p1"), picture("p2")];
  await settled();
  assert.deepEqual([shown(a), shown(b)], [["photo://localhost/t1/s/p1"], ["photo://localhost/t1/s/p2"]]);
  assert.deepEqual(calls, ["photos session", "photos session"]);

  // after a lock the next session's addresses, never the old
  part.forget();
  answer = () => ({ token: "t2" });
  const c = picture("p1");
  await settled();
  assert.deepEqual(shown(c), ["photo://localhost/t2/s/p1"]);
});
