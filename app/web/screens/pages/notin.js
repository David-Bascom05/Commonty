"use strict";

// what an export of all pages is without, in words; null: nothing
const NAMED = 5;
export function notIn({ left = [], photos = 0, unread = null }) {
  const out = [];
  if (left.length) out.push(`Not in the file: ${left.slice(0, NAMED).join(", ")}${left.length > NAMED ? ` and ${left.length - NAMED} more` : ""}.`);
  if (photos) out.push(`${photos} photo${photos === 1 ? " from Photos is" : "s from Photos are"} not in it: export ${photos === 1 ? "it" : "them"} from Photos.`);
  if (unread) out.push("Some pages have not come to this device yet. Export again when they are here.");
  return out.join(" ") || null;
}
