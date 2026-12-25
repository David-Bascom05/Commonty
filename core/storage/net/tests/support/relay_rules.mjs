// The storage Worker's own word on relay frames, for a Rust test: one JSON a
// line in ({t, from, box, urgent, quiet, members}: `members` frames of members' devices go first), one out ({status, wait, spent}).
// The limits are worker.js's, called with the test's clock.
import { createInterface } from 'node:readline';
import { followsPiece, Mailbox, relayCount, relayCountsFor, relayGate, relayHeld, relayHold } from '../../../../../workers/storage/worker.js';

const env = {};
const boxes = new Map();
const mailbox = (box) => {
  if (!boxes.has(box)) {
    const kept = new Map();
    boxes.set(box, new Mailbox({ storage: { get: async (k) => kept.get(k), put: async (k, v) => kept.set(k, structuredClone(v)) }, getWebSockets: () => [] }, env));
  }
  return boxes.get(box);
};
const refusal = (r) => ({ status: r.status, wait: Number(r.headers.get('retry-after')), spent: r.headers.get('x-commonty-spent') });

// the order of worker.js's fetch, /relay/send/; every sender here is a box
async function word({ t, from, box, urgent, quiet, members, op, name }) {
  const q = quiet > t ? { until: quiet } : null;
  for (let i = 0; i < members; i += 1) await mailbox(box).budget(t, Boolean(q), `member${i}`, false);
  const no = relayGate(env, box, urgent, q, t) ?? relayCount(env, from, q, t) ?? relayHeld(env, box, true, q, t);
  if (no) return refusal(no);
  const [wait, whose] = await mailbox(box).budget(t, Boolean(q), from, true, process.env.OLD !== '1' && followsPiece({ op, name }));
  if (wait > 0) {
    if (whose === 'box') relayHold(relayCountsFor(env).holds, box, t + wait, t);
    return { status: 429, wait, spent: whose };
  }
  return { status: 200, wait: 0, spent: null };
}

for await (const line of createInterface({ input: process.stdin })) console.log(JSON.stringify(await word(JSON.parse(line))));
