// What Cloudflare gives the mail service, on an ordinary machine, for tests:
// objects with storage and one alarm each, and a notice sender that keeps
// what is sent.
import { Directory, Hold, Outside } from './worker.js';

export function local(settings, { meter = null } = {}) {
  // the budget test's count of what Cloudflare bills (workers/budget): requests
  // to objects, and rows read and written
  const m = meter ?? { requests: 0, reads: 0, writes: 0 };
  const sent = [];
  // tests see the directory's word at once unless they ask for the kept one
  const env = { ACCOUNT_KEPT: '0', ...settings };
  const space = (Kind) => {
    const objects = new Map();
    const make = (name) => {
      const kept = new Map();
      let alarm = null;
      const storage = {
        get: async (k) => (m.reads += 1, structuredClone(kept.get(k))),
        put: async (k, v) => void (m.writes += 1, kept.set(k, structuredClone(v))),
        delete: async (k) => void (m.writes += 1, kept.delete(k)),
        list: async ({ prefix = '' } = {}) => {
          const rows = [...kept].filter(([k]) => k.startsWith(prefix)).sort().map(([k, v]) => [k, structuredClone(v)]);
          m.reads += Math.max(1, rows.length);
          return new Map(rows);
        },
        getAlarm: async () => alarm,
        setAlarm: async (at) => {
          m.writes += 1;
          alarm = at;
        },
        deleteAlarm: async () => {
          alarm = null;
        },
      };
      // hibernatable sockets, as the runtime keeps them: by tag
      const sockets = [];
      const ctx = {
        storage,
        acceptWebSocket: (ws, tags = []) => {
          sockets.push({ ws, tags });
          ws.closed = false;
          const close = ws.close?.bind(ws);
          ws.close = (...a) => {
            ws.closed = true;
            const i = sockets.findIndex((s) => s.ws === ws);
            if (i >= 0) sockets.splice(i, 1);
            close?.(...a);
          };
        },
        getWebSockets: (tag) => sockets.filter((s) => tag === undefined || s.tags.includes(tag)).map((s) => s.ws),
        getTags: (ws) => sockets.find((s) => s.ws === ws)?.tags ?? [],
      };
      let instance = new Kind(ctx, env);
      const object = {
        sockets,
        kept,
        fetch: async (url, init) => (m.requests += 1, instance.fetch(url instanceof Request ? url : new Request(url, init))),
        // what Cloudflare does when an object is evicted: a new instance, the same storage
        restart: () => {
          instance = new Kind(ctx, env);
        },
        alarm: async () => alarm,
        ring: async () => {
          m.requests += 1;
          alarm = null;
          await instance.alarm();
        },
      };
      objects.set(name, object);
      return object;
    };
    return { idFromName: (name) => name, get: (name) => objects.get(name) ?? make(name), objects };
  };
  env.DIRECTORY = space(Directory);
  env.HOLD = space(Hold);
  env.OUTSIDE = space(Outside);
  env.NOTICE = { send: async (m) => void sent.push(m) };
  return { env, sent };
}
