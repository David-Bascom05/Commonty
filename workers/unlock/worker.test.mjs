import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import worker, { signedByAdmin } from './worker.js';

const dir = mkdtempSync(join(tmpdir(), 'unlock-'));

// an admin's SSH key, signing as `commonty` does
function sshKey(type, name) {
  const file = join(dir, name);
  execFileSync('ssh-keygen', ['-q', '-t', type, ...(type === 'ecdsa' ? ['-b', '256'] : []), '-N', '', '-f', file]);
  return {
    public: readFileSync(`${file}.pub`, 'utf8').trim(),
    sign(message, namespace = 'commonty-unlock') {
      const path = join(dir, randomBytes(6).toString('hex'));
      writeFileSync(path, message);
      execFileSync('ssh-keygen', ['-q', '-Y', 'sign', '-n', namespace, '-f', file, path]);
      return readFileSync(`${path}.sig`, 'utf8');
    },
  };
}

const admin = sshKey('ed25519', 'admin');
const spare = sshKey('ecdsa', 'spare');
const stranger = sshKey('ed25519', 'stranger');
const ADMIN_KEYS = `${admin.public}\n${spare.public}\n`;

// a box's key, as its TPM would use it
function boxKey(encoding = 'der') {
  const pair = generateKeyPairSync('ec', { namedCurve: 'P-256' });
  return {
    public: pair.publicKey.export({ type: 'spki', format: 'der' }).toString('base64'),
    // as the box makes it from its TPM's half (os/base/disks/unlock/lib.sh, place_of)
    place: randomBytes(32).toString('hex'),
    sign: (message) => sign('sha256', Buffer.from(message), { key: pair.privateKey, dsaEncoding: encoding }).toString('base64url'),
  };
}

function service() {
  const kept = new Map();
  const counts = { writes: 0 };
  const env = {
    ADMIN_KEYS,
    STATE: {
      get: async (k) => (kept.has(k) ? kept.get(k) : null),
      put: async (k, v) => void ((counts.writes += 1), kept.set(k, v)),
      delete: async (k) => void ((counts.writes += 1), kept.delete(k)),
      // one key a page, so a sweep must follow the cursor
      list: async ({ prefix = '', cursor } = {}) => {
        const names = [...kept.keys()].filter((k) => k.startsWith(prefix)).sort();
        const from = cursor ? Number(cursor) : 0;
        const done = from + 1 >= names.length;
        return { keys: names.slice(from, from + 1).map((name) => ({ name })), list_complete: done, cursor: done ? undefined : String(from + 1) };
      },
    },
  };
  // every request this service was sent, for the canary
  const sent = [];
  let clock = Math.floor(Date.now() / 1000) - 100;
  const post = async (path, body, ip = '198.51.100.1', asn = 64500, country = 'US') => {
    sent.push({ ip, asn });
    const request = new Request(`https://unlock${path}`, {
      method: 'POST', body: JSON.stringify(body), headers: { 'cf-connecting-ip': ip },
    });
    // as Cloudflare adds it
    Object.defineProperty(request, 'cf', { value: { asn, country } });
    const answer = await worker.fetch(request, env);
    return [answer.status, await answer.text()];
  };
  const tick = () => (clock += 1);
  return {
    counts,
    kept,
    sent,
    post,
    publish(boxes, key = admin, at = tick()) {
      const message = JSON.stringify({ at, boxes });
      return post('/api/boxes', { message, signature: key.sign(message) });
    },
    order(action, box, key = admin, at = tick()) {
      const message = JSON.stringify({ action, box, at });
      return post('/api/admin', { message, signature: key.sign(message) });
    },
    ask(name, key, { mac = 'aa:bb:cc:dd:ee:ff', ip, asn, share, path = 'unlock', at = tick(), place = key.place } = {}) {
      const words = { unlock: 'unlock', checkin: 'unlock checkin', share: 'unlock share' }[path];
      const message = `commonty ${words} v1\0${name}\0${at}\0${path === 'share' ? share : mac}`;
      const body = { box: name, at, sig: key.sign(message), ...(path === 'share' ? { share } : { mac }), ...(place ? { place } : {}) };
      return post(path === 'unlock' ? '/api/unlock' : `/api/unlock/${path}`, body, ip, asn);
    },
  };
}

