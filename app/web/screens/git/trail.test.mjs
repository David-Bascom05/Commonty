import test from "node:test";
import assert from "node:assert/strict";
import { trail } from "./trail.js";

const page = (top = 0, typed = []) => ({ isConnected: true, parentElement: { scrollTop: top },
  querySelectorAll: () => typed.map(([ariaLabel, value]) => ({ ariaLabel, value })) });

test("Back returns to where one came from, with its scroll place and filter", () => {
  const walked = trail();
  walked.arrive("/", "/a/r", page(120, [["Find a repository", "gar"]]));
  walked.arrive("/a/r", "/a/r/commits", page(40));
  assert.equal(walked.length, 2);
  assert.equal(walked.back(), "/a/r");
  assert.equal(walked.arrive("/a/r/commits", "/a/r", page()).top, 40);
  assert.equal(walked.back(), "/");
  assert.deepEqual(walked.arrive("/a/r", "/", page()), { href: "/", top: 120, typed: [["Find a repository", "gar"]] });
  assert.equal(walked.back(), null);
});

test("the same page again, a new spelling of its address and a fresh visit add no step", () => {
  const walked = trail();
  walked.arrive("/", "/a/R", page());
  walked.arrive("/a/R", "/a/R", page());
  walked.replacing();
  walked.arrive("/a/R", "/a/r", page());
  assert.equal(walked.length, 1);
  // Git was left for another app and opened again
  walked.arrive("/a/r", "/", { isConnected: false });
  assert.equal(walked.length, 0);
});
