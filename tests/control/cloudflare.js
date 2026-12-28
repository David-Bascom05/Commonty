// Cloudflare's API, its key-value store and the users service, as far as the
// controller asks them, made up (core/control/testing). What it holds is gone
// when the runtime stops, but for its answers nothing goes by it.
const tunnels = {}, records = [], asked = [];
let last = 0;
const ok = (result) => Response.json({ success: true, errors: [], result, result_info: { total_pages: 1 } });

export default {
  async fetch(req) {
    const url = new URL(req.url), at = url.pathname.replace("/client/v4", "");
    if (at === "/made") return Response.json({ tunnels, records, asked });
    if (url.host === "users") return Response.json({ entries: [] });
    if (url.host !== "api.cloudflare.com") return req.method === "PUT" ? new Response("") : new Response("no such key", { status: 404 });
    asked.push(`${req.method} ${at}`);
    const [, , , what, id, part] = at.split("/");
    if (what === "cfd_tunnel") {
      if (!id && req.method === "POST") {
        const { name } = await req.json();
        tunnels[`tunnel-${++last}`] = { name, on: 0, ingress: null };
        return ok({ id: `tunnel-${last}`, name });
      }
      if (!id) {
        const name = url.searchParams.get("name");
        return ok(Object.entries(tunnels).filter(([, t]) => !name || t.name === name).map(([id, t]) => ({ id, name: t.name })));
      }
      if (part === "configurations") tunnels[id].ingress = (await req.json()).config.ingress;
      // whoever has its key connects at once
      if (part === "token") return (tunnels[id].on = 1), ok(`the-key-of-${id}`);
      if (part === "connections" && req.method === "GET") return ok(tunnels[id].on ? [{ id: "a", conns: [{}] }] : []);
      if (!part && req.method === "DELETE") delete tunnels[id];
      return ok({});
    }
    if (what === "dns_records" && req.method === "GET") return ok(records);
    if (what === "dns_records" && req.method === "POST") return records.push(await req.json()), ok({});
    return Response.json({ success: false, errors: [{ message: `made up: no answer to ${at}` }] }, { status: 400 });
  },
};
