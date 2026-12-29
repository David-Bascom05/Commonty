// A mail that speaks of a file it does not have (app/web/screens/mail/forgotten.js)
import assert from "node:assert/strict";
import { test } from "node:test";
import { speaksOfFile } from "../../app/web/screens/mail/forgotten.js";

test("a mail that says a file goes with it", () => {
  for (const t of ["I've attached the plan.", "I’ve attached the plan.", "Please find attached our offer", "Attached is the bill.", "See attachment", "It is in the attachment.",
    "The photos are attached to this email.", "I am attaching both.", "Enclosed you find the form", "Hi,\n\nthe list is\nattached.\n\nAnn", "You were right, I have attached it now"]) assert.ok(speaksOfFile(t), t);
});

test("one that does not", () => {
  for (const t of ["", "See you on Tuesday", "Thanks for the attachment!", "The file you attached does not open", "You've attached the wrong one", "I got very attached to the old house",
    "I am attached to it", "Nothing is wrong. I have not attached anything", "I didn't attach it", "Your attachment is empty", "unattached"]) assert.ok(!speaksOfFile(t), t);
});

test("what others wrote, and the signature, are not the person's words", () => {
  assert.ok(!speaksOfFile("Fine by me.\n\nOn Monday, bob wrote:\n> I've attached the plan."));
  assert.ok(!speaksOfFile("Look at this\n\nForwarded message\nFrom: bob\n\nI've attached the plan."));
  const signature = "Ann\nAnything attached is private.";
  assert.ok(!speaksOfFile(`Hello\n\n${signature}`, signature));
  assert.ok(speaksOfFile(`The plan is attached\n\n${signature}`, signature));
});
