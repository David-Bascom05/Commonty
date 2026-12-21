// commonty.org: the static files are served by Cloudflare before this runs.
// It answers only what no file matches, with the 404 page
import { SECURITY } from "./headers.mjs";

export default {
  async fetch(request, env) {
    const res = await env.ASSETS.fetch(request);
    if (res.status !== 404) return res;
    const page = await env.ASSETS.fetch(new Request(new URL("/404", request.url).toString()));
    const h = new Headers(page.headers);
    for (const [k, v] of Object.entries(SECURITY)) h.set(k, v);
    h.set("cache-control", "no-store");
    return new Response(page.body, { status: 404, headers: h });
  },
};
