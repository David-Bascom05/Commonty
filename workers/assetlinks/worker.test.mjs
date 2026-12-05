import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import worker, { LINKS, PATH } from "./worker.js";

const fetchOf = (path, method = "GET") => worker.fetch(new Request(`https://commonty.org${path}`, { method }));

test("the links are the app's, as app/android/assetlinks.json has them", () => {
  const file = new URL("../../app/android/assetlinks.json", import.meta.url);
  assert.deepEqual(JSON.parse(LINKS), JSON.parse(readFileSync(file, "utf8")));
});

test("served as JSON at its one path", async () => {
  const r = await fetchOf(PATH);
  assert.equal(r.status, 200);
  assert.equal(r.headers.get("content-type"), "application/json");
  assert.deepEqual(await r.json(), JSON.parse(LINKS));
  assert.equal((await fetchOf(PATH, "HEAD")).status, 200);
});

test("nothing else", async () => {
  for (const p of ["/", "/.well-known/", "/.well-known/assetlinks.json/x", "/.well-known/apple-app-site-association"]) {
    assert.equal((await fetchOf(p)).status, 404, p);
  }
  assert.equal((await fetchOf(PATH, "POST")).status, 405);
});
