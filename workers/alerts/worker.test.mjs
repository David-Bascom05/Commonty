import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { createHash, generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { local } from './local.mjs';
import worker from './worker.js';

const dir = mkdtempSync(join(tmpdir(), 'alerts-'));
function sshKey(name) {
  const file = join(dir, name);
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', file]);
  return {
    public: readFileSync(`${file}.pub`, 'utf8').trim(),
    sign(message, namespace = 'commonty-alerts') {
      const path = join(dir, randomBytes(6).toString('hex'));
      writeFileSync(path, message);
      execFileSync('ssh-keygen', ['-q', '-Y', 'sign', '-n', namespace, '-f', file, path]);
      return readFileSync(`${path}.sig`, 'utf8');
    },
  };
}
const admin = sshKey('admin');
const stranger = sshKey('stranger');

function boxKey() {
  const pair = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  return {
    public: pair.publicKey.export({ type: 'spki', format: 'der' }).toString('base64'),
    sign: (message) => sign('sha256', Buffer.from(message), pair.privateKey).toString('base64url'),
  };
}

// time the test moves by hand
let clock = Date.now();
Date.now = () => clock;
const later = (s) => {
  clock += s * 1000;
};
const now = () => Math.floor(clock / 1000);

function service(own = false, extra = {}) {
  const { env, mail } = local(
    // the timings these tests were written to; `own`: the service's own
    own ? { ADMIN_KEYS: admin.public, FROM: 'alerts@example.org', OWNERS: '{"admin":"me@example.org"}', ...extra }
      : { ADMIN_KEYS: admin.public, FROM: 'alerts@example.org', OWNERS: '{"admin":"me@example.org"}', SILENCE: String(15 * 60), VIEW_KEPT: '0', GRACE: '0', SETTLE: '0', ...extra },
    { timers: false },
  );
  const post = async (path, body) => {
    const answer = await worker.fetch(new Request(`https://alerts${path}`, { method: 'POST', body: JSON.stringify(body) }), env);
    return [answer.status, await answer.text()];
  };
  let orders = 0;
  let last;
  const signed = (path, order, key = admin, namespace) => {
    orders += 1;
    const message = JSON.stringify({ at: now() - 100 + orders, ...order });
    last = { message, signature: key.sign(message, namespace) };
    return post(path, last);
  };
  return {
    env,
    mail,
    post,
    publish: (boxes, key, namespace) => signed('/api/boxes', { boxes }, key, namespace),
    order: (action, extra = {}) => signed('/api/admin', { action, ...extra }),
    again: () => post('/api/admin', last),
    report(name, key, checks, at = (later(1), now())) {
      const report = JSON.stringify(checks);
      const hex = createHash('sha256').update(report).digest('hex');
      return post('/api/report', { box: name, at, report, sig: key.sign(`commonty report v1\0${name}\0${at}\0${hex}`) });
    },
    ring: (name) => env.BOX.get(name).ring(),
  };
}

const well = [{ name: 'disks', ok: true, detail: '' }];
const sick = [{ name: 'disks', ok: false, detail: 'a pool is not healthy' }];

async function one(own = false) {
  const s = service(own);
  const key = boxKey();
  assert.equal((await s.publish({ home: { key: key.public, owner: 'admin' } }))[0], 200);
  return [s, key];
}

test('only an admin key says which boxes there are, and only for this service', async () => {
  const s = service();
  const boxes = { home: { key: boxKey().public, owner: 'admin' } };
  assert.equal((await s.publish(boxes, stranger))[0], 403);
  assert.equal((await s.publish(boxes, admin, 'commonty-unlock'))[0], 403);
  assert.equal((await s.publish({ home: { key: 'x', owner: 'nobody' } }))[0], 400);
  assert.equal((await s.publish(boxes))[0], 200);
});

test('a report counts only from its own box, once', async () => {
  const [s, key] = await one();
  assert.equal((await s.report('home', boxKey(), well))[0], 403);
  assert.equal((await s.report('other', key, well))[0], 403);
  later(1);
  const at = now();
  assert.equal((await s.report('home', key, sick, at))[0], 200);
  assert.equal((await s.report('home', key, well, at))[0], 403);
  assert.equal((await s.report('home', key, well, at - 3600))[0], 403);
});

test('one mail when something breaks, none while it stays broken, one when it mends', async () => {
  const [s, key] = await one();
  await s.report('home', key, well);
  assert.equal(s.mail.length, 0);
  for (let i = 0; i < 5; i += 1) await s.report('home', key, sick);
  assert.equal(s.mail.length, 1);
  assert.match(s.mail[0].subject, /home needs a look/);
  assert.match(s.mail[0].text, /disks: a pool is not healthy/);
  assert.equal(s.mail[0].to, 'me@example.org');
  // not mentioned is not mended
  await s.report('home', key, []);
  assert.equal(s.mail.length, 1);
  await s.report('home', key, well);
  assert.equal(s.mail.length, 2);
  assert.match(s.mail[1].subject, /well again/);
});

test('silence is noticed once, and so is the return', async () => {
  const [s, key] = await one();
  await s.report('home', key, well);
  later(60);
  await s.ring('home');
  assert.equal(s.mail.length, 0);
  later(15 * 60);
  await s.ring('home');
  assert.match(s.mail[0].subject, /home is silent/);
  await s.ring('home');
  assert.equal(s.mail.length, 1);
  await s.report('home', key, well);
  assert.match(s.mail[1].text, /reporting again/);
});

test('a box that never reports is silent too', async () => {
  const [s] = await one();
  later(15 * 60);
  await s.ring('home');
  assert.match(s.mail[0].subject, /silent/);
});

test('what could not be mailed is said next time', async () => {
  const [s, key] = await one();
  s.env.MAIL.broken = true;
  assert.equal((await s.report('home', key, sick))[0], 200);
  later(15 * 60);
  await s.ring('home');
  assert.equal(s.mail.length, 0);
  assert.notEqual(s.env.BOX.get('home').alarmAt(), null);
  s.env.MAIL.broken = false;
  await s.report('home', key, sick);
  assert.match(s.mail[0].text, /wrong: disks/);
});

test('the weekly says nothing when all is well, and what is wrong in the app unless mail is chosen', async () => {
  const [s, key] = await one();
  await s.report('home', key, well);
  await s.env.FLEET.get('fleet').ring();
  assert.equal(s.mail.length, 0);
  await s.report('home', key, sick);
  const before = s.mail.length;
  assert.equal((await s.order('weekly'))[0], 200);
  assert.equal(s.mail.length, before, 'the weekly goes to the app by default');
  assert.equal((await s.order('alert-prefs', { prefs: { weekly: 'email' } }))[0], 200);
  assert.equal((await s.order('weekly'))[0], 200);
  assert.match(s.mail.at(-1).subject, /1 to look at/);
  assert.match(s.mail.at(-1).text, /home: disks: a pool is not healthy/);
  // the same signed order, recorded and sent again, mails nothing
  const sent = s.mail.length;
  assert.equal((await s.again())[0], 409);
  assert.equal(s.mail.length, sent);
  const [status, body] = await s.order('status');
  assert.equal(status, 200);
  assert.deepEqual(JSON.parse(body)[0].open, { disks: 'a pool is not healthy' });
  assert.equal((await s.order('alert-prefs', { prefs: { weekly: 'loud' } }))[0], 400);
});

test('a box taken off the list is forgotten', async () => {
  const [s, key] = await one();
  later(10);
  assert.equal((await s.publish({}))[0], 200);
  assert.equal((await s.report('home', key, well))[0], 403);
  assert.equal(s.env.BOX.get('home').alarmAt(), null);
});

test('words from a box cannot shape the mail', async () => {
  const [s, key] = await one();
  await s.report('home', key, [{ name: 'disks', ok: false, detail: `x\r\nBcc: other@example.org${'y'.repeat(500)}` }]);
  assert.doesNotMatch(s.mail[0].text, /\r|\nBcc/);
  assert.ok(s.mail[0].text.length < 300);
  assert.equal((await s.report('home', key, [{ name: 'Bad Name', ok: false }]))[0], 400);
});

test('a problem that stays open is said again once a day, and silence too', async () => {
  const [s, key] = await one();
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 1);
  later(60 * 60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 1);
  later(24 * 60 * 60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 2);
  assert.match(s.mail[1].subject, /home needs a look \(still\)/);
  assert.match(s.mail[1].text, /still wrong: disks: a pool is not healthy/);
  // not again the same day
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 2);
  await s.report('home', key, well);
  assert.match(s.mail[2].subject, /well again/);
  // silent, and still silent a day later, and not more often
  later(16 * 60);
  await s.ring('home');
  assert.match(s.mail[3].subject, /home is silent$/);
  later(60 * 60);
  await s.ring('home');
  assert.equal(s.mail.length, 4);
  later(24 * 60 * 60);
  await s.ring('home');
  assert.match(s.mail[4].subject, /home is silent \(still\)/);
  assert.notEqual(s.env.BOX.get('home').alarmAt(), null);
});

test('a box waiting at boot to unlock is kept for the app, and mailed if the admins choose', async () => {
  const [s, key] = await one();
  await s.report('home', key, [{ name: 'unlock-wait', ok: false, detail: 'waiting at boot to unlock: approve it' }]);
  assert.equal(s.mail.length, 0);
  await s.report('home', key, [{ name: 'unlock-wait', ok: true }, ...well]);
  const [, h] = await s.order('status');
  assert.ok(JSON.parse(h)[0].history.some((e) => /wrong: unlock-wait: waiting at boot to unlock/.test(e.text)));
  assert.equal((await s.order('alert-prefs', { prefs: { service: 'email' } }))[0], 200);
  await s.report('home', key, [{ name: 'unlock-wait', ok: false, detail: 'waiting at boot to unlock: approve it' }]);
  assert.match(s.mail[0].text, /wrong: unlock-wait: waiting at boot to unlock: approve it/);
  await s.report('home', key, [{ name: 'unlock-wait', ok: true }, ...well]);
  assert.match(s.mail[1].text, /well again: unlock-wait/);
});

// the release a box keeps, as os/base/alerts/report.sh says it
const release = (kept, more = {}) => ({ name: 'release', ok: true, detail: '', kept, trial: null, booted: true, bootId: '00000000-0000-0000-0000-000000000001', failed: null, ...more });

// the same after a restart into it
const BOOT1 = '00000000-0000-0000-0000-000000000001';
const BOOT2 = '00000000-0000-0000-0000-000000000002';
const booted = (kept, more = {}) => release(kept, { bootId: BOOT2, ...more });

// a release as the admin signs it, ordering `before` and then `box`
function signedRelease(counter, order, { key = admin, urgent = false } = {}) {
  const release = JSON.stringify({ counter, rev: 'r', created: 1, boxes: {}, order, ...(urgent ? { urgent } : {}) });
  return { release, releaseSig: key.sign(release, 'commonty-release') };
}

