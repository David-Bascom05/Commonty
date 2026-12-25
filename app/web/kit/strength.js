// How strong a password is, in a word and a share of a bar: by its length and how many kinds of
// character it has (lower case, upper case, digits, the rest). A pure function, so the kit's meter
// and a screen's checks say the same thing
"use strict";

export const WEAK = 40;
export const STRONG = 80;

export function strength(pw) {
  if (!pw) return null;
  const kinds = [/[a-z]/, /[A-Z]/, /\d/, /[^A-Za-z0-9]/].filter((r) => r.test(pw)).length;
  const score = [...pw].length * (kinds + 1);
  if (score >= STRONG) return { word: "Strong", tone: "green", percent: 100 };
  if (score >= WEAK) return { word: "Fair", tone: "amber", percent: 60 };
  return { word: "Weak", tone: "red", percent: 25 };
}

// "3 months ago", "2 years 4 months ago": a time in months, in words
export function ageWords(months) {
  if (!Number.isFinite(months) || months < 0) return "";
  if (months < 1) return "today";
  if (months < 12) return `${months} month${months > 1 ? "s" : ""} ago`;
  const y = Math.floor(months / 12);
  const m = months % 12;
  return `${y} year${y > 1 ? "s" : ""}${m ? ` ${m} month${m > 1 ? "s" : ""}` : ""} ago`;
}

// one of seven tones for a name's tile: the same name, the same tone, on every device
export function tileTone(name) {
  return [...(name || "?")].reduce((a, c) => a + c.charCodeAt(0), 0) % 7;
}
