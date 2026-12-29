// Who wrote something, by the device it came from: the names log knows whose each one is.
// Asked for only where another's device is, and forgotten at the lock
"use strict";

export function writers(ask) {
  let known = new Map(), life = 0;
  const key = (page, peer) => `${page} ${peer}`;
  return {
    // { name, me }, or undefined while it is not known
    device: (id) => known.get(id),
    peer: (page, id) => known.get(key(page, id)),
    // those not known yet; whether any is now. (With no answer they stay without a name)
    async load(page, { devices = [], peers = [] }) {
      const want = [...new Set(devices)].filter((d) => !known.has(d)), at = [...new Set(peers)].filter((p) => !known.has(key(page, p)));
      if (!want.length && !at.length) return false;
      const mine = life;
      let r;
      try { r = await ask({ do: "writers", page, devices: want, peers: at }); } catch { return false; }
      if (mine !== life) return false;
      const got = [...Object.entries(r.devices), ...Object.entries(r.peers).map(([p, who]) => [key(page, p), who])];
      for (const [k, who] of got) known.set(k, who);
      return got.length > 0;
    },
    forget() { life++; known = new Map(); },
  };
}