// a box's TPM-signed question about a signed release
function question(name, key, signed, at = (later(1), now())) {
  const text = JSON.stringify(signed);
  const hex = createHash('sha256').update(text).digest('hex');
  return { box: name, at, question: text, sig: key.sign(`commonty rollout v1\0${name}\0${at}\0${hex}`) };
}

async function fleet(...names) {
  const s = service(false, fleetEnv);
  const keys = Object.fromEntries(names.map((n) => [n, boxKey()]));
  const boxes = Object.fromEntries(names.map((n) => [n, { key: keys[n].public, owner: 'admin' }]));
  assert.equal((await s.publish(boxes))[0], 200);
  // asked about a release whose first wave is `order`
  const asks = async (box, counter, order, more = {}) => {
    const [status, body] = await s.post('/api/rollout', question(box, keys[box], signedRelease(counter, order, more)));
    assert.equal(status, 200, body);
    return JSON.parse(body);
  };
  // the box and those named in the release's first wave
  const may = (box, counter, before = []) => asks(box, counter, [...before, box]);
  s.asks = asks;
  return [s, keys, may];
}

let fleetEnv = {};
const DAY = 24 * 60 * 60;
// the boxes report every ten minutes for `seconds`, each as `checks` says
async function reporting(s, keys, checks, seconds) {
  for (let t = 0; t < seconds; t += 600) {
    later(600);
    for (const [name, list] of Object.entries(checks)) await s.report(name, keys[name], typeof list === 'function' ? list() : list);
  }
}
const rolloutMail = (s) => s.mail.filter((m) => /rollout of/.test(m.subject));

test('the boxes of a wave restart one at a time: the next goes once the one before is back', async () => {
  const [s, k, may] = await fleet('a', 'b', 'c');
  // a never reports: it holds nobody back
  for (const n of ['b', 'c']) await s.report(n, k[n], [...well, release(4)]);
  assert.deepEqual(await may('c', 5, ['a', 'b']), { go: true, why: '' });
  const held = await may('b', 5, ['a', 'c']);
  assert.equal(held.go, false);
  assert.match(held.why, /^c is restarting: one box restarts at a time$/);
  assert.ok(held.after - now() <= 5 * 60 && held.after > now(), 'asked again soon');
  // c asks again before it restarts: it still has its turn
  assert.equal((await may('c', 5, ['a', 'b'])).go, true);
  // back on it, but not proved yet
  later(120);
  await s.report('c', k.c, [...well, booted(4, { trial: 5 })]);
  assert.equal((await may('b', 5, ['a', 'c'])).go, false);
  later(60);
  await s.report('c', k.c, [...well, booted(5)]);
  assert.deepEqual(await may('b', 5, ['a', 'c']), { go: true, why: '' });
  assert.equal(rolloutMail(s).length, 0);
});

test('a box let go that did not restart, or was taken off the list, gives its turn up', async () => {
  const [s, k, may] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(4)]);
  assert.equal((await may('a', 5, ['b'])).go, true);
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await may('b', 5, ['a'])).go, false);
  // twenty minutes on, still the boot it had
  await reporting(s, k, { a: [...well, release(4)], b: [...well, release(4)] }, 1200);
  assert.equal((await may('b', 5, ['a'])).go, true);
  assert.equal((await may('a', 5, ['b'])).go, false);
  assert.equal((await s.publish({ a: { key: k.a.public, owner: 'admin' } }))[0], 200);
  assert.equal((await may('a', 5, ['b'])).go, true);
});

test('no box restarts while another does not answer, for a day at most', async () => {
  const [s, k, may] = await fleet('a', 'b', 'c');
  for (const n of ['a', 'b', 'c']) await s.report(n, k[n], [...well, release(4)]);
  // c is switched off by hand
  await reporting(s, k, { a: [...well, release(4)], b: [...well, release(4)] }, 1800);
  const held = await may('a', 5, ['b', 'c']);
  assert.equal(held.go, false);
  assert.match(held.why, /^c does not answer: one box restarts at a time$/);
  await reporting(s, k, { a: [...well, release(4)], b: [...well, release(4)] }, DAY);
  assert.equal((await may('a', 5, ['b', 'c'])).go, true);
  // a goes and never comes back: a day later b goes
  await reporting(s, k, { b: [...well, release(4)] }, DAY - 600);
  assert.equal((await may('b', 5, ['a', 'c'])).go, false);
  await reporting(s, k, { b: [...well, release(4)] }, 1200);
  assert.equal((await may('b', 5, ['a', 'c'])).go, true);
});

test('a turn that is not used is lost for an hour, told once, and the box that waits goes', async () => {
  const [s, k, may] = await fleet('a', 'b');
  const old = { a: [...well, release(4)], b: [...well, release(4)] };
  for (const n of ['a', 'b']) await s.report(n, k[n], old[n]);
  assert.equal((await may('a', 5, ['b'])).go, true);
  // a cannot restart and asks every five minutes, still on its old boot
  let went;
  for (let t = 300; t <= 3600 && !went; t += 300) {
    later(300);
    if (t % 600 === 0) for (const n of ['a', 'b']) await s.report(n, k[n], old[n]);
    const a = (await may('a', 5, ['b'])).go;
    const b = (await may('b', 5, ['a'])).go;
    assert.ok(!(a && b), `both at ${t}`);
    if (b) went = t;
  }
  assert.ok(went && went <= 1800, `b went after ${went}`);
  assert.equal((await may('a', 5, ['b'])).go, false);
  assert.equal(s.mail.filter((m) => m.subject.includes('a did not restart in its turn')).length, 1);
});

test('a turn ends when the box is up on the release and healthy, or has gone back', async () => {
  for (const [after, go] of [
    [[booted(4)], false], // another boot, and not on the release
    [[booted(5, { trial: null }), { name: 'services', ok: false, detail: 'x' }], false], // up on it, not healthy
    [[booted(5)], true],
    [[booted(4, { failed: 5 })], true],
  ]) {
    const [s, k, may] = await fleet('a', 'b');
    for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(4)]);
    assert.equal((await may('a', 5, ['b'])).go, true);
    later(120);
    const names = after.map((c) => c.name);
    await s.report('a', k.a, [...well.filter((c) => !names.includes(c.name)), ...after]);
    // (only the turn is asked: a box that went back has paused the rollout)
    const [, body] = await s.post('/api/rollout', question('b', k.b, { ...signedRelease(5, ['a', 'b']), turn: true }));
    assert.equal(JSON.parse(body).go, go, JSON.stringify(after));
  }
});

test('a turn of a release long finished says nothing of its box today', async () => {
  const [s, k, may] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(4)]);
  assert.equal((await may('a', 5, ['b'])).go, true);
  const bad = [{ name: 'services', ok: false, detail: 'x' }, ...well.filter((c) => c.name !== 'services')];
  await reporting(s, k, { a: [...bad, booted(5)], b: [...well, release(4)] }, 2 * DAY);
  const mails = s.mail.length;
  // (only the turn is asked: the fault has paused the rollout)
  const [, body] = await s.post('/api/rollout', question('b', k.b, { ...signedRelease(5, ['a', 'b']), turn: true }));
  assert.equal(JSON.parse(body).go, true);
  assert.equal(s.mail.slice(mails).filter((m) => /passed over|its turn/.test(m.subject)).length, 0);
});

test('a box that comes and goes holds the others up for a day at most, and is told', async () => {
  const [s, k, may] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(4)]);
  let went;
  // b answers once in fifty minutes
  for (let t = 600; t <= 2 * DAY && !went; t += 600) {
    later(600);
    await s.report('a', k.a, [...well, release(4)]);
    if (t % 3000 === 0) await s.report('b', k.b, [...well, release(4)]);
    if (t % 3000 === 1800 && (await may('a', 5, ['b'])).go) went = t;
  }
  // half an hour each time, and the time it answered is not counted
  assert.ok(went >= DAY && went < 2 * DAY, `a went after ${went}`);
  assert.equal(s.mail.filter((m) => m.subject.includes('b is passed over')).length, 1);
});

test('a box silent for a moment days ago still has the others wait in its own turn', async () => {
  const [s, k, may] = await fleet('a', 'b');
  const old = { a: [...well, release(4)], b: [...well, release(4)] };
  for (const n of ['a', 'b']) await s.report(n, k[n], old[n]);
  await reporting(s, k, { a: old.a }, 1800);
  assert.match((await may('a', 5, ['b'])).why, /^b does not answer/);
  await reporting(s, k, old, 2 * DAY);
  assert.equal((await may('b', 5, ['a'])).go, true);
  later(300);
  await s.report('a', k.a, old.a);
  assert.match((await may('a', 5, ['b'])).why, /^b is restarting/);
});

test('a box passed over that then takes its turn restarts alone', async () => {
  const [s, k, may] = await fleet('a', 'b', 'c');
  const old = Object.fromEntries(['a', 'b', 'c'].map((n) => [n, [...well, release(4)]]));
  for (const n of ['a', 'b', 'c']) await s.report(n, k[n], old[n]);
  // b is away for hours at a time, answering in between, until it is passed over
  for (let t = 0; t < 5 && !s.mail.some((m) => m.subject.includes('b is passed over')); t += 1) {
    await reporting(s, k, { a: old.a, c: old.c }, 8 * 3600);
    await may('a', 5, ['b', 'c']);
    await reporting(s, k, old, 1200);
  }
  assert.ok(s.mail.some((m) => m.subject.includes('b is passed over')));
  await reporting(s, k, old, 3 * 3600);
  assert.equal((await may('b', 5, ['a', 'c'])).go, true);
  later(300);
  for (const n of ['a', 'c']) {
    await s.report(n, k[n], old[n]);
    assert.match((await may(n, 5, ['b'])).why, /^b is restarting/);
  }
});

test('a turn that ended well stays ended, and the time since is not time away', async () => {
  // a is asked about during its turn or not, and one check fails long after it
  for (const [asked, well_for] of [[true, 2 * DAY], [false, 23 * 3600]]) {
    const [s, k, may] = await fleet('a', 'b');
    const old = [...well, release(4)];
    const up = [...well, booted(5)];
    for (const n of ['a', 'b']) await s.report(n, k[n], old);
    // (only the turn is asked: a fault pauses the rollout)
    const ask = async () => JSON.parse((await s.post('/api/rollout', question('b', k.b, { ...signedRelease(5, ['a', 'b']), turn: true, bootId: BOOT1 })))[1]);
    assert.equal((await may('a', 5, ['b'])).go, true);
    later(60);
    if (asked) assert.equal((await may('b', 5, ['a'])).go, false);
    later(60);
    await s.report('a', k.a, up);
    await reporting(s, k, { a: up, b: old }, well_for);
    await s.report('a', k.a, [...well.filter((c) => c.name !== 'services'), { name: 'services', ok: false, detail: 'x' }, booted(5)]);
    assert.equal((await ask()).go, true);
    // b does not restart, and an hour later a is really away
    await reporting(s, k, { a: up, b: old }, 3600);
    await reporting(s, k, { b: old }, 5400);
    assert.match((await ask()).why, /^a does not answer/);
    assert.equal(s.mail.filter((m) => m.subject.includes('a is passed over')).length, 0);
  }
});

