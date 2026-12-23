// The text side of What's new and Report a bug, with no page in it
"use strict";

// the bundled notes: the first line names the version they are for
export function parseNotes(text) {
  const [first, ...rest] = String(text).split("\n");
  return { version: first.trim(), lines: rest.map((l) => l.trim()).filter(Boolean) };
}

// the report exactly as it would be copied: nothing but the app's version, the
// system as the window sees it, and what the person wrote
export function reportText(version, system, what) {
  return `Commonty ${version}\n${system}\n\n${what.trim()}\n`;
}