const HALF = 'a1'.repeat(32);
const elsewhere = { ip: '203.0.113.9', mac: '00:11:22:33:44:55' };

async function enrolled(key = boxKey()) {
  const s = service();
  assert.equal((await s.publish({ one: key.public }))[0], 200);
  assert.equal((await s.ask('one', key))[0], 404);
  assert.equal((await s.ask('one', key, { path: 'share', share: HALF }))[0], 200);
  return [s, key];
}

test('only an admin key signs, for this service, and nothing altered', async () => {
  for (const key of [admin, spare]) {
    assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', key.sign('message')), true);
  }
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', stranger.sign('message')), false);
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', admin.sign('message', 'commonty-release')), false);
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'another', admin.sign('message')), false);
  assert.equal(await signedByAdmin('', 'message', admin.sign('message')), false);
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', 'nonsense'), false);
});

test('a bare signature, made for no purpose, is refused', async () => {
  const pair = generateKeyPairSync('ed25519');
  const string = (b) => {
    const length = Buffer.alloc(4);
    length.writeUInt32BE(b.length);
    return Buffer.concat([length, Buffer.from(b)]);
  };
  const raw = pair.publicKey.export({ type: 'spki', format: 'der' }).subarray(-32);
  const line = `ssh-ed25519 ${Buffer.concat([string('ssh-ed25519'), string(raw)]).toString('base64')}`;
  const signature = sign(null, Buffer.from('message'), pair.privateKey);
  const bare = Buffer.concat([string('ssh-ed25519'), string(signature)]).toString('base64');
  const armored = `-----BEGIN SSH SIGNATURE-----\n${bare}\n-----END SSH SIGNATURE-----\n`;
  assert.equal(await signedByAdmin(line, 'message', armored), false);
});

const body = (armored) => Buffer.from(armored.replace(/-----[^-]+-----|\s/g, ''), 'base64');
const armor = (data) => `-----BEGIN SSH SIGNATURE-----\n${data.toString('base64')}\n-----END SSH SIGNATURE-----\n`;

test('a signature cut short, added to or changed anywhere is refused', async () => {
  for (const key of [admin, spare]) {
    const good = body(key.sign('message'));
    assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(good)), true);
    for (let length = 1; length < good.length; length += 1) {
      assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(good.subarray(0, length))), false, `cut to ${length}`);
    }
    assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(Buffer.concat([good, Buffer.from([0])]))), false);
    for (let at = 0; at < good.length; at += 1) {
      for (const flip of [0x01, 0x80]) {
        const changed = Buffer.from(good);
        changed[at] ^= flip;
        assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(changed)), false, `byte ${at} ^ ${flip}`);
      }
    }
    const whole = armor(good);
    for (const around of [`x${whole}`, `${whole}x`, whole.replace('\n', ''), '']) {
      assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', around), false);
    }
  }
});

test('an integer written with a needless zero is refused', async () => {
  const good = body(spare.sign('message'));
  // after the magic and version: the key, namespace, reserved and hash, then
  // the signature, whose last string holds r and s
  let outer = 10;
  for (let field = 0; field < 4; field += 1) outer += 4 + good.readUInt32BE(outer);
  const type = outer + 4;
  const value = type + 4 + good.readUInt32BE(type);
  const r = value + 4;
  const padded = Buffer.concat([good.subarray(0, r + 4), Buffer.from([0]), good.subarray(r + 4)]);
  for (const offset of [outer, value, r]) padded.writeUInt32BE(good.readUInt32BE(offset) + 1, offset);
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(padded)), false);
});