test('a paused release holds back the restart that would prove it', async () => {
  const [s, k] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(5, { booted: false })]);
  const ask = async (box, counter) => JSON.parse((await s.post('/api/rollout', question(box, k[box], { ...signedRelease(counter, ['a', 'b']), turn: true, bootId: BOOT1 })))[1]);
  assert.equal((await s.asks('b', 5, ['a', 'b'])).go, true);
  later(60);
  await s.report('b', k.b, [...well, booted(4, { failed: 5 })]);
  const held = await ask('a', 5);
  assert.equal(held.go, false);
  assert.match(held.why, /^release 0\.5 is paused/);
  // whatever newer release the box shows with its question
  assert.equal((await ask('a', 6)).go, false);
  // b runs 4 still, which nobody stopped
  assert.equal((await ask('b', 5)).go, true);
});

test('a restart that proves a boot takes its turn, whatever the newest release is', async () => {
  const [s, k] = await fleet('a', 'b', 'c');
  for (const n of ['a', 'b', 'c']) await s.report(n, k[n], [...well, release(5, { booted: false })]);
  const ask = async (box, more) => JSON.parse((await s.post('/api/rollout', question(box, k[box], { ...signedRelease(6, ['c']), bootId: BOOT1, ...more })))[1]);
  // release 6 waits for its wave at a and b; their restart into 5 does not
  assert.equal((await ask('a', {})).go, false);
  assert.equal((await ask('a', { turn: true })).go, true);
  assert.match((await ask('b', { turn: true })).why, /^a is restarting/);
  later(120);
  await s.report('a', k.a, [...well, booted(5)]);
  assert.equal((await ask('b', { turn: true })).go, true);
});

test('a question sent before the first report of a new boot starts from that boot', async () => {
  const [s, k] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(5)]);
  const ask = async (box, bootId) => JSON.parse((await s.post('/api/rollout', question(box, k[box], { ...signedRelease(5, ['a', 'b']), turn: true, bootId })))[1]).go;
  // a has booted since it reported; it reports, and has not restarted yet
  assert.equal(await ask('a', BOOT2), true);
  later(60);
  await s.report('a', k.a, [...well, booted(5)]);
  assert.equal(await ask('b', BOOT1), false);
});

test('an urgent release goes to every box at once', async () => {
  const [s, k] = await fleet('a', 'b');
  for (const n of ['a', 'b']) await s.report(n, k[n], [...well, release(4)]);
  for (const n of ['a', 'b']) assert.equal((await s.asks(n, 6, ['a', 'b'], { urgent: true })).go, true);
});

test('the next wave waits a day for the one before to be healthy on the release', async () => {
  const [s, k] = await fleet('a', 'b', 'c');
  for (const n of ['a', 'b', 'c']) await s.report(n, k[n], [...well, release(4)]);
  // a and b are the release's first wave; c, the only other box, is the tenth
  assert.equal((await s.asks('a', 5, ['a', 'b'])).go, true);
  const began = now();
  const early = await s.asks('c', 5, ['a', 'b']);
  assert.equal(early.go, false);
  assert.match(early.why, /the tenth starts once the first wave has had a day on it/);
  assert.ok(early.after >= began + DAY - 2 && early.after <= began + DAY, `${early.after - began}`);
  // a takes it; b goes off and never comes back
  await s.report('a', k.a, [...well, release(4, { trial: 5 })]);
  await s.report('a', k.a, [...well, release(5)]);
  await reporting(s, k, { a: [...well, release(5)], c: [...well, release(4)] }, DAY);
  // b, silent, is not weighed: one box of one, healthy a day, is enough
  assert.deepEqual(await s.asks('c', 5, ['a', 'b']), { go: true, why: '' });
  assert.equal(rolloutMail(s).length, 0);
});

test('nine in ten of the reachable boxes on the release must be healthy a day', async () => {
  const first = Array.from({ length: 10 }, (_, i) => `w${i}`);
  const [s, k] = await fleet(...first, 'x');
  for (const n of [...first, 'x']) await s.report(n, k[n], [...well, release(4)]);
  assert.equal((await s.asks('w0', 5, first)).go, true);
  const checks = Object.fromEntries([...first.slice(0, 8).map((n) => [n, [...well, release(5)]]), ['x', [...well, release(4)]]]);
  // w8 took it and is not booted into it yet; w9 has not taken it
  checks.w8 = [...well, release(5, { booted: false })];
  checks.w9 = [...well, release(4)];
  await reporting(s, k, checks, DAY + 600);
  const waits = await s.asks('x', 5, first);
  assert.equal(waits.go, false);
  assert.match(waits.why, /8 of 9 reachable boxes on the release healthy a day/);
  assert.match(waits.why, /w8 \(on it, not a day healthy yet\), w9 \(not on it yet\)/);
  // asked again before an hour is out: the same answer, and no box is read
  later(60);
  assert.deepEqual(await s.asks('x', 5, first), waits);
  // w8 goes off: eight of eight
  delete checks.w8;
  await reporting(s, k, checks, 60 * 60);
  assert.match((await s.asks('x', 5, first)).why, /^w8 does not answer/);
  // for a day, and then it holds nobody back
  await reporting(s, k, checks, DAY);
  assert.equal((await s.asks('x', 5, first)).go, true);
});

test('a tenth that is all offline does not hold everyone back once the first wave proved it', async () => {
  const names = Array.from({ length: 11 }, (_, i) => `o${i}`);
  const [s, k] = await fleet('a', ...names);
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await s.asks('a', 5, ['a'])).go, true);
  const { wavesOf } = await import('./worker.js');
  const cohort = await wavesOf(Object.fromEntries(Object.entries(k).map(([n, key]) => [n, { key: key.public }])), ['a'], 5);
  const tenth = names.filter((n) => cohort[n] === 1);
  const rest = names.filter((n) => cohort[n] === 2);
  assert.equal(tenth.length, 2);
  // the tenth never reports; everyone else keeps reporting the old release
  const checks = Object.fromEntries([['a', [...well, release(5)]], ...rest.map((n) => [n, [...well, release(4)]])]);
  await reporting(s, k, checks, DAY + 600);
  assert.equal((await s.asks(tenth[0], 5, ['a'])).go, true);
  assert.equal((await s.asks(rest[0], 5, ['a'])).go, false);
  await reporting(s, k, checks, DAY);
  assert.equal((await s.asks(rest[0], 5, ['a'])).go, true);
});

test('a box enrolled after a rollout began takes the release at once', async () => {
  const [s, k] = await fleet('a', 'x');
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await s.asks('a', 5, ['a'])).go, true);
  assert.equal((await s.asks('x', 5, ['a'])).go, false);
  await s.report('a', k.a, [...well, booted(5)]);
  k.n = boxKey();
  assert.equal((await s.publish(Object.fromEntries(Object.entries(k).map(([n, key]) => [n, { key: key.public, owner: 'admin' }]))))[0], 200);
  const answer = await s.asks('n', 5, ['a']);
  assert.equal(answer.go, true);
  assert.match(answer.why, /new since the rollout began/);
  // the waves of the rollout stay as they began
  assert.equal((await s.asks('x', 5, ['a'])).go, false);
});

test('silence never pauses a rollout, even of a box that started the release', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await may('a', 5, ['b'])).go, true);
  await s.report('a', k.a, [...well, release(4, { trial: 5 })]);
  later(16 * 60);
  await s.ring('a');
  later(60 * 60);
  await s.ring('a');
  // it is mailed as silent, and nothing else
  assert.ok(s.mail.some((m) => /a is silent/.test(m.subject)));
  assert.equal(rolloutMail(s).length, 0);
  assert.match((await may('b', 5, ['a'])).why, /^a is restarting/);
  later(DAY);
  assert.equal((await may('b', 5, ['a'])).go, true);
  // back, fallen back from it: that is a failure
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  const paused = await may('b', 5, ['a']);
  assert.equal(paused.go, false);
  assert.match(paused.why, /stopped at a: it rolled it back; entire rollout paused/);
  assert.ok(paused.after > now());
  assert.equal(rolloutMail(s).length, 1);
});

test('an urgent release skips the waves', async () => {
  const [s, k] = await fleet('a', 'x');
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await s.asks('x', 5, ['a'])).go, false);
  assert.equal((await s.asks('x', 6, ['a'], { urgent: true })).go, true);
});

test('a waiting box is told when to ask again, and the fleet reads no box meanwhile', async () => {
  const [s, k] = await fleet('a', 'b', 'x');
  for (const n of ['a', 'b', 'x']) await s.report(n, k[n], [...well, release(4)]);
  let reads = 0;
  for (const n of ['a', 'b', 'x']) {
    const object = s.env.BOX.get(n);
    const fetch = object.fetch;
    object.fetch = (url, init) => {
      if (new URL(url).pathname === '/rollout') reads += 1;
      return fetch(url, init);
    };
  }
  // the first question of a release reads every box once, for failures seen before it
  await s.asks('a', 5, ['a', 'b']);
  assert.ok(reads <= 6, `${reads}`);
  reads = 0;
  for (let i = 0; i < 5; i += 1) await s.asks('x', 5, ['a', 'b']);
  assert.equal(reads, 0);
  await reporting(s, k, { a: [...well, release(5)], b: [...well, release(4)], x: [...well, release(4)] }, DAY + 600);
  // the day is over: the first wave is read once, and it holds the answer an hour;
  // then who had the turn, and x itself
  assert.equal((await s.asks('x', 5, ['a', 'b'])).go, true);
  assert.ok(reads <= 6, `${reads}`);
  // told to wait for another's restart, it reads that one box
  await s.asks('b', 5, ['a', 'b']);
  reads = 0;
  await s.asks('b', 5, ['a', 'b']);
  assert.equal(reads, 1);
});

