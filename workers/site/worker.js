// commonty.org: the static files are served by Cloudflare before this runs.
// It answers only what no file matches: /release.json, the newest app release
// read from GitHub (cached ten minutes), and the 404 page for anything else
import { latest } from "./release.mjs";
import { SECURITY } from "./headers.mjs";

const TTL = 600;

function withHeaders(res, status, extra = {}) {
  const h = new Headers(res.headers);
  for (const [k, v] of Object.entries({ ...SECURITY, ...extra })) h.set(k, v);
  return new Response(res.body, { status: status ?? res.status, headers: h });
}

export async function release(request, fetcher = fetch, cache = globalThis.caches?.default) {
  const key = new Request(new URL("/release.json", request.url).toString());
  const hit = cache && (await cache.match(key));
  if (hit) return hit;
  let body;
  try {
    body = JSON.stringify(await latest(fetcher));
  } catch (e) {
    return new Response(JSON.stringify({ error: String(e.message ?? e) }), {
      status: 502,
      headers: { ...SECURITY, "content-type": "application/json", "cache-control": "no-store" },
    });
  }
  const res = new Response(body, {
    headers: { ...SECURITY, "content-type": "application/json", "cache-control": `public, max-age=${TTL}` },
  });
  if (cache) await cache.put(key, res.clone());
  return res;
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/release.json" && request.method === "GET") return release(request);
    const res = await env.ASSETS.fetch(request);
    if (res.status !== 404) return res;
    const page = await env.ASSETS.fetch(new Request(new URL("/404", url).toString()));
    return withHeaders(page, 404, { "cache-control": "no-store" });
  },
};