test('a key of ours must be the one that signed', async () => {
  assert.equal(await signedByAdmin(spare.public, 'message', admin.sign('message')), false);
  // a stranger's signature naming our key: the name alone is nothing
  const ours = body(admin.sign('message'));
  const named = Buffer.from(body(stranger.sign('message')));
  ours.copy(named, 10, 10, 14 + ours.readUInt32BE(10));
  assert.equal(await signedByAdmin(ADMIN_KEYS, 'message', armor(named)), false);
});

test('the list of boxes is the admin’s, and never goes back', async () => {
  const s = service();
  const key = boxKey();
  assert.equal((await s.ask('one', key))[0], 403);
  assert.equal((await s.publish({ one: key.public }, stranger))[0], 403);
  const old = Math.floor(Date.now() / 1000) - 300;
  assert.equal((await s.publish({ one: key.public }))[0], 200);
  assert.equal((await s.publish({}, admin, old))[0], 409);
  assert.equal((await s.publish({}, admin, old - 3600))[0], 403);
  assert.equal((await s.publish({ 'No Such': key.public }))[0], 400);
  assert.equal((await s.ask('constructor', key))[0], 403);
});

test('a half goes to its own box, at home, and is given once', async () => {
  for (const encoding of ['der', 'ieee-p1363']) {
    const [s, key] = await enrolled(boxKey(encoding));
    assert.deepEqual(await s.ask('one', key), [200, HALF]);
    assert.equal((await s.ask('one', boxKey()))[0], 403);
    assert.equal((await s.ask('one', key, { path: 'share', share: 'b2'.repeat(32) }))[0], 409);
    // the same router is home though the address moved, and the other way round
    assert.equal((await s.ask('one', key, { ip: elsewhere.ip }))[0], 200);
    assert.equal((await s.ask('one', key, { ip: elsewhere.ip, mac: elsewhere.mac }))[0], 200);
  }
});

test('the router counts only behind the same provider', async () => {
  const [s, key] = await enrolled();
  assert.equal((await s.ask('one', key))[0], 200);
  // a thief who gave their own router the house's address
  assert.equal((await s.ask('one', key, { ip: '203.0.113.9', asn: 64501 }))[0], 202);
  assert.equal((await s.ask('one', key, { ip: '203.0.113.9', asn: null }))[0], 202);
  // the house, after its provider changed its address
  assert.deepEqual(await s.ask('one', key, { ip: '198.51.100.77' }), [200, HALF]);
  // the address alone is still home, whatever the router
  assert.equal((await s.ask('one', key, { ip: '198.51.100.77', mac: '00:11:22:33:44:55' }))[0], 200);
});

test('an old or recorded request gets nothing', async () => {
  const [s, key] = await enrolled();
  const at = Math.floor(Date.now() / 1000);
  assert.equal((await s.ask('one', key, { at }))[0], 200);
  // the very same request again, as someone who recorded it would send it
  assert.equal((await s.ask('one', key, { at }))[0], 403);
  assert.equal((await s.ask('one', key, { at: at - 5 }))[0], 403);
  assert.equal((await s.ask('one', key, { at: at - 3600 }))[0], 403);
});

test('a request recorded while waiting is no use after the approval', async () => {
  const [s, key] = await enrolled();
  const at = Math.floor(Date.now() / 1000) - 20;
  assert.equal((await s.ask('one', key, { ...elsewhere, at }))[0], 202);
  assert.equal((await s.order('approve', 'one'))[0], 200);
  assert.equal((await s.ask('one', key, { ...elsewhere, at }))[0], 202);
  assert.deepEqual(await s.ask('one', key, { ...elsewhere, at: at + 5 }), [200, HALF]);
});

test('a box left waiting does not use up the day\u2019s writes', async () => {
  const [s, key] = await enrolled();
  await s.ask('one', key, elsewhere);
  const before = s.counts.writes;
  for (let i = 0; i < 50; i += 1) assert.equal((await s.ask('one', key, elsewhere))[0], 202);
  assert.equal(s.counts.writes, before);
});