test('which boxes are in which wave is fixed by key and release, a tenth at least one', async () => {
  const { wavesOf, waveAdvances } = await import('./worker.js');
  const boxes = Object.fromEntries(Array.from({ length: 26 }, (_, i) => [`b${i}`, { key: boxKey().public }]));
  const five = await wavesOf(boxes, ['b0'], 5);
  assert.equal(five.b0, 0);
  assert.equal(Object.values(five).filter((w) => w === 1).length, 3);
  assert.deepEqual(await wavesOf(boxes, ['b0'], 5), five);
  const others = await Promise.all([6, 7, 8].map((n) => wavesOf(boxes, ['b0'], n)));
  assert.ok(others.some((w) => JSON.stringify(w) !== JSON.stringify(five)));
  assert.equal(Object.values(await wavesOf({ x: { key: 'k' } }, [], 1)).join(), '1');
  const b = (reachable, took, settled) => ({ reachable, took, settled });
  assert.equal(waveAdvances([]), false);
  assert.equal(waveAdvances([b(false, true, false), b(true, false, false), b(true, true, true)]), true);
  assert.equal(waveAdvances([b(true, true, false), b(true, true, true)]), false);
  // a wave all offline holds nobody back once one before proved the release
  assert.equal(waveAdvances([b(false, true, false)]), false);
  assert.equal(waveAdvances([b(false, true, false)], true), true);
  assert.equal(waveAdvances([b(true, true, false)], true), false);
});

test('a pause recorded only for silence, before silence stopped counting, is dropped', async () => {
  const { Fleet } = await import('./worker.js');
  const kept = new Map([['paused', {
    5: { at: 1, why: 'stopped at a: it went silent during the rollout; entire rollout paused' },
    6: { at: 1, why: 'stopped at a: it rolled it back; entire rollout paused' },
    7: { at: 1, why: 'stopped at a: it went silent during the rollout; entire rollout paused', stops: [['a', 'x', 'y']] },
  }]]);
  const storage = { get: async (k) => structuredClone(kept.get(k)), put: async (k, v) => void kept.set(k, structuredClone(v)) };
  assert.deepEqual(Object.keys(await new Fleet({ storage }, {}).pausedNow()), ['6', '7']);
});

test('a release rolled back on a box before stops the rollout', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  const answer = await may('b', 5, ['a']);
  assert.equal(answer.go, false);
  assert.match(answer.why, /stopped at a: it rolled it back/);
  assert.ok(s.mail.some((m) => /rollout of 0.5 stopped at a/.test(m.subject)));
});

test('only a box asks, signed, about a release the admin signed, and nothing else changes anything', async () => {
  const [s, k, may] = await fleet('a', 'b');
  const signed = signedRelease(5, ['a', 'b']);
  const refused = [
    // unsigned, as before
    { box: 'b', counter: 5, before: ['a'] },
    // signed by another box's key
    question('b', k.a, signed),
    // a box not on the list
    question('z', boxKey(), signed),
    // a release no release key signed
    question('b', k.b, signedRelease(5, ['a', 'b'], { key: stranger })),
    // a release signed for something else
    question('b', k.b, { ...signed, releaseSig: admin.sign(signed.release, 'commonty-alerts') }),
    // the box's words changed after the release was signed: a later counter
    question('b', k.b, { ...signed, release: signed.release.replace('"counter":5', '"counter":99') }),
    // stale
    question('b', k.b, signed, now() - 3600),
  ];
  for (const body of refused) {
    const [status] = await s.post('/api/rollout', body);
    assert.ok(status >= 400 && status < 500, `${status} for ${JSON.stringify(body).slice(0, 80)}`);
  }
  assert.equal(s.mail.length, 0);
  // a release that does not name the box puts it in a later wave
  await s.report('a', k.a, [...well, release(4)]);
  const answer = await s.asks('b', 5, ['a']);
  assert.equal(answer.go, false);
  assert.match(answer.why, /the tenth starts once the first wave/);
  assert.equal((await may('b', 5, ['a'])).go, false, 'the waves are fixed when the rollout begins');
  // the same signed question twice: the second is a replay
  const once = question('b', k.b, signed);
  assert.equal((await s.post('/api/rollout', once))[0], 200);
  assert.equal((await s.post('/api/rollout', once))[0], 403);
  // the waves are the signed release's, not the box's: an urgent one waits for nobody
  await s.report('a', k.a, [...well, release(5, { failed: 4 })]);
  const urgent = await s.post('/api/rollout', question('b', k.b, signedRelease(6, ['a', 'b'], { urgent: true })));
  assert.equal(JSON.parse(urgent[1]).go, true);
});

test('the newest rollout is never dropped, however many older ones are asked about', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(40, { failed: 50 })]);
  // a fell back from 50: b waits
  assert.match((await may('b', 50, ['a'])).why, /stopped at a/);
  // releases long superseded are not kept, and are said to be
  for (let n = 1; n <= 30; n += 1) {
    const [status] = await s.post('/api/rollout', question('b', k.b, signedRelease(n, ['a', 'b'])));
    assert.equal(status, n <= 34 ? 409 : 200);
  }
  assert.match((await may('b', 50, ['a'])).why, /stopped at a/);
});

test('a box that said it started and then fell silent holds nobody back after a day', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4, { trial: 5 })]);
  later(DAY);
  await s.report('b', k.b, [...well, release(4)]);
  // the rollout of 5 is first asked about only now, long after a went quiet
  assert.equal((await may('b', 5, ['a'])).go, true);
});

test('a later box regression pauses the entire rollout, survives restart, and alerts every admin', async () => {
  const [s, k, may] = await fleet('first', 'later');
  s.env.OWNERS = '{"admin":"one@example.org","second":"two@example.org"}';
  for (const n of ['first', 'later']) await s.report(n, k[n], [...well, release(4)]);
  assert.equal((await may('first', 5, [])).go, true);
  await s.report('later', k.later, [...well, release(5)]);
  await s.report('later', k.later, [...well, { name: 'storage', ok: false }, release(5)]);
  // The report itself pauses and alerts; no subsequent rollout query is needed.
  const alerts = s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject));
  assert.deepEqual(alerts.map((m) => m.to).sort(), ['one@example.org', 'two@example.org']);
  assert.ok(alerts.every((m) => /entire rollout is paused/.test(m.text)));
  s.env.FLEET.get('fleet').restart();
  s.env.BOX.get('later').restart();
  assert.match((await may('first', 5, [])).why, /storage.*entire rollout paused/);
  await s.report('later', k.later, [...well, { name: 'storage', ok: true }, release(5)]);
  assert.equal((await may('first', 5, [])).go, false);
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
  assert.equal((await s.again())[0], 409);
  assert.equal((await may('first', 5, [])).go, true);
  // A recurrence is new evidence, not suppressed by the old acknowledgement.
  await s.report('later', k.later, [...well, { name: 'storage', ok: false }, release(5)]);
  assert.equal((await may('first', 5, [])).go, false);
});

test('pre-existing storage trouble blocks health but is not blamed on a new release', async () => {
  const [s, k] = await fleet('a', 'b');
  const storage = { name: 'storage', ok: false, detail: 'one copy before updating' };
  await s.report('a', k.a, [...well, storage, release(4)]);
  await s.asks('a', 5, ['a']);
  await s.report('a', k.a, [...well, storage, release(4, { trial: 5 })]);
  await reporting(s, k, { a: [...well, storage, release(5)] }, DAY);
  assert.match((await s.asks('b', 5, ['a'])).why, /0 of 1 reachable boxes on the release healthy a day/);
  assert.equal(rolloutMail(s).length, 0);
  assert.equal((await s.asks('a', 5, ['a'])).go, true);
});

test('silence never counts toward observed health, even without an alarm firing', async () => {
  const [s, k] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4)]);
  await s.asks('a', 5, ['a']);
  await reporting(s, k, { a: [...well, release(5)] }, DAY / 2);
  later(31 * 60);
  await reporting(s, k, { a: [...well, release(5)] }, DAY / 2);
  // a day since the rollout began, not a day of health observed throughout
  const waits = await s.asks('b', 5, ['a']);
  assert.match(waits.why, /a \(on it, not a day healthy yet\)/);
  await reporting(s, k, { a: [...well, release(5)] }, DAY / 2 + 3600);
  assert.equal((await s.asks('b', 5, ['a'])).go, true);
});

test('a mail outage does not lose the fleet pause and notification is retried', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  s.env.MAIL.broken = true;
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  assert.equal((await may('b', 5, [])).go, false);
  s.env.FLEET.get('fleet').restart();
  s.env.MAIL.broken = false;
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  assert.equal(s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject)).length, 1);
});

test('a reboot restarts the observation period; a legacy report cannot establish it', async () => {
  const [s, k] = await fleet('a', 'b', 'c');
  await s.report('a', k.a, [...well, release(4)]);
  await s.asks('a', 5, ['a']);
  await reporting(s, k, { a: [...well, release(5)] }, DAY - 3600);
  await reporting(s, k, { a: [...well, release(5, { bootId: '00000000-0000-0000-0000-000000000002' })] }, 7200);
  assert.match((await s.asks('b', 5, ['a'])).why, /not a day healthy yet/);
  await reporting(s, k, { a: [...well, release(5, { bootId: undefined })] }, DAY + 3600);
  assert.equal((await s.asks('c', 5, ['a'])).go, false);
});

test('a removed admin signing key cannot resume a paused rollout', async () => {
  const [s, k, may] = await fleet('a');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  s.env.ADMIN_KEYS = stranger.public;
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 403);
  const message = JSON.stringify({ at: now(), action: 'resume-rollout', counter: 5 });
  assert.equal((await s.post('/api/admin', { message, signature: stranger.sign(message, 'commonty-unlock') }))[0], 403);
  assert.equal((await s.post('/api/admin', { message, signature: stranger.sign(message) }))[0], 200);
});

test('rollback outcomes are per box, survive restart and retry mail failures; only a failed one is mailed', async () => {
  const [s, k] = await fleet('a', 'b');
  const rollback = { counter: 9, target: 4, withdrawn: 8 };
  await s.report('a', k.a, [...well, release(8, { authorized: 9, rollback })]);
  s.env.FLEET.get('fleet').restart();
  await s.report('a', k.a, [...well, release(8, { authorized: 9, rollback })]);
  await s.report('a', k.a, [...well, release(9, { authorized: 9, rollback })]);
  s.env.MAIL.broken = true;
  await s.report('b', k.b, [...well, release(8, { authorized: 9, rollback, failed: 9 })]);
  s.env.MAIL.broken = false;
  await s.report('b', k.b, [...well, release(8, { authorized: 9, rollback, failed: 9 })]);
  await s.report('b', k.b, [...well, release(8, { authorized: 9, rollback, failed: 9 })]);
  const outcomes = s.mail.filter((m) => /: rollback/.test(m.subject));
  assert.deepEqual(outcomes.map((m) => m.subject), ['Commonty: b: rollback 0.9 failed']);
  const [, history] = await s.order('history');
  const said = JSON.parse(history).history.map((h) => h.text);
  assert.ok(said.some((t) => /a: rollback 0.9 pending/.test(t)) && said.some((t) => /a: rollback 0.9 kept/.test(t)), 'routine outcomes are in the app\'s history');
  const [status, body] = await s.order('status');
  assert.equal(status, 200);
  assert.equal(JSON.parse(body).find((b) => b.box === 'b').release.failed, 9);
  assert.equal((await s.report('a', k.a, [...well, release(9, { rollback: { ...rollback, target: 9 } })]))[0], 400);
});

