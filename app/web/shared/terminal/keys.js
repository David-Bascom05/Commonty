// What a key, a paste and the mouse are to the program in a terminal, as
// xterm sends them. `mode` is the reader's
"use strict";

const ENDS = { ArrowUp: "A", ArrowDown: "B", ArrowRight: "C", ArrowLeft: "D", Home: "H", End: "F" };
const FIRST = { F1: "P", F2: "Q", F3: "R", F4: "S" };
const NUMBERED = { Insert: 2, Delete: 3, PageUp: 5, PageDown: 6, F5: 15, F6: 17, F7: 18, F8: 19, F9: 20, F10: 21, F11: 23, F12: 24 };
// Control with what is no letter
const CONTROL = { " ": "\0", "@": "\0", 2: "\0", "[": "\x1b", 3: "\x1b", "\\": "\x1c", 4: "\x1c", "]": "\x1d", 5: "\x1d", "^": "\x1e", 6: "\x1e", "_": "\x1f", "/": "\x1f", 7: "\x1f", 8: "\x7f", "?": "\x7f" };

// what a pressed key sends, or null where it is the page's or the letters'
// own to say (what is typed comes as text: accents, other scripts)
export function keyed(e, mode, mac = false) {
  if (e.isComposing || e.metaKey || e.getModifierState?.("AltGraph")) return null;
  const { key } = e;
  const held = 1 + (e.shiftKey ? 1 : 0) + (e.altKey ? 2 : 0) + (e.ctrlKey ? 4 : 0);
  const alt = e.altKey ? "\x1b" : "";
  if (ENDS[key]) return held > 1 ? `\x1b[1;${held}${ENDS[key]}` : `\x1b${mode.arrows ? "O" : "["}${ENDS[key]}`;
  if (FIRST[key]) return held > 1 ? `\x1b[1;${held}${FIRST[key]}` : `\x1bO${FIRST[key]}`;
  if (NUMBERED[key]) return `\x1b[${NUMBERED[key]}${held > 1 ? `;${held}` : ""}~`;
  switch (key) {
    case "Enter": return alt + (mode.newline ? "\r\n" : "\r");
    case "Backspace": return alt + (e.ctrlKey ? "\b" : "\x7f");
    case "Escape": return `${alt}\x1b`;
    // with Control it is the page's, and the way out by the keyboard
    case "Tab": return e.ctrlKey ? null : e.shiftKey ? "\x1b[Z" : `${alt}\t`;
    default:
  }
  if ([...key].length !== 1) return null;
  if (e.ctrlKey) {
    const c = /^[a-z]$/i.test(key) ? String.fromCharCode(key.toUpperCase().charCodeAt(0) - 64) : CONTROL[key];
    return c === undefined ? null : alt + c;
  }
  // on a Mac Option makes letters
  return e.altKey && !mac ? alt + key : null;
}

// Pasted text as typed: line ends as Enter, and no control character, so
// what was copied from a page can press no key of its own, nor say that the
// paste has ended
export function pasted(text, mode) {
  const plain = text.replace(/\r?\n/g, "\r").replace(/[\0-\x08\x0a-\x0c\x0e-\x1f\x7f-\x9f]/g, "");
  return mode.paste ? `\x1b[200~${plain}\x1b[201~` : plain;
}

// The mouse for a program that asked for it, as bytes: `what` "down", "up",
// "move" or "wheel"; `button` 0 to 2, null for none, for the wheel 0 up and
// 1 down; a cell from 0. null where it did not ask
export function moused(what, button, x, y, e, mode) {
  if (!mode.mouse || (what === "move" && mode.mouse < (button === null ? 1003 : 1002))) return null;
  let b = (what === "wheel" ? 64 : 0) + (what === "move" ? 32 : 0) + (button ?? 3) + (e.altKey ? 8 : 0) + (e.ctrlKey ? 16 : 0);
  if (mode.mouseWords) return new TextEncoder().encode(`\x1b[<${b};${x + 1};${y + 1}${what === "up" ? "m" : "M"}`);
  if (x > 222 || y > 222) return null;
  if (what === "up") b |= 3;
  return Uint8Array.of(0x1b, 0x5b, 0x4d, 32 + b, 33 + x, 33 + y);
}
