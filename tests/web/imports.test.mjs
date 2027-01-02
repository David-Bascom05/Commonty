// What one file of the page takes from another by name is there: a name that
// is not stops the whole page before anything of it is seen
import { test } from "node:test";
import assert from "node:assert/strict";
import { readdirSync, readFileSync } from "node:fs";

const root = new URL("../../app/web/", import.meta.url);
const files = readdirSync(root, { recursive: true }).filter((f) => f.endsWith(".js"));
const read = (url) => readFileSync(url, "utf8");

test("every name a file of the page imports is exported where it says", () => {
  let n = 0;
  const gone = files.flatMap((f) => [...read(new URL(f, root)).matchAll(/^import\s*(?:\w+\s*,\s*)?\{([^}]*)\}\s*from\s*"(\.[^"]+)"/gm)].flatMap(([, names, from]) => {
    const text = read(new URL(from, new URL(f, root)));
    if (/^export \*/m.test(text)) return [];
    const out = [...text.matchAll(/^export\s[^;]*/gm)].join("\n");
    return names.split(",").map((x) => x.trim().split(/\s+as\s+/)[0]).filter(Boolean).filter((x) => { n++; return !new RegExp(`(^|[^\\w$])${x.replace("$", "\\$")}($|[^\\w$])`).test(out); }).map((x) => `${f}: ${x} of ${from}`);
  }));
  assert.deepEqual(gone, []);
  assert.ok(n > 1000, `${n} names looked at`);
});