test('a new failure in the resume second is not hidden by clock granularity', async () => {
  const [s, k, may] = await fleet('a');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  await s.report('a', k.a, [...well, release(5)]);
  await s.report('a', k.a, [...sick, release(5)]);
  later(5);
  const sameSecond = now();
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
  // Two distinct, fresh signed reports arrive in one server-clock second.
  await s.report('a', k.a, [...well, release(5)], sameSecond - 1);
  await s.report('a', k.a, [...sick, release(5)], sameSecond);
  assert.equal((await may('a', 5, [])).go, false);
});

test('concurrent duplicate reports are accepted only once', async () => {
  const [s, k] = await fleet('a');
  later(1);
  const at = now();
  const answers = await Promise.all([
    s.report('a', k.a, [...well, release(5)], at),
    s.report('a', k.a, [...well, release(5)], at),
  ]);
  assert.deepEqual(answers.map(([code]) => code).sort(), [200, 403]);
});

test('a report and a fleet list update cannot deadlock each other', { timeout: 2000 }, async () => {
  const [s, k, may] = await fleet('a');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  await s.report('a', k.a, [...well, release(5)]);
  const send = s.env.MAIL.send;
  let entered;
  const waiting = new Promise((resolve) => { entered = resolve; });
  let releaseMail;
  const gate = new Promise((resolve) => { releaseMail = resolve; });
  s.env.MAIL.send = async (m) => { entered(); await gate; return send(m); };
  const report = s.report('a', k.a, [...sick, release(5)]);
  await waiting;
  const publish = s.publish({ a: { key: k.a.public, owner: 'admin' } });
  releaseMail();
  assert.deepEqual((await Promise.all([report, publish])).map(([code]) => code), [200, 200]);
  assert.equal((await may('a', 5, [])).go, false);
});

for (const reset of ['replace-key', 'forget-readd']) {
  test(`resume does not acknowledge a new identity's first failure: ${reset}`, async () => {
    const [s, k, may] = await fleet('first', 'later');
    for (const n of ['first', 'later']) await s.report(n, k[n], [...well, release(4)]);
    await may('first', 5, []);
    await s.report('later', k.later, [...well, release(4, { failed: 5 })]);
    assert.equal((await may('first', 5, [])).go, false);
    assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
    assert.equal((await may('first', 5, [])).go, true);
    if (reset === 'forget-readd') {
      assert.equal((await s.publish({ first: { key: k.first.public, owner: 'admin' } }))[0], 200);
    } else k.later = boxKey();
    assert.equal((await s.publish(Object.fromEntries(Object.entries(k).map(([n, key]) => [n, { key: key.public, owner: 'admin' }]))))[0], 200);
    s.env.FLEET.get('fleet').restart();
    s.env.BOX.get('later').restart();
    await s.report('later', k.later, [...well, release(4, { failed: 5 })]);
    assert.equal((await may('first', 5, [])).go, false, 'new enrollment failure sequence1 is not the old acknowledged event');
    assert.equal(s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject)).length, 2, 'new enrollment produces a fresh rollout alert');
    await s.report('later', k.later, [...well, release(4, { failed: 5 })]);
    await may('first', 5, []);
    assert.equal(s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject)).length, 2, 'retries of the same failure do not re-alert');
  });
}

test('an interrupted list publication cannot reuse an enrollment identity', async () => {
  const [s, k, may] = await fleet('a');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  const box = s.env.BOX.get('a');
  const fetch = box.fetch;
  let interruptPath;
  box.fetch = async (url, init) => {
    const response = await fetch(url, init);
    if (new URL(url).pathname === interruptPath) {
      interruptPath = undefined;
      throw new Error('crash after box mutation before list publication');
    }
    return response;
  };
  // Reuse one signed timestamp across interrupted attempts. The accepted list
  // has not advanced yet, so the Fleet-owned durable epoch must prevent reuse.
  const at = now() - 40;
  const publish = (boxes) => {
    const message = JSON.stringify({ at, boxes });
    return s.post('/api/boxes', { message, signature: admin.sign(message) });
  };
  k.a = boxKey();
  const boxes = { a: { key: k.a.public, owner: 'admin' } };
  interruptPath = '/expect';
  assert.equal((await publish(boxes))[0], 500);
  s.env.FLEET.get('fleet').restart();
  box.restart();
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  const oldFailure = (await (await box.fetch('https://object/rollout')).json()).failure;
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
  assert.equal((await may('a', 5, [])).go, true);
  interruptPath = '/forget';
  assert.equal((await publish({}))[0], 500);
  s.env.FLEET.get('fleet').restart();
  box.restart();
  assert.equal((await publish(boxes))[0], 200);
  await s.report('a', k.a, [...well, release(4, { failed: 5 })]);
  const nextFailure = (await (await box.fetch('https://object/rollout')).json()).failure;
  assert.equal(nextFailure.sequence, 1);
  assert.notEqual(nextFailure.identity, oldFailure.identity, 'same key and same signed time still receive fresh durable context');
  assert.equal((await may('a', 5, [])).go, false);
});

test('an interrupted identity reset never publishes old failure state under a new key', async () => {
  const { Box } = await import('./worker.js');
  for (const failAfter of ['open', 'failure-sequence', 'active-failure', 'seen', 'box']) {
    const old = boxKey();
    const next = boxKey();
    const kept = new Map([
      ['box', { name: 'a', key: old.public, owner: 'admin' }],
      ['failure', { counter: 5, sequence: 1, why: 'old failure' }],
      ['failure-sequence', 1],
      ['active-failure', 'old event'],
    ]);
    let interrupt = true;
    const crash = (k) => {
      if (interrupt && k === failAfter) { interrupt = false; throw new Error('crash during reset'); }
    };
    const storage = {
      get: async (k) => structuredClone(kept.get(k)),
      put: async (k, v) => { kept.set(k, structuredClone(v)); crash(k); },
      delete: async (k) => { kept.delete(k); crash(k); },
      setAlarm: async () => {},
    };
    const enrollment = { name: 'a', key: next.public, owner: 'admin', epoch: 2 };
    let box = new Box({ storage }, {});
    await assert.rejects(box.expect(enrollment), /crash during reset/);
    if (failAfter !== 'box') assert.equal(kept.get('box').key, old.public, failAfter);
    box = new Box({ storage }, {});
    await box.expect({ ...enrollment, epoch: 3 });
    assert.equal(kept.get('box').key, next.public);
    assert.equal(kept.get('failure'), undefined);
    assert.equal(kept.get('active-failure'), undefined);
    const failure = await box.recordFailure({ counter: 5, why: 'new failure' });
    assert.equal(failure.sequence, 1);
    assert.notEqual(failure.identity, `legacy:${old.public}`);
  }
});

test('a new failure after resume sends a fresh alert and retries only failed delivery', async () => {
  const [s, k, may] = await fleet('a');
  await s.report('a', k.a, [...well, release(4)]);
  await may('a', 5, []);
  await s.report('a', k.a, [...well, release(5)]);
  await s.report('a', k.a, [...sick, release(5)]);
  const alerts = () => s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject));
  assert.equal(alerts().length, 1);
  await s.report('a', k.a, [...well, release(5)]);
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
  s.env.MAIL.broken = true;
  await s.report('a', k.a, [...sick, release(5)]);
  assert.equal((await may('a', 5, [])).go, false);
  assert.equal(alerts().length, 1);
  s.env.MAIL.broken = false;
  await may('a', 5, []);
  assert.equal(alerts().length, 2);
  await s.report('a', k.a, [...sick, release(5)]);
  await may('a', 5, []);
  assert.equal(alerts().length, 2);
});

// ---- Cloudflare usage (docs/internal/cloudflare-budget.md)

test('past half of a free limit is mailed once a day, each limit once', async () => {
  const { FREE, usageTotals, overHalf, checkUsage } = await import('./worker.js');
  const day = (workers, rowsWritten, ws = 0) => ({ viewer: { accounts: [{
    w: [{ sum: { requests: workers } }],
    o: [{ sum: { requests: 1000 } }],
    p: [{ sum: { duration: 10, rowsRead: 5, rowsWritten, inboundWebsocketMsgCount: ws } }],
    k: [{ dimensions: { actionType: 'read' }, sum: { requests: 3 } }, { dimensions: { actionType: 'write' }, sum: { requests: 600 } }],
  }] } });
  const t = usageTotals(day(10, 7, 2000));
  assert.equal(t.objectRequests, 1100, 'incoming WebSocket messages count 1 in 20');
  assert.deepEqual(overHalf(t).map(([k]) => k), ['kvWrites']);
  assert.deepEqual(overHalf(usageTotals(day(FREE.workerRequests / 2, 0))).map(([k]) => k).sort(), ['kvWrites', 'workerRequests']);

  const { env, mail } = local({ OWNERS: '{"admin":"me@example.org"}', FROM: 'alerts@example.org', USAGE_TOKEN: 't', ACCOUNT_ID: 'acct' }, { timers: false });
  let answer = day(10, 7);
  const real = globalThis.fetch;
  globalThis.fetch = async (url, init) => {
    assert.equal(String(url), 'https://api.cloudflare.com/client/v4/graphql');
    assert.equal(init.headers.authorization, 'Bearer t');
    assert.match(JSON.parse(init.body).query, /accountTag: "acct"/);
    return new Response(JSON.stringify({ data: answer }));
  };
  try {
    const at = new Date('2026-12-09T10:00:00Z');
    await checkUsage(env, at);
    assert.equal(mail.length, 1);
    assert.match(mail[0].subject, /KV writes/);
    await checkUsage(env, at);
    assert.equal(mail.length, 1, 'said once that day');
    answer = day(60_000, 7);
    await checkUsage(env, at);
    assert.equal(mail.length, 2, 'a new limit past half is said');
    assert.match(mail[1].subject, /Worker requests/);
    await checkUsage(env, new Date('2026-12-10T10:00:00Z'));
    assert.equal(mail.length, 3, 'and again the next day');
    // 2026-12-09: rows written 18% by 03:07, out at 13:00; on pace is said
    // then, not at half six hours before the end
    answer = day(10, 18_000);
    const early = new Date('2026-12-11T03:07:00Z');
    const over = await checkUsage(env, early);
    assert.deepEqual(over.map(([k]) => k), ['rowsWritten:pace', 'kvWrites']);
    assert.equal(mail.length, 4, "one mail: kvWrites past half, rows on pace");
    assert.match(mail[3].subject, /on pace to run out today: SQLite rows written/);
    assert.match(mail[3].text, /on pace for 139% by midnight/);
    // not in the first two hours, nor a pace that ends the day under
    assert.deepEqual(overHalf(usageTotals(day(10, 5_000)), new Date('2026-12-11T01:00:00Z')).map(([k]) => k), ['kvWrites']);
    assert.deepEqual(overHalf(usageTotals(day(10, 10_000)), new Date('2026-12-11T03:07:00Z')).map(([k]) => k), ['kvWrites']);
    delete env.USAGE_TOKEN;
    assert.deepEqual(await checkUsage(env, at), []);
  } finally {
    globalThis.fetch = real;
  }
});

