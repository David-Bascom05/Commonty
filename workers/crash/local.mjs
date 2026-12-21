// What Cloudflare gives the crash reports service, on an ordinary machine,
// for tests: the one object's storage and alarm, everything it holds
// readable to the test
import { Reports } from './worker.js';

export function local(settings = {}) {
  const env = { ...settings };
  const kept = new Map();
  let alarm = null;
  const storage = {
    get: async (k) => structuredClone(kept.get(k)),
    put: async (k, v) => {
      const all = typeof k === 'object' ? k : { [k]: v };
      for (const [key, value] of Object.entries(all)) kept.set(key, structuredClone(value));
    },
    delete: async (k) => {
      for (const key of Array.isArray(k) ? k : [k]) kept.delete(key);
    },
    // as Durable Object storage lists: by key, from after startAfter (or
    // from start) up to end, not included, at most limit
    list: async ({ prefix = '', start, startAfter, end, limit = Infinity } = {}) => {
      const keys = [...kept.keys()].filter((key) => key.startsWith(prefix)
        && (start === undefined || key >= start) && (startAfter === undefined || key > startAfter)
        && (end === undefined || key < end)).sort().slice(0, limit);
      return new Map(keys.map((key) => [key, structuredClone(kept.get(key))]));
    },
    getAlarm: async () => alarm,
    setAlarm: async (at) => {
      alarm = at;
    },
  };
  const instance = new Reports({ storage }, env);
  const object = { fetch: async (url, init) => instance.fetch(new Request(url, init)) };
  env.REPORTS = { idFromName: (name) => name, get: () => object };
  return {
    env,
    // everything stored, as text: what a look at the object would find
    stored: () => JSON.stringify([...kept.entries()]),
    alarmAt: () => alarm,
    ring: async () => {
      alarm = null;
      await instance.alarm();
    },
  };
}
