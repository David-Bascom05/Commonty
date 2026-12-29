// Writing over the selected part of a field, and back: only while the very text that was asked about is still selected, and back only
// while what was written still stands there.
"use strict";

export const selected = (field) => ({ from: field.selectionStart, to: field.selectionEnd, text: field.value.slice(field.selectionStart, field.selectionEnd) });

const put = (field, text, from, to) => {
  field.setRangeText(text, from, to, "select");
  field.dispatchEvent(new Event("input", { bubbles: true }));
};

// Writes `text` over `was` (what `selected` said); the way back, or null: something else is selected now
export function over(field, was, text) {
  const now = selected(field);
  if (now.from !== was.from || now.to !== was.to || now.text !== was.text) return null;
  put(field, text, was.from, was.to);
  // whether the old words are there again
  return () => {
    const end = was.from + text.length;
    if (field.value.slice(was.from, end) !== text) return false;
    put(field, was.text, was.from, end);
    return true;
  };
}