// Every counter the free plan limits is read and warned of, not only
// requests: rows written and read, KV writes, GB-s
test('every daily limit is warned of past half, and past 70% puts the brake on (60% of requests, and quiet)', async () => {
  const { FREE, usageTotals, overHalf, brake, overBrake, SLOW_KEY, QUIET_KEY, QUIET_LIMITS, USAGE_QUIET } = await import('./worker.js');
  const day = (o) => ({ viewer: { accounts: [{
    w: [{ sum: { requests: o.workerRequests ?? 0 } }],
    o: [{ sum: { requests: o.objectRequests ?? 0 } }],
    p: [{ sum: { duration: o.objectDuration ?? 0, rowsRead: o.rowsRead ?? 0, rowsWritten: o.rowsWritten ?? 0, inboundWebsocketMsgCount: 0 } }],
    k: [{ dimensions: { actionType: 'read' }, sum: { requests: o.kvReads ?? 0 } }, { dimensions: { actionType: 'write' }, sum: { requests: o.kvWrites ?? 0 } }],
  }] } });
  for (const k of Object.keys(FREE)) {
    const t = usageTotals(day({ [k]: FREE[k] * 0.55 }));
    assert.deepEqual(overHalf(t).map(([x]) => x), [k], k);
    assert.deepEqual(overBrake(t), [], `${k}: 55% is no brake`);
    assert.deepEqual(overBrake(usageTotals(day({ [k]: FREE[k] * 0.7 }))), [k], k);
  }
  const kv = new Map();
  let puts = 0;
  const env = { CONTROL: { get: async (k) => kv.get(k) ?? null, put: async (k, v) => { puts += 1; kv.set(k, v); } } };
  const at = new Date('2026-12-10T09:07:00Z');
  assert.equal(await brake(env, usageTotals(day({ rowsWritten: 60_000 })), at), null);
  assert.equal(kv.size, 0);
  const b = await brake(env, usageTotals(day({ rowsWritten: 71_000 })), at);
  assert.deepEqual(b, { until: Date.parse('2026-12-11T00:00:00Z') / 1000, over: ['rowsWritten'] });
  assert.equal(kv.get(SLOW_KEY), String(b.until));
  assert.equal(kv.get(QUIET_KEY), String(b.until), 'quiet with the brake');
  await brake(env, usageTotals(day({ rowsWritten: 80_000 })), new Date('2026-12-10T10:07:00Z'));
  assert.equal(puts, 2, 'each key written once a day');
  // the requests every Worker shares brake at 60%, and go quiet
  for (const k of QUIET_LIMITS) {
    assert.deepEqual(overBrake(usageTotals(day({ [k]: FREE[k] * 0.59 }))), [], k);
    assert.deepEqual(overBrake(usageTotals(day({ [k]: FREE[k] * USAGE_QUIET }))), [k], k);
  }
  kv.clear();
  const q = await brake(env, usageTotals(day({ objectRequests: 61_000 })), at);
  assert.deepEqual(q.over, ['objectRequests']);
  assert.equal(kv.get(QUIET_KEY), String(q.until));
  assert.equal(kv.get(SLOW_KEY), String(q.until));
  // no binding: nothing to do
  assert.equal(await brake({}, usageTotals(day({ rowsWritten: 90_000 })), at), null);
});

// 2026-12-20: the relay ran the day's Durable Object requests out in an
// hour. Past 60% of them the fleet goes quiet and the owners hear it once
test('past 60% of the day\'s requests the fleet goes quiet and the owners are told once', async () => {
  const { checkUsage, QUIET_KEY } = await import('./worker.js');
  const { env, mail } = local({ OWNERS: '{"admin":"me@example.org"}', FROM: 'alerts@example.org', USAGE_TOKEN: 't', ACCOUNT_ID: 'acct' }, { timers: false });
  const kv = new Map();
  env.CONTROL = { get: async (k) => kv.get(k) ?? null, put: async (k, v) => void kv.set(k, v) };
  const answer = { viewer: { accounts: [{
    w: [{ sum: { requests: 40_000 } }],
    o: [{ sum: { requests: 61_000 } }],
    p: [{ sum: { duration: 10, rowsRead: 5, rowsWritten: 5, inboundWebsocketMsgCount: 0 } }],
    k: [],
  }] } };
  const real = globalThis.fetch;
  globalThis.fetch = async () => new Response(JSON.stringify({ data: answer }));
  try {
    const at = new Date('2026-12-20T14:07:00Z');
    await checkUsage(env, at);
    assert.equal(kv.get(QUIET_KEY), String(Date.parse('2026-12-21T00:00:00Z') / 1000));
    assert.equal(mail.length, 1);
    assert.match(mail[0].subject, /quiet mode on/);
    assert.match(mail[0].text, /Quiet mode until 2026-12-21 00:00 UTC/);
    assert.match(mail[0].text, /Unlock keeps the rest of the day/);
    await checkUsage(env, new Date('2026-12-20T14:22:00Z'));
    assert.equal(mail.length, 1, 'told once that day');
  } finally {
    globalThis.fetch = real;
  }
});

// ---- what is mailed (David, 2026-12-09): real problems only, once each

test('a normal update and restart send nothing', async () => {
  const [s, key] = await one(true);
  const boot = (n) => `00000000-0000-0000-0000-00000000000${n}`;
  const rel = (kept, more = {}) => ({ name: 'release', ok: true, detail: '', kept, trial: null, booted: true, bootId: boot(1), failed: null, ...more });
  await s.report('home', key, [...well, rel(4)]);
  later(5 * 60);
  // the new release on trial, services restarting as it switches
  await s.report('home', key, [...well, { name: 'services', ok: false, detail: 'failed: commonty-storage.service' }, rel(4, { trial: 5, booted: false })]);
  // the box reboots into it: a few minutes without a report
  later(4 * 60);
  await s.ring('home');
  later(2 * 60);
  await s.report('home', key, [...well, { name: 'unlock-wait', ok: true }, rel(5, { bootId: boot(2) })]);
  later(5 * 60);
  await s.ring('home');
  await s.report('home', key, [...well, rel(5, { bootId: boot(2) })]);
  later(15 * 60);
  await s.ring('home');
  assert.deepEqual(s.mail, []);
  const [, body] = await s.order('status');
  assert.ok(JSON.parse(body)[0].history.some((e) => /wrong: services/.test(e.text)), 'the blip is in the app\'s history');
});

test('a storage problem that stays is mailed once, then once when mended', async () => {
  const [s, key] = await one(true);
  await s.report('home', key, well);
  later(60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 0, 'not at once: it may pass');
  later(9 * 60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 1);
  assert.match(s.mail[0].subject, /home needs a look/);
  later(9 * 60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 1, `not again while it stays: ${s.mail.map((m) => m.subject + '|' + m.text).join(' // ')}`);
  later(60);
  await s.report('home', key, well);
  assert.equal(s.mail.length, 1, 'said once it has stayed well');
  for (let i = 0; i < 6; i += 1) {
    later(10 * 60);
    await s.report('home', key, well);
  }
  assert.equal(s.mail.length, 2);
  assert.match(s.mail[1].subject, /well again/);
});

test('a check that comes and goes is mailed once, and once when it has stayed well an hour', async () => {
  const [s, key] = await one(true);
  await s.report('home', key, sick);
  later(9 * 60);
  await s.report('home', key, sick);
  assert.equal(s.mail.length, 1);
  for (let turn = 0; turn < 6; turn += 1) {
    later(50 * 60);
    await s.report('home', key, well);
    later(5 * 60);
    await s.report('home', key, sick);
  }
  assert.equal(s.mail.length, 1, s.mail.map((m) => m.text).join(' // '));
  await s.report('home', key, well);
  const [, body] = await s.order('status');
  assert.deepEqual(JSON.parse(body)[0].open, {}, 'well is not shown as wrong while it waits to be said');
  later(59 * 60);
  await s.report('home', key, well);
  assert.equal(s.mail.length, 1);
  later(2 * 60);
  await s.report('home', key, well);
  await s.report('home', key, well);
  assert.equal(s.mail.length, 2);
  assert.match(s.mail[1].text, /well again: disks/);
});

test('a rollout stopped by a check that comes and goes is mailed once', async () => {
  const s = service(false, { ...fleetEnv, SETTLE: String(60 * 60) });
  const key = boxKey();
  assert.equal((await s.publish({ a: { key: key.public, owner: 'admin' } }))[0], 200);
  const bad = [{ name: 'services', ok: false, detail: 'failed: x' }, release(5)];
  const good = [{ name: 'services', ok: true, detail: '' }, release(5)];
  await s.report('a', key, [release(4)]);
  assert.equal((await s.post('/api/rollout', question('a', key, signedRelease(5, ['a']))))[0], 200);
  await s.report('a', key, good);
  const stops = () => s.mail.filter((m) => /rollout of 0.5 stopped/.test(m.subject)).length;
  await s.report('a', key, bad);
  assert.equal(stops(), 1);
  for (let turn = 0; turn < 4; turn += 1) {
    later(10 * 60);
    await s.report('a', key, good);
    later(5 * 60);
    await s.report('a', key, bad);
  }
  assert.equal(stops(), 1);
  // resumed by an admin, it says when it stops again
  assert.equal((await s.order('resume-rollout', { counter: 5 }))[0], 200);
  later(5 * 60);
  await s.report('a', key, good);
  later(5 * 60);
  await s.report('a', key, bad);
  assert.equal(stops(), 2);
  // after an hour well, the same check failing is a new matter
  await s.report('a', key, good);
  later(61 * 60);
  await s.report('a', key, good);
  await s.report('a', key, bad);
  assert.equal(stops(), 3);
});

