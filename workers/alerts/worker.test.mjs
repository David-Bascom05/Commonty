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

function service() {
  const { env, mail } = local(
    { ADMIN_KEYS: admin.public, FROM: 'alerts@example.org', OWNERS: '{"admin":"me@example.org"}' },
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
    order: (action) => signed('/api/admin', { action }),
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

async function one() {
  const s = service();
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

test('the weekly mail says how every box is', async () => {
  const [s, key] = await one();
  await s.report('home', key, well);
  await s.env.FLEET.get('fleet').ring();
  assert.match(s.mail.at(-1).subject, /weekly: all is well/);
  assert.match(s.mail.at(-1).text, /home: well/);
  await s.report('home', key, sick);
  assert.equal((await s.order('weekly'))[0], 200);
  assert.match(s.mail.at(-1).subject, /1 to look at/);
  // the same signed order, recorded and sent again, mails nothing
  const sent = s.mail.length;
  assert.equal((await s.again())[0], 409);
  assert.equal(s.mail.length, sent);
  const [status, body] = await s.order('status');
  assert.equal(status, 200);
  assert.deepEqual(JSON.parse(body)[0].open, { disks: 'a pool is not healthy' });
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