test('somewhere new waits for an approval, which serves once, there', async () => {
  const [s, key] = await enrolled();
  assert.equal((await s.order('approve', 'one'))[0], 409);
  assert.equal((await s.ask('one', key, elsewhere))[0], 202);
  assert.equal((await s.order('approve', 'one', stranger))[0], 403);
  const [, status] = await s.order('status');
  assert.deepEqual(
    { ...JSON.parse(status)[0].waiting, at: 0 },
    { at: 0, address: 'new', router: 'new', provider: 'home', country: 'US' },
  );
  assert.equal((await s.order('approve', 'one'))[0], 200);
  // not from a third place
  assert.equal((await s.ask('one', key, { ip: '192.0.2.7', mac: '66:77:88:99:aa:bb' }))[0], 202);
  assert.deepEqual(await s.ask('one', key, elsewhere), [200, HALF]);
  // which is home now
  assert.equal((await s.ask('one', key, elsewhere))[0], 200);
});

test('a stolen box is refused until it is found, and old orders do not replay', async () => {
  const [s, key] = await enrolled();
  // older than any the service's own clock below will sign with
  const at = Math.floor(Date.now() / 1000) - 300;
  assert.equal((await s.order('found', 'one', admin, at))[0], 200);
  assert.equal((await s.order('stolen', 'one', spare))[0], 200);
  assert.equal((await s.ask('one', key))[0], 403);
  assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 403);
  assert.equal((await s.order('found', 'one', admin, at))[0], 409);
  assert.equal((await s.ask('one', key))[0], 403);
  assert.equal((await s.order('found', 'one'))[0], 200);
  assert.equal((await s.ask('one', key))[0], 200);
});

test('a box with a new key starts again', async () => {
  const [s] = await enrolled();
  const replaced = boxKey();
  assert.equal((await s.publish({ one: replaced.public }))[0], 200);
  assert.equal((await s.ask('one', replaced))[0], 404);
});

test('a check-in says whether the box could unlock if it restarted', async () => {
  const s = service();
  const key = boxKey();
  assert.equal((await s.publish({ one: key.public }))[0], 200);
  // no half kept for it: a restart would not unlock
  assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 404);
  assert.equal((await s.ask('one', key, { path: 'share', share: HALF }))[0], 200);
  assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 200);
  // its key replaced on the list: what was kept is gone, and it is said
  assert.equal((await s.publish({ one: boxKey().public }))[0], 200);
  assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 403);
});

test('checking in from the same place writes nothing', async () => {
  const [s, key] = await enrolled();
  await s.ask('one', key, { path: 'checkin' });
  const before = s.counts.writes;
  for (let i = 0; i < 20; i += 1) assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 200);
  assert.equal(s.counts.writes, before);
  await s.ask('one', key, { path: 'checkin', ...elsewhere });
  assert.equal(s.counts.writes, before + 1);
});

test('anything else is turned away', async () => {
  const s = service();
  assert.equal((await s.post('/api/nothing', {}))[0], 404);
  assert.equal((await s.post('/api/unlock', 'not an object'))[0], 403);
  assert.equal((await s.post('/api/admin', { message: '{}' }))[0], 403);
});

test('a request without the box\u2019s place is refused, and another place is not home', async () => {
  const [s, key] = await enrolled();
  assert.equal((await s.ask('one', key, { place: '' }))[0], 400);
  assert.equal((await s.ask('one', key, { place: 'zz'.repeat(32) }))[0], 400);
  // the same address under another key is no home: the tags are the box's own
  assert.equal((await s.ask('one', key, { place: 'c3'.repeat(32) }))[0], 202);
  assert.deepEqual(await s.ask('one', key), [200, HALF]);
});

