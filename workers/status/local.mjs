// What Cloudflare gives the status Worker, on an ordinary machine, for tests
import { Status } from './worker.js';

export function local(settings, meter = { requests: 0, reads: 0, writes: 0, asks: 0 }) {
  const env = { ...settings };
  const rows = new Map();
  const storage = {
    get: async (k) => (meter.reads += 1, structuredClone(rows.get(k))),
    put: async (k, v) => void (meter.writes += 1, rows.set(k, structuredClone(v))),
  };
  let instance = new Status({ storage }, env);
  env.STATUS = {
    idFromName: (n) => n,
    get: () => ({ fetch: async (url, init) => (meter.requests += 1, instance.fetch(new Request(url, init))) }),
  };
  const restart = () => { instance = new Status({ storage }, env); };
  return { env, rows, meter, restart };
}
