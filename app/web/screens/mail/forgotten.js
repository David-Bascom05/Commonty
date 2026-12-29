// "I've attached the plan", and nothing is: does what a person wrote speak of
// a file that goes with it? Rather silent than wrong: "the file you attached",
// "thanks for the attachment" and "attached to the old house" ask nothing.
"use strict";

const HERE = "(?:this|the|my) (?:e-?mail|mail|message|reply)";
const SAYS = [
  // attached is ..., please find attached, I've attached ...
  `\\b(?:attached|enclosed)(?! to\\b)`, `\\battached to ${HERE}\\b`, `\\battaching\\b(?! to\\b)`,
  "\\b(?:in|see|as|check|open) (?:the |an? |my )?attachments?\\b",
];
const FINDS = new RegExp(SAYS.join("|"), "g");
// what the words before it make of it: somebody else's file, or none
const NOT = /(?:\b(?:you|he|she|they)(?:'ve|'d|'s| have| had| has)?(?: just| already| also)?|\b(?:not|never|nothing|no longer|get|got|getting|grown|become|very|so|too)|n't)(?: be| been)? $/;

// `text`: the mail as it is written; `signature`: the person's own, which says
// the same under every mail. What is quoted or forwarded is somebody else's
export function speaksOfFile(text, signature = "") {
  let own = signature ? text.replace(signature, "") : text;
  const forwarded = own.search(/^Forwarded message$/m);
  if (forwarded >= 0) own = own.slice(0, forwarded);
  own = own.split("\n").filter((l) => !l.startsWith(">")).join(" ").replace(/[’ʼ]/g, "'").replace(/\s+/g, " ").toLowerCase();
  return [...own.matchAll(FINDS)].some((m) => !NOT.test(own.slice(0, m.index)));
}