test('a box that cannot fetch the list of boxes pauses no rollout', async () => {
  const [s, k, may] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, release(4)]);
  assert.equal((await may('a', 5, ['b'])).go, true);
  await s.report('a', k.a, [...well, { name: 'boxes-list', ok: true, detail: '' }, booted(5)]);
  await s.report('a', k.a, [...well, { name: 'boxes-list', ok: false, detail: 'the list of boxes could not be fetched for a day' }, booted(5)]);
  later(10 * 60);
  await s.report('a', k.a, [...well, { name: 'boxes-list', ok: false, detail: 'the list of boxes could not be fetched for a day' }, booted(5)]);
  // the rollout goes on: no pause, none mailed
  const next = await may('b', 5, ['a']);
  assert.equal(next.go, true, next.why);
  assert.equal(rolloutMail(s).length, 0);
  // it is still told, in its own words
  assert.ok(s.mail.some((m) => /boxes-list: the list of boxes could not be fetched/.test(m.text)));
});

test('a box down longer than its silence is mailed; a box in a reboot loop is kept for the app', async () => {
  const [s, key] = await one(true);
  await s.report('home', key, well);
  later(21 * 60);
  await s.ring('home');
  assert.equal(s.mail.length, 1);
  assert.match(s.mail[0].subject, /home is silent/);
  const unclean = (n) => [{ name: 'restart', ok: false, detail: 'restarted without shutting down' }, { name: 'release', ok: true, detail: '', kept: 1, trial: null, booted: true, bootId: `00000000-0000-0000-0000-00000000001${n}`, failed: null }];
  for (let n = 0; n < 5; n += 1) {
    later(5 * 60);
    await s.report('home', key, unclean(n));
  }
  assert.equal(s.mail.filter((m) => /reboot loop/.test(m.text)).length, 0);
  const [, body] = await s.order('status');
  assert.ok(JSON.parse(body)[0].history.some((e) => e.kind === 'reboot-loop'));
  assert.equal((await s.order('alert-prefs', { prefs: { 'reboot-loop': 'email' } }))[0], 200);
  later(61 * 60);
  for (let n = 5; n < 10; n += 1) {
    later(5 * 60);
    await s.report('home', key, unclean(n));
  }
  assert.equal(s.mail.filter((m) => /reboot loop/.test(m.text)).length, 1);
});

test('a published release is mailed once, before any box asks, and only a signed one', async () => {
  const s = service();
  const notice = (counter, key = admin, namespace = 'commonty-release') => {
    const release = JSON.stringify({ counter, rev: 'a'.repeat(40), created: 1, boxes: { home: {} }, order: ['home'] });
    return s.post('/v1/release', { release, signature: key.sign(release, namespace) });
  };
  const told = () => s.mail.filter((m) => /goes out tonight/.test(m.subject));
  assert.equal((await notice(7, stranger))[0], 403);
  assert.equal((await notice(7, admin, 'commonty-alerts'))[0], 403);
  assert.equal(told().length, 0);
  assert.equal((await notice(7))[0], 200);
  assert.equal(told().length, 1);
  assert.match(told()[0].text, /0\.7 is published, built from a{40}/);
  assert.match(told()[0].text, /Signed with: /);
  // told once; an older one is not news
  await notice(7);
  await notice(6);
  assert.equal(told().length, 1);
  await notice(8);
  assert.equal(told().length, 2);
});

test('once releases are announced, no box starts one that was not', async () => {
  const [s, keys] = await fleet('a');
  const announce = (counter) => {
    const release = JSON.stringify({ counter, rev: 'r', created: 1, boxes: {}, order: ['a'] });
    return s.post('/v1/release', { release, signature: admin.sign(release, 'commonty-release') });
  };
  const ask = async (counter) => JSON.parse((await s.post('/api/rollout', question('a', keys.a, signedRelease(counter, ['a']))))[1]);
  assert.equal((await announce(7))[0], 200);
  assert.equal((await ask(7)).go, true);
  const unannounced = await ask(8);
  assert.equal(unannounced.go, false);
  assert.match(unannounced.why, /not announced/);
  await announce(8);
  assert.equal((await ask(8)).go, true);
});

test('an announcement is of exact bytes, and never far past the last', async () => {
  const [s, keys] = await fleet('a');
  const words = (counter, rev = 'r') => JSON.stringify({ counter, rev, created: 1, boxes: {}, order: ['a'] });
  const announce = (w) => s.post('/v1/release', { release: w, signature: admin.sign(w, 'commonty-release') });
  const ask = async (w) => JSON.parse((await s.post('/api/rollout', question('a', keys.a, { release: w, releaseSig: admin.sign(w, 'commonty-release') })))[1]);
  assert.equal((await announce(words(7)))[0], 200);
  // far past the last: refused, and it does not open anything below it
  assert.equal((await announce(words(100)))[0], 409);
  assert.equal((await ask(words(100))).go, false);
  // the same number with other bytes: refused, and boxes wait on those bytes
  assert.equal((await announce(words(7, 'other')))[0], 409);
  assert.equal((await ask(words(7, 'other'))).go, false);
  assert.equal((await ask(words(7))).go, true);
  // older than the last announced
  assert.equal((await announce(words(8)))[0], 200);
  assert.equal((await announce(words(6)))[0], 409);
});

test("CI's release is announced only with the release train's GitHub token, and boxes wait until it is", async () => {
  const ci = sshKey('ci');
  const rsa = generateKeyPairSync('rsa', { modulusLength: 2048 });
  const jwk = { ...rsa.publicKey.export({ format: 'jwk' }), kid: 'k1' };
  const rule = {
    keys: [ci.public],
    issuer: 'https://token.actions.githubusercontent.com',
    workflow: 'https://github.com/o/r/.github/workflows/release.yml',
    repository: 'https://github.com/o/r',
    ref: 'refs/heads/main',
    triggers: ['schedule'],
    environment: 'release',
  };
  fleetEnv = { CI_RELEASE_RULE: JSON.stringify(rule), OIDC_JWKS: JSON.stringify({ keys: [jwk] }) };
  const [s, keys] = await fleet('a');
  fleetEnv = {};
  const rev = 'c'.repeat(40);
  const token = (over = {}, key = rsa.privateKey, kid = 'k1') => {
    const b = (o) => Buffer.from(JSON.stringify(o)).toString('base64url');
    const claims = {
      iss: 'https://token.actions.githubusercontent.com', aud: 'commonty-alerts', exp: now() + 300, iat: now(),
      repository: 'o/r', ref: 'refs/heads/main', workflow_ref: 'o/r/.github/workflows/release.yml@refs/heads/main',
      event_name: 'schedule', environment: 'release', runner_environment: 'github-hosted', sha: rev, ...over,
    };
    const body = `${b({ alg: 'RS256', kid })}.${b(claims)}`;
    return `${body}.${sign('sha256', Buffer.from(body), key).toString('base64url')}`;
  };
  const w = JSON.stringify({ counter: 9, rev, created: 1, boxes: {}, order: ['a'] });
  const announce = (oidc) => s.post('/v1/release', { release: w, signature: ci.sign(w, 'commonty-release'), oidc });
  const ask = async () => JSON.parse((await s.post('/api/rollout', question('a', keys.a, { release: w, releaseSig: ci.sign(w, 'commonty-release') })))[1]);
  // nothing announced yet, still CI's release waits
  assert.equal((await ask()).go, false);
  // counting starts from a person's release
  const first = JSON.stringify({ counter: 8, rev: 'r', created: 1, boxes: {}, order: ['a'] });
  assert.equal((await s.post('/v1/release', { release: first, signature: admin.sign(first, 'commonty-release') }))[0], 200);
  // the key alone, a token of another commit, workflow, trigger or key
  assert.equal((await announce(undefined))[0], 403);
  for (const over of [{ sha: 'd'.repeat(40) }, { workflow_ref: 'o/r/.github/workflows/other.yml@refs/heads/main' },
    { event_name: 'workflow_dispatch' }, { environment: 'other' }, { ref: 'refs/heads/x' }, { aud: 'x' },
    { exp: now() - 3600 }, { runner_environment: 'self-hosted' }]) {
    const [status, body] = await announce(token(over));
    assert.equal(status, 403, `${JSON.stringify(over)}: ${body}`);
  }
  const stranger = generateKeyPairSync('rsa', { modulusLength: 2048 });
  assert.equal((await announce(token({}, stranger.privateKey)))[0], 403);
  assert.equal((await ask()).go, false);
  // the train's own token
  assert.equal((await announce(token()))[0], 200);
  assert.match(s.mail.at(-1).text, /0\.9 is published/);
  assert.equal((await ask()).go, true);
});

test("CI's key is no release key: without the rule its releases are refused", async () => {
  const ci = sshKey('ci2');
  const [s, keys] = await fleet('a');
  const w = JSON.stringify({ counter: 3, rev: 'r', created: 1, boxes: {}, order: ['a'] });
  assert.equal((await s.post('/v1/release', { release: w, signature: ci.sign(w, 'commonty-release') }))[0], 403);
  assert.equal((await s.post('/api/rollout', question('a', keys.a, { release: w, releaseSig: ci.sign(w, 'commonty-release') })))[0], 403);
});

test('before any announcement, counting starts from the last release known, never from nothing', async () => {
  const [s, keys] = await fleet('a');
  const words = (counter) => JSON.stringify({ counter, rev: 'r', created: 1, boxes: {}, order: ['a'] });
  const announce = (counter) => { const w = words(counter); return s.post('/v1/release', { release: w, signature: admin.sign(w, 'commonty-release') }); };
  // a box asked about 20 before announcements began
  await s.post('/api/rollout', question('a', keys.a, { release: words(20), releaseSig: admin.sign(words(20), 'commonty-release') }));
  assert.equal((await announce(5))[0], 409);
  assert.equal((await announce(20))[0], 409);
  assert.equal((await announce(20 + 17))[0], 409);
  assert.equal((await announce(21))[0], 200);
});

test("the counter kept before announcements by digest is where counting goes on", async () => {
  const s = service();
  await s.env.FLEET.get('fleet').storage.put('released', 30);
  const words = (counter) => JSON.stringify({ counter, rev: 'r', created: 1, boxes: {}, order: [] });
  const announce = (counter) => { const w = words(counter); return s.post('/v1/release', { release: w, signature: admin.sign(w, 'commonty-release') }); };
  assert.equal((await announce(29))[0], 409);
  assert.equal((await announce(100))[0], 409);
  assert.equal((await announce(31))[0], 200);
});

test("with nothing known, CI's release cannot set where counting starts", async () => {
  const ci = sshKey('ci3');
  const s = service(false, { CI_RELEASE_RULE: JSON.stringify({ keys: [ci.public], ref: 'refs/heads/main', triggers: ['schedule'] }) });
  const w = JSON.stringify({ counter: 4, rev: 'r', created: 1, boxes: {}, order: [] });
  const [status] = await s.post('/v1/release', { release: w, signature: ci.sign(w, 'commonty-release'), oidc: 'x.y.z' });
  assert.notEqual(status, 200);
});

