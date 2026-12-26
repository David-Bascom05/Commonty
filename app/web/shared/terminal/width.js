// How many columns a character takes on a machine's screen, as the programs
// there count (wcwidth): 2 for the wide ones, 0 for one that sits on the
// character before it, -1 for one never shown.
"use strict";

// East Asian Width W and F of Unicode 15.1, without combining marks: from
// Python's unicodedata, as from-to in hex
const WIDE = `
  1100-115f 231a-231b 2329-232a 23e9-23ec 23f0 23f3 25fd-25fe 2614-2615 2648-2653 267f 2693 26a1 26aa-26ab 26bd-26be 26c4-26c5 26ce 26d4 26ea 26f2-26f3
  26f5 26fa 26fd 2705 270a-270b 2728 274c 274e 2753-2755 2757 2795-2797 27b0 27bf 2b1b-2b1c 2b50 2b55 2e80-2e99 2e9b-2ef3 2f00-2fd5 2ff0-3029 302e-303e
  3041-3096 309b-30ff 3105-312f 3131-318e 3190-31e3 31ef-321e 3220-3247 3250-4dbf 4e00-a48c a490-a4c6 a960-a97c ac00-d7a3 f900-faff fe10-fe19 fe30-fe52
  fe54-fe66 fe68-fe6b ff01-ff60 ffe0-ffe6 16fe0-16fe3 16ff0-16ff1 17000-187f7 18800-18cd5 18d00-18d08 1aff0-1aff3 1aff5-1affb 1affd-1affe 1b000-1b122
  1b132 1b150-1b152 1b155 1b164-1b167 1b170-1b2fb 1f004 1f0cf 1f18e 1f191-1f19a 1f200-1f202 1f210-1f23b 1f240-1f248 1f250-1f251 1f260-1f265 1f300-1f320
  1f32d-1f335 1f337-1f37c 1f37e-1f393 1f3a0-1f3ca 1f3cf-1f3d3 1f3e0-1f3f0 1f3f4 1f3f8-1f43e 1f440 1f442-1f4fc 1f4ff-1f53d 1f54b-1f54e 1f550-1f567 1f57a
  1f595-1f596 1f5a4 1f5fb-1f64f 1f680-1f6c5 1f6cc 1f6d0-1f6d2 1f6d5-1f6d7 1f6dc-1f6df 1f6eb-1f6ec 1f6f4-1f6fc 1f7e0-1f7eb 1f7f0 1f90c-1f93a 1f93c-1f945
  1f947-1f9ff 1fa70-1fa7c 1fa80-1fa88 1fa90-1fabd 1fabf-1fac5 1face-1fadb 1fae0-1fae8 1faf0-1faf8 20000-2fffd 30000-3fffd
`.trim().split(/\s+/).map((r) => { const [a, b] = r.split("-").map((h) => parseInt(h, 16)); return [a, b ?? a]; });

// marks, the joiners of Indic scripts, and the later parts of a Hangul syllable
const ON_THE_LAST = /^[\p{Mn}\p{Me}\u200c\u200d\u1160-\u11ff\ud7b0-\ud7fb]$/u;
// controls, line ends, and what is not seen: the marks that turn the
// direction of the text around could show a line as another
const NEVER = /^[\p{Cc}\p{Cf}\p{Zl}\p{Zp}\p{Cs}]$/u;

function measured(cp) {
  if (cp === 0xad) return 1;
  const c = String.fromCodePoint(cp);
  if (ON_THE_LAST.test(c)) return 0;
  if (NEVER.test(c)) return -1;
  let lo = 0, hi = WIDE.length - 1;
  while (lo <= hi) {
    const mid = (lo + hi) >> 1;
    if (cp < WIDE[mid][0]) hi = mid - 1; else if (cp > WIDE[mid][1]) lo = mid + 1; else return 2;
  }
  return 1;
}

// each is measured once; 3 for not yet
const had = new Int8Array(0x20000).fill(3);
export function width(cp) {
  if (cp >= had.length) return measured(cp);
  if (had[cp] === 3) had[cp] = measured(cp);
  return had[cp];
}
