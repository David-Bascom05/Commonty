// How the numbers of a column are shown: as money, in percent, or as a part of a whole, by a
// bar or a ring. A cell keeps the plain number, which is what is typed and what every version shows
"use strict";

const MONEY = [["usd", "US dollar"], ["eur", "Euro"], ["gbp", "Pound"], ["cad", "Canadian dollar"], ["aud", "Australian dollar"], ["chf", "Swiss franc"], ["jpy", "Yen"], ["cny", "Yuan"], ["inr", "Rupee"],
  ["krw", "Won"], ["sek", "Swedish krona"], ["nok", "Norwegian krone"], ["dkk", "Danish krone"], ["pln", "Zloty"], ["brl", "Real"], ["mxn", "Mexican peso"]];
export const FORMATS = [["", "Number"], ["comma", "Number with separators"], ["percent", "Percent"], ...MONEY];
export const SHOWN = [["", "Number"], ["bar", "Bar"], ["ring", "Ring"]];

// The person's own language; a system set to none ("C") writes "$ 350", which is nobody's way
export const spoken = (at) => (/posix|^c\b/i.test(at) ? "en-US" : undefined);
const HERE = spoken(`${globalThis.navigator?.language ?? ""}`) ?? spoken(Intl.NumberFormat().resolvedOptions().locale);

// words for a number of this column; `where`: the language, the person's own by default
export function words(col, n, where = HERE) {
  if (typeof n !== "number" || !Number.isFinite(n)) return "";
  const f = FORMATS.some(([k]) => k === col.format) ? col.format : "";
  if (!f) return String(n);
  if (f === "comma") return n.toLocaleString(where, { maximumFractionDigits: 12 });
  if (f === "percent") return (n).toLocaleString(where, { style: "percent", maximumFractionDigits: 10 });
  const money = { style: "currency", currency: f.toUpperCase() };
  // (whole amounts without their cents)
  return n.toLocaleString(where, Number.isInteger(n) ? { ...money, minimumFractionDigits: 0, maximumFractionDigits: 0 } : money);
}

// what makes a full bar
export const whole = (col) => (typeof col.whole === "number" && col.whole > 0 ? col.whole : col.format === "percent" ? 1 : 100);
// how much of the bar is full, 0 to 100; null where there is none to draw
export const part = (col, n) => (["bar", "ring"].includes(col.show) && typeof n === "number" && Number.isFinite(n) ? Math.min(100, Math.max(0, (100 * n) / whole(col))) : null);
// whether a cell shows more than the number itself
export const dressed = (col) => col.type === "number" && !col.as && Boolean(col.format || col.show);

// the address of a mail or a telephone number in a cell, or null
export function mailIn(text) { const t = String(text ?? "").trim(); return /^[^\s@,;<>"]+@[^\s@,;<>"]+$/.test(t) && t.length <= 320 ? t : null; }
export function phoneIn(text) { const t = String(text ?? "").trim(); return /^\+?[\d\s().\/-]{3,40}$/.test(t) && /\d{3}/.test(t.replace(/\D/g, "")) ? t : null; }
