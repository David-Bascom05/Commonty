// Test authority only. Production deployment uploads worker.js/arc.js/push.js,
// never this module or a names signing seed. Tests may change policy without
// republishing the routing directory, or reject/replay responses deliberately.
import { createPrivateKey, sign } from 'node:crypto';
import { POLICY_CONTEXT } from './worker.js';
export function policyFixture(env, seed) {
  const privateKey = createPrivateKey({ key: Buffer.concat([
    Buffer.from('302e020100300506032b657004220420', 'hex'), Buffer.from(seed, 'hex'),
  ]), format: 'der', type: 'pkcs8' });
  const policies = new Map();
  const devices = new Map();
  return {
    policies, devices,
    async fetch(request) {
      const q = await request.json();
      const t = env.DIRECTORY.get('directory').kept.get('table') ?? { seq: 0, accounts: {} };
      const account = q.account ?? Object.keys(t.accounts).find((a) => (devices.get(a) ?? t.accounts[a].devices).includes(q.way));
      if (!account) return new Response('', { status: 403 });
      const a = t.accounts[account];
      const d = devices.get(account) ?? a?.devices ?? [];
      const p = policies.get(account) ?? { status: 'active', revision: 0, deadline: null };
      const now = Math.floor(Date.now() / 1000);
      const allowed = !!a && (!q.way || d.includes(q.way))
        && (p.status === 'active' || (p.status === 'export' && q.purpose === 'read' && now < p.deadline));
      const table = JSON.stringify({ ...q, account, count: t.seq, issued: now, expires: now + 30,
        allowed, ...p, devices: d, mail: a?.mail ?? null });
      const sig = sign(null, Buffer.from(POLICY_CONTEXT + table), privateKey).toString('hex');
      return Response.json({ table, sig });
    },
  };
}
