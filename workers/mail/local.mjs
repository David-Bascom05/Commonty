// What Cloudflare gives the mail service, on an ordinary machine, for tests:
// objects with storage and one alarm each, and a notice sender that keeps
// what is sent.
import { Directory, Hold } from './worker.js';

export function local(settings) {
  const sent = [];
  const env = { ...settings };
  const space = (Kind) => {
    const objects = new Map();
    const make = (name) => {
      const kept = new Map();
      let alarm = null;
      const storage = {
        get: async (k) => structuredClone(kept.get(k)),
        put: async (k, v) => void kept.set(k, structuredClone(v)),
        delete: async (k) => void kept.delete(k),
        list: async ({ prefix = '' } = {}) => new Map(
          [...kept].filter(([k]) => k.startsWith(prefix)).sort().map(([k, v]) => [k, structuredClone(v)]),
        ),
        getAlarm: async () => alarm,
        setAlarm: async (at) => {
          alarm = at;
        },
        deleteAlarm: async () => {
          alarm = null;
        },
      };
      let instance = new Kind({ storage }, env);
      const object = {
        kept,
        fetch: async (url, init) => instance.fetch(url instanceof Request ? url : new Request(url, init)),
        // what Cloudflare does when an object is evicted: a new instance, the same storage
        restart: () => {
          instance = new Kind({ storage }, env);
        },
        ring: async () => {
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
  env.NOTICE = { send: async (m) => void sent.push(m) };
  return { env, sent };
}
