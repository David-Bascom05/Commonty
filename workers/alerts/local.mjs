// What Cloudflare gives the alerts service, on an ordinary machine, for tests:
// objects with storage and one alarm each, and a mailbox that keeps what is sent
import { Box, Fleet } from './worker.js';

export function local(settings, { timers = true, meter = null } = {}) {
  // the budget test's count of what Cloudflare bills (workers/budget): requests
  // to objects, and rows read and written
  const m = meter ?? { requests: 0, reads: 0, writes: 0 };
  const mail = [];
  const env = { ...settings };
  const space = (Kind) => {
    const objects = new Map();
    const make = (name) => {
      const kept = new Map();
      let alarm = null;
      let timer = null;
      const object = {};
      const storage = {
        get: async (k) => (m.reads += 1, structuredClone(kept.get(k))),
        put: async (k, v) => void (m.writes += 1, kept.set(k, structuredClone(v))),
        delete: async (k) => void (m.writes += 1, kept.delete(k)),
        deleteAll: async () => void kept.clear(),
        getAlarm: async () => alarm,
        deleteAlarm: async () => {
          alarm = null;
          clearTimeout(timer);
        },
        setAlarm: async (at) => {
          m.writes += 1;
          alarm = at;
          clearTimeout(timer);
          if (timers) timer = setTimeout(() => object.ring(), Math.max(0, at - Date.now()));
        },
      };
      let instance = new Kind({ storage }, env);
      // A Durable Object restart retains storage but no instance memory.
      object.restart = () => { instance = new Kind({ storage }, env); };
      object.ring = async () => {
        m.requests += 1;
        alarm = null;
        await instance.alarm();
      };
      object.fetch = async (url, init) => (m.requests += 1, instance.fetch(new Request(url, init)));
      object.alarmAt = () => alarm;
      // tests set what an older deploy left
      object.storage = storage;
      objects.set(name, object);
      return object;
    };
    return { idFromName: (name) => name, get: (name) => objects.get(name) ?? make(name) };
  };
  env.BOX = space(Box);
  env.FLEET = space(Fleet);
  env.MAIL = {
    send: async (message) => {
      if (env.MAIL.broken) throw new Error('mail is down');
      mail.push(message);
    },
  };
  return { env, mail };
}
