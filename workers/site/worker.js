// commonty.org: the static files are served by Cloudflare before this runs.
// It answers only what no file matches, with the 404 page
import { SECURITY } from "./headers.mjs";
import { Book, answerStatus, broadcaster } from "../status/beat.js";

// how the website is doing (docs/design/uptime.md): its page is served, and
// the release index the downloads are read from
async function check(env) {
  const get = (path) => env.ASSETS.fetch(new Request(`https://commonty.org${path}`)).catch(() => null);
  const errors = [];
  const page = await get("/");
  if (page?.status !== 200) errors.push({ kind: "own", of: "page-missing" });
  const index = await get("/version.json");
  const version = index?.status === 200 ? (await index.json().catch(() => null))?.version : null;
  if (typeof version !== "string" || !version) errors.push({ kind: "own", of: "release-index-unreachable" });
  return { website: errors };
}

const publishers = new WeakMap();
function statusOf(env) {
  if (!publishers.has(env)) publishers.set(env, broadcaster({ website: new Book("website") }, () => check(env)));
  return publishers.get(env);
}

export default {
  async fetch(request, env) {
    if (new URL(request.url).pathname === "/status" && request.method === "GET") return answerStatus(request, statusOf(env));
    const res = await env.ASSETS.fetch(request);
    if (res.status !== 404) return res;
    const page = await env.ASSETS.fetch(new Request(new URL("/404", request.url).toString()));
    const h = new Headers(page.headers);
    for (const [k, v] of Object.entries(SECURITY)) h.set(k, v);
    h.set("cache-control", "no-store");
    return new Response(page.body, { status: 404, headers: h });
  },
};