test("a day burning Cloudflare's free limits holds rollouts back until the next UTC day, urgent ones aside", async () => {
  const [s, keys] = await fleet('a');
  const w = (counter, urgent = false) => JSON.stringify({ counter, rev: 'r', created: 1, boxes: {}, order: ['a'], ...(urgent ? { urgent } : {}) });
  const ask = async (words) => JSON.parse((await s.post('/api/rollout', question('a', keys.a, { release: words, releaseSig: admin.sign(words, 'commonty-release') })))[1]);
  const date = new Date(now() * 1000).toISOString().slice(0, 10);
  const fleetObject = s.env.FLEET.get('fleet');
  await fleetObject.fetch('https://object/usage', { method: 'POST', body: JSON.stringify({ date, over: [['workerRequests', 0.977]], totals: { workerRequests: 97700 } }) });
  const held = await ask(w(5));
  assert.equal(held.go, false);
  assert.match(held.why, /being burned/);
  assert.equal(held.after % 86400, 0);
  assert.equal((await ask(w(6, true))).go, true);
  later(86400);
  assert.equal((await ask(w(5))).go, true);
});

test('on a day past half a box goes where the rest of the day has room for its update, one a reading', async () => {
  const [s, keys] = await fleet('a', 'b');
  const w = JSON.stringify({ counter: 5, rev: 'r', created: 1, boxes: {}, order: ['a', 'b'] });
  const ask = async (box) => JSON.parse((await s.post('/api/rollout', question(box, keys[box], { release: w, releaseSig: admin.sign(w, 'commonty-release') })))[1]);
  const { FREE } = await import('./worker.js');
  // ten to midnight UTC less two hours: nine tenths of the day gone
  later(86400 - (now() % 86400) + 0.9 * 86400);
  const read = async (share, over = [['objectRequests', share]], totals = {}) => {
    const all = { ...Object.fromEntries(Object.keys(FREE).map((k) => [k, 0])), objectRequests: share * FREE.objectRequests, ...totals };
    const body = { date: new Date(now() * 1000).toISOString().slice(0, 10), over, totals: all };
    assert.equal((await s.env.FLEET.get('fleet').fetch('https://object/usage', { method: 'POST', body: JSON.stringify(body) })).status, 200);
  };
  // 58% used, 64% by midnight: past quiet mode
  await read(0.58);
  const held = await ask('a');
  assert.equal(held.go, false);
  assert.match(held.why, /being burned \(Durable Object requests.*waits for tomorrow/);
  assert.equal(held.after % 86400, 0);
  // any one limit without room holds it, one that was not read too
  await read(0.51, undefined, { rowsWritten: 0.69 * FREE.rowsWritten });
  assert.match((await ask('a')).why, /SQLite rows written/);
  await read(0.51, undefined, { kvWrites: null });
  assert.match((await ask('a')).why, /cannot be read/);
  // 51% used, 57% by midnight: room for a box
  await read(0.51);
  assert.equal((await ask('a')).go, true);
  // the next waits until a reading shows what that one took
  later(60);
  const next = await ask('b');
  assert.equal(next.go, false);
  assert.match(next.why, /next box waits/);
  assert.ok(next.after - now() <= 30 * 60);
  // the first box's update burned the day: the rollout stops there
  later(15 * 60);
  await read(0.9);
  assert.match((await ask('b')).why, /waits for tomorrow/);
});

test('a day past half whose use is no longer read holds every box back, and one with room again none', async () => {
  const [s, keys] = await fleet('a');
  const w = JSON.stringify({ counter: 5, rev: 'r', created: 1, boxes: {}, order: ['a'] });
  const ask = async () => JSON.parse((await s.post('/api/rollout', question('a', keys.a, { release: w, releaseSig: admin.sign(w, 'commonty-release') })))[1]);
  const { roomToday, FREE } = await import('./worker.js');
  later(86400 - (now() % 86400) + 0.5 * 86400);
  const none = Object.fromEntries(Object.keys(FREE).map((k) => [k, 0]));
  const read = async (over, used) => s.env.FLEET.get('fleet').fetch('https://object/usage', { method: 'POST',
    body: JSON.stringify({ date: new Date(now() * 1000).toISOString().slice(0, 10), over, totals: { ...none, ...used } }) });
  await read([['workerRequests:pace', 0.5, 1]], { workerRequests: 50_000 });
  assert.equal((await ask()).go, false);
  later(41 * 60);
  assert.match((await ask()).why, /cannot be read/);
  // read again, and nothing past its limit any more
  await read([], { workerRequests: 25_000 });
  assert.equal((await ask()).go, true);
  // no reading, one of yesterday, one from ahead, one at midnight itself
  const at = 1_800_000_000 - (1_800_000_000 % 86400) + 43200;
  const day = { date: new Date(at * 1000).toISOString().slice(0, 10), at, totals: none };
  assert.equal(roomToday(day, 0, at), null);
  for (const bad of [undefined, null, { ...day, date: '2020-01-01' }, { ...day, at: at + 60 }, { ...day, totals: undefined }, { ...day, at: at - 43200 }]) {
    assert.match(roomToday(bad, 0, at).why, /waits for tomorrow/);
  }
  assert.match(roomToday({ ...day, at: at - 43200 }, 0, at - 43200).why, /waits for tomorrow/);
});

const mains = { name: 'power', ok: true, detail: '' };
const battery = (n = 80) => ({ name: 'power', ok: false, detail: `running on battery, ${n}%` });

test('two minutes on battery is mailed to the box\'s owner once, and once when the mains is back', async () => {
  const [s, key] = await one(true);
  await s.report('home', key, [...well, mains]);
  // a cord bumped for a moment says nothing
  later(60);
  await s.report('home', key, [...well, battery()]);
  later(60);
  await s.report('home', key, [...well, mains]);
  later(5 * 60);
  await s.ring('home');
  assert.deepEqual(s.mail, []);
  // no report has to come for it: the box may be off by then
  await s.report('home', key, [...well, battery(90)]);
  later(2 * 60);
  await s.ring('home');
  assert.equal(s.mail.length, 1);
  assert.match(s.mail[0].subject, /home needs a look/);
  assert.match(s.mail[0].text, /wrong: power: running on battery, 90%/);
  assert.equal(s.mail[0].to, 'me@example.org');
  for (let i = 0; i < 4; i += 1) {
    later(9 * 60);
    await s.report('home', key, [...well, battery(80 - i)]);
    await s.ring('home');
  }
  later(25 * 60 * 60);
  await s.report('home', key, [...well, battery(5)]);
  assert.equal(s.mail.filter((m) => /power/.test(m.text) && !/reporting/.test(m.text)).length, 1, 'said once');
  const had = s.mail.length;
  await s.report('home', key, [...well, mains]);
  later(2 * 60);
  await s.ring('home');
  assert.equal(s.mail.length, had + 1);
  assert.match(s.mail.at(-1).text, /well again: power/);
});

test('a silent box says since when, what its battery had, and when it is back', async () => {
  const [s, key] = await one(true);
  await s.report('home', key, [...well, mains]);
  later(60);
  await s.report('home', key, [...well, battery(40)]);
  later(3 * 60);
  await s.report('home', key, [...well, battery(31)]);
  const since = new Date(now() * 1000).toISOString().slice(0, 16).replace('T', ' ');
  later(21 * 60);
  await s.ring('home');
  const silent = s.mail.at(-1);
  assert.match(silent.subject, /home is silent/);
  assert.ok(silent.text.includes(`since ${since} UTC`), silent.text);
  assert.match(silent.text, /It was last on battery, 31%\./);
  later(60);
  await s.report('home', key, [...well, mains]);
  assert.ok(s.mail.at(-1).text.includes(`reporting again, after nothing since ${since} UTC`), s.mail.at(-1).text);
});

test('a box on battery pauses no rollout', async () => {
  const s = service(false, fleetEnv);
  const key = boxKey();
  assert.equal((await s.publish({ a: { key: key.public, owner: 'admin' } }))[0], 200);
  await s.report('a', key, [release(4)]);
  assert.equal((await s.post('/api/rollout', question('a', key, signedRelease(5, ['a']))))[0], 200);
  await s.report('a', key, [mains, release(5)]);
  await s.report('a', key, [battery(), release(5)]);
  assert.equal(s.mail.filter((m) => /rollout/.test(m.subject)).length, 0);
});

test('silence and power go to the box\'s own owner and to nobody else', async () => {
  const s = service(false, { OWNERS: '{"admin":"me@example.org","ann":"ann@example.org"}' });
  const key = boxKey();
  assert.equal((await s.publish({ anns: { key: key.public, owner: 'ann' } }))[0], 200);
  await s.report('anns', key, [...well, battery(60)]);
  later(2 * 60);
  await s.ring('anns');
  later(21 * 60);
  await s.ring('anns');
  await s.report('anns', key, [...well, mains]);
  assert.ok(s.mail.length >= 3);
  assert.deepEqual([...new Set(s.mail.map((m) => m.to))], ['ann@example.org']);
});

test('a first-wave box left on battery a day is gone on without, and the admin told', async () => {
  const [s, k] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, mains, release(4)]);
  const first = await s.asks('b', 5, ['a']);
  assert.equal(first.go, false);
  // the cord comes out two hours into the wave's day
  later(2 * 60 * 60);
  await s.report('a', k.a, [...well, battery(), release(4)]);
  later(23 * 60 * 60);
  await s.report('a', k.a, [...well, battery(50), release(4)]);
  const waiting = await s.asks('b', 5, ['a']);
  assert.equal(waiting.go, false);
  assert.match(waiting.why, /a \(on battery\)/);
  const told = () => s.mail.filter((m) => /goes on without a/.test(m.subject));
  assert.equal(told().length, 0);
  later(2 * 60 * 60);
  await s.report('a', k.a, [...well, battery(40), release(4)]);
  assert.equal((await s.asks('b', 5, ['a'])).go, true);
  assert.equal(told().length, 1);
  assert.match(told()[0].text, /No box has yet been healthy on 0\.5/);
  assert.equal((await s.asks('b', 5, ['a'])).go, true);
  assert.equal(told().length, 1, 'once');
});

test('a box that took the release and then lost its mains is still weighed', async () => {
  const [s, k] = await fleet('a', 'b');
  await s.report('a', k.a, [...well, mains, release(5)]);
  await s.report('a', k.a, [...well, battery(), release(5, { booted: false })]);
  await s.asks('b', 5, ['a']);
  later(30 * 60 * 60);
  await s.report('a', k.a, [...well, battery(), release(5, { booted: false })]);
  assert.equal((await s.asks('b', 5, ['a'])).go, false, 'not healthy on it yet: it holds as any box does');
});
