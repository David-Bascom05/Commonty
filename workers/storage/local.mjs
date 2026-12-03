// What Cloudflare gives the storage service, on an ordinary machine, for
// tests: objects with storage, one alarm each and hibernating WebSockets, and
// a mailbox that keeps what is sent. A socket here is anything with send and
// close; whoever accepts it calls its onmessage and onclose.
import { Mailbox, Storage } from './worker.js';

export function local(settings, { timers = true } = {}) {
  const mail = [];
  const env = { ...settings };
  const space = (Kind) => {
    const objects = new Map();
    const make = (name) => {
      const kept = new Map();
      const sockets = new Set();
      let alarm = null;
      let timer = null;
      const object = {};
      const storage = {
        get: async (k) => structuredClone(kept.get(k)),
        put: async (k, v) => void kept.set(k, structuredClone(v)),
        delete: async (k) => void kept.delete(k),
        list: async ({ prefix = '' } = {}) => new Map(
          [...kept].filter(([k]) => k.startsWith(prefix)).sort().map(([k, v]) => [k, structuredClone(v)]),
        ),
        getAlarm: async () => alarm,
        deleteAlarm: async () => {
          alarm = null;
          clearTimeout(timer);
        },
        setAlarm: async (at) => {
          alarm = at;
          clearTimeout(timer);
          if (timers) timer = setTimeout(() => object.ring(), Math.max(0, at - Date.now()));
        },
      };
      object.writes = () => kept.size;
      const ctx = {
        storage,
        getWebSockets: () => [...sockets],
        acceptWebSocket: (socket) => {
          sockets.add(socket);
          socket.onmessage = (data) => instance.webSocketMessage(socket, data);
          socket.onclose = (code) => {
            sockets.delete(socket);
            instance.webSocketClose?.(socket, code);
          };
        },
      };
      let instance = new Kind(ctx, env);
      // what Cloudflare does when an object is evicted: a new instance, the same storage
      object.restart = () => {
        instance = new Kind(ctx, env);
      };
      object.ring = async () => {
        alarm = null;
        await instance.alarm();
      };
      object.fetch = async (url, init) => instance.fetch(new Request(url, init));
      object.accept = (socket, at) => instance.accept(socket, at);
      object.alarmAt = () => alarm;
      object.kept = kept;
      objects.set(name, object);
      return object;
    };
    return { idFromName: (name) => name, get: (name) => objects.get(name) ?? make(name) };
  };
  env.MAILBOX = space(Mailbox);
  env.STORAGE = space(Storage);
  env.MAIL = {
    send: async (message) => {
      if (env.MAIL.broken) throw new Error('mail is down');
      mail.push(message);
    },
  };
  return { env, mail };
}
