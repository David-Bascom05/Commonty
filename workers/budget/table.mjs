// node budget/table.mjs: the per-source table at 1 member / 3 boxes and
// 100 members / 40 boxes, the scaling table, and the first limit crossed
// (docs/internal/cloudflare-budget.md is written from this)
import { FREE, HEADROOM, PENDING, boxesFor, firstLimit, rates, shares, sources, totals, withTargets } from './budget.mjs';
import { measure } from './measure.mjs';

const r = rates();
const unit = await measure({ heartbeat: r.heartbeat });
const n = (x) => Math.round(x).toLocaleString('en-US');
const pct = (x) => `${(x * 100).toFixed(1)}%`;
console.log('source | every | 1 member, 3 boxes: Worker req / DO req / rows written | 100 members, 40 boxes: Worker req / DO req / rows read / rows written');
const one = sources(1, 3, unit, r);
const hundred = sources(100, 40, unit, r);
for (let i = 0; i < one.length; i += 1) {
  const a = one[i]; const b = hundred[i];
  console.log(`${a.name} | ${a.every} | ${n(a.workers)} / ${n(a.objects)} / ${n(a.writes)} | ${n(b.workers)} / ${n(b.objects)} / ${n(b.reads)} / ${n(b.writes)}`);
}
for (const [label, f] of [['as the code is', (l) => l], ['with the pending fixes at their targets', withTargets]]) {
  console.log(`\n${label}\nmembers | boxes | ` + Object.keys(FREE).join(' | '));
  for (const m of [1, 10, 100, 250]) {
    const b = m === 1 ? 3 : m === 10 ? 6 : m === 100 ? 40 : 100;
    const s = shares(totals(f(sources(m, b, unit, r), m, b)));
    console.log(`${m} | ${b} | ${Object.values(s).map(pct).join(' | ')}`);
  }
  console.log('first limit:', firstLimit(unit, r, boxesFor, f));
}
console.log('\npending targets at 100 members, 40 boxes:');
for (const [k, t] of Object.entries(PENDING)) console.log(k, JSON.stringify(t(100, 40, r)));
