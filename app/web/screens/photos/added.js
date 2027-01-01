// What "Add photos" says when it is done: how many are in, and of those that
// are not, how many, which (three by name) and why
"use strict";

export function addedText(results) {
  const failed = results.filter((r) => !r.id);
  const added = `${results.length - failed.length} added`;
  if (!failed.length) return [added];
  const names = failed.slice(0, 3).map((r) => r.name).join(", ");
  const more = failed.length > 3 ? ` and ${failed.length - 3} more` : "";
  return [`${added}, ${failed.length} not added (${names}${more}): ${failed[0].error}`, "error"];
}
