// Writes app/extension/suffixes.js, and the app's own copy
// (core/passwords/pages/suffixes.txt), from the public suffix list (publicsuffix.org):
//   node tests/extension/suffixes.mjs public_suffix_list.dat
// Its rules as browsers write names, in xn-- form; nothing else is changed
import { readFileSync, writeFileSync } from "node:fs";
import { domainToASCII } from "node:url";
const lines = readFileSync(process.argv[2], "utf8").split("\n").map((l) => l.trim().split(/\s/)[0]).filter((l) => l && !l.startsWith("//"));
const rules = lines.map((l) => { const [, mark, name] = l.match(/^(!|\*\.)?(.*)$/), a = domainToASCII(name); if (!a) throw Error(l); return (mark ?? "") + a; });
if (rules.length < 9000 || !rules.includes("github.io")) throw Error("not the whole list");
const head = `// The names under which others get names of their own: the public suffix list,
// publicsuffix.org, written by tests/extension/suffixes.mjs. This Source Code
// Form is subject to the terms of the Mozilla Public License, v. 2.0. If a copy
// of the MPL was not distributed with this file, You can obtain one at
// https://mozilla.org/MPL/2.0/.
`;
const write = (to, text) => writeFileSync(new URL(`../../${to}`, import.meta.url), head + text);
write("app/extension/suffixes.js", `globalThis.suffixes = ${JSON.stringify(rules.join(" "))};\n`);
write("core/passwords/pages/suffixes.txt", `${rules.join("\n")}\n`);
