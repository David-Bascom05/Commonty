import test from "node:test";
import assert from "node:assert/strict";
import { parseNotes, reportText } from "./about-text.js";

test("the notes name their version on the first line", () => {
  const n = parseNotes("0.13.0\n\nOne.\n  Two.  \n");
  assert.equal(n.version, "0.13.0");
  assert.deepEqual(n.lines, ["One.", "Two."]);
});

test("the report is the version, the system and the person's words, nothing else", () => {
  assert.equal(reportText("0.13.0", "Linux x86_64", "  it crashed \n"), "Commonty 0.13.0\nLinux x86_64\n\nit crashed\n");
});

test("markup in the words stays text", () => {
  assert.ok(reportText("1", "s", "<img src=x onerror=alert(1)>").includes("<img src=x onerror=alert(1)>"));
});