// Every spelling of an address someone could search the rows for
function spellings(ip) {
  const out = new Set([ip]);
  if (ip.includes('.')) {
    const p = ip.split('.').map(Number);
    out.add(p.slice(0, 3).join('.') + '.');
    out.add(p.map((x) => x.toString(16).padStart(2, '0')).join(''));
    out.add(String(((p[0] << 24) >>> 0) + (p[1] << 16) + (p[2] << 8) + p[3]));
  } else {
    const [head, tail = ''] = ip.split('::');
    const groups = (h) => (h ? h.split(':') : []);
    const fill = 8 - groups(head).length - groups(tail).length;
    const all = [...groups(head), ...Array(fill).fill('0'), ...groups(tail)].map((g) => g.padStart(4, '0'));
    out.add(all.join(':'));
    out.add(all.join(''));
    out.add(all.slice(0, 4).join(':'));
  }
  return [...out].map((x) => x.toLowerCase());
}

test('no address, router or provider is ever kept, whatever is asked', async () => {
  const canaries = ['81.2.69.142', '2a02:1234:5678:9abc::77', '203.0.113.9'];
  const routers = ['de:ad:be:ef:00:01', '00:11:22:33:44:55'];
  const [s, key] = await enrolled();
  for (const ip of canaries) {
    for (const mac of routers) {
      await s.ask('one', key, { ip, mac, asn: 64999 });
      await s.ask('one', key, { ip, mac, asn: 64999, path: 'checkin' });
    }
  }
  await s.ask('one', key, { ip: canaries[0], mac: routers[0], asn: 65001 });
  await s.order('approve', 'one');
  await s.ask('one', key, { ip: canaries[0], mac: routers[0], asn: 65001 });
  await s.ask('one', key, { ip: canaries[1], mac: routers[1], asn: 65002 });
  await s.order('status');
  const rows = JSON.stringify([...s.kept]).toLowerCase();
  for (const ip of [...canaries, ...s.sent.map((x) => x.ip)]) {
    for (const spelled of spellings(ip)) assert.ok(!rows.includes(spelled), `${spelled} kept`);
  }
  for (const mac of routers) {
    assert.ok(!rows.includes(mac), `${mac} kept`);
    assert.ok(!rows.includes(mac.replace(/:/g, '')), `${mac} kept`);
  }
  for (const asn of ['64999', '65001', '65002', '64500']) assert.ok(!rows.includes(asn), `provider ${asn} kept`);
  // nor the key the tags are made under
  assert.ok(!rows.includes(key.place));
});

test('the admin\u2019s order forgets every row from before places, and home comes back', async () => {
  const [s, key] = await enrolled();
  s.kept.set('home:one', JSON.stringify({ ip: '81.2.69.142', mac: 'aa:bb:cc:dd:ee:ff', asn: 64500, at: 1 }));
  s.kept.set('pending:one', JSON.stringify({ ip: '81.2.69.143', mac: '', asn: 64500, at: 2 }));
  s.kept.set('approved:two', JSON.stringify({ ip: '81.2.69.144', mac: '', asn: 64500, asked: 2, until: 3 }));
  // a row from before counts as nothing
  const [, status] = await s.order('status');
  assert.equal(JSON.parse(status)[0].lastHome, null);
  assert.equal((await s.order('forget-addresses', undefined, stranger))[0], 403);
  assert.deepEqual(await s.order('forget-addresses'), [200, '3 rows from before places deleted']);
  // an older order again is not carried out twice
  assert.equal((await s.order('forget-addresses', undefined, admin, Math.floor(Date.now() / 1000) - 400))[0], 409);
  assert.ok(![...s.kept.keys()].some((k) => /^(home|pending|approved):/.test(k)));
  // a running box checks in and is home again
  assert.equal((await s.ask('one', key, { path: 'checkin' }))[0], 200);
  assert.deepEqual(await s.ask('one', key), [200, HALF]);
  assert.ok(!JSON.stringify([...s.kept]).includes('81.2.69.'));
});
