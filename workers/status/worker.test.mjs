import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { generateKeyPairSync, randomBytes, sign } from 'node:crypto';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { ADMINS_CONTEXT, admins, askMessage } from './admin.js';
import { accept, answerStatus, Book, broadcaster, observed } from './beat.js';
import { current, DAY, empty, publicView, SOURCES, tick } from './core.js';
import { local } from './local.mjs';
import { COMMONTY, PARTS, ROWS } from './rows.js';
import { BEAT_SECS, GRACE_SECS, ORDER, SERVICES } from './types.js';
import * as page from '../../app/web/status/words.js';
import { sentences } from '../../app/web/status/words.js';
import worker, { ASK, forget } from './worker.js';

// time the test moves by hand; a whole day's start, so days are easy to read
let clock = 20000 * DAY * 1000 + 3600_000;
Date.now = () => clock;
const later = (s) => { clock += s * 1000; };
const now = () => Math.floor(clock / 1000);

// ---- the collector's rules

const beat = (service, errors = [], seq = now() * 1000) => ({ service, at: now(), seq, errors });
// every source saying all is well, `change` altering what one says
function allWell(change = (x) => x) {
  const answers = {};
  for (const [service, sources] of Object.entries(SOURCES)) {
    for (const source of sources.filter((s) => s !== 'self')) (answers[source] ??= { beats: [] }).beats.push(beat(service));
  }
  return change(answers);
}
const without = (source) => allWell((a) => { delete a[source]; return a; });
const fail = (op) => ({ error: { kind: 'failing', of: op }, since: now() });

function world() {
  const state = empty();
  const kept = { incidents: [], errors: [], notices: [] };
  const run = (answers = allWell()) => tick(state, answers, kept, now());
  const beats = (seconds, answers = () => allWell()) => {
    for (let t = 0; t < seconds; t += BEAT_SECS) { later(BEAT_SECS); run(answers()); }
  };
  const stateOf = (name) => current(state, name, now(), kept.incidents.filter((i) => i.manual));
  const day = (name) => state.days[name]?.[Math.floor(now() / DAY)] ?? [0, 0, 0, 0];
  run();
  return { state, kept, run, beats, stateOf, day };
}

test('the services list: each has a broadcaster, an asker, operations and words', () => {
  assert.deepEqual(Object.keys(SOURCES).sort(), [...ORDER].sort(), 'a service with no broadcaster');
  assert.deepEqual(Object.keys(SERVICES).sort(), [...ORDER].sort());
  for (const name of ORDER) {
    assert.ok(SOURCES[name].length, `${name}: nobody broadcasts it`);
    for (const source of SOURCES[name]) assert.ok(source === 'self' || ASK[source], `${source}: never asked`);
    assert.ok(Object.keys(SERVICES[name].ops).length, `${name}: no operations`);
    for (const op of Object.keys(SERVICES[name].ops)) assert.match(sentences(name, 'down', [op])[0], /\w/);
  }
  assert.deepEqual(sentences('files', 'down', ['upload']), ['Uploads are failing']);
  assert.deepEqual(sentences('mail', 'slow', ['send']), ['Sending mail is slow']);
  assert.deepEqual(sentences('files', 'down', []), ['Not answering']);
});

test('a stopped beat turns the row down once the grace passes, dated from the last good beat', () => {
  const w = world();
  w.beats(600);
  const last = now();
  const working = w.day('mail')[0];
  later(BEAT_SECS);
  w.run(without('mail'));
  assert.equal(w.stateOf('mail').state, 'working', 'one interval: within the grace');
  later(GRACE_SECS);
  assert.equal(w.stateOf('mail').state, 'working', 'interval and grace: the last moment of the grace');
  later(1);
  assert.equal(w.stateOf('mail').state, 'down');
  assert.equal(w.stateOf('mail').since, last);
  w.run(without('mail'));
  assert.deepEqual(w.day('mail').slice(0, 3), [working, 0, now() - last], 'the whole silence counts, from the last good beat');
  assert.equal(w.kept.incidents[0].start, last);
  assert.equal(w.kept.incidents[0].service, 'mail');
  assert.equal(w.stateOf('sign-in').state, 'working', 'only the silent one');
  // it speaks again: the silence stays counted, the incident ends
  later(BEAT_SECS);
  w.run();
  assert.equal(w.stateOf('mail').state, 'working');
  assert.equal(w.day('mail')[2], now() - last);
  assert.equal(w.kept.incidents[0].end, now());
});

test('silence of one of two broadcasters is silence', () => {
  const w = world();
  for (let i = 0; i < 3; i += 1) { later(BEAT_SECS); w.run(without('boxes')); }
  assert.equal(w.stateOf('files').state, 'down');
  assert.equal(w.stateOf('mail').state, 'working');
});

test('a replayed or old beat does not keep a service up', () => {
  const w = world();
  w.beats(240);
  const replay = allWell();
  const before = now();
  later(BEAT_SECS);
  w.run(replay);
  later(BEAT_SECS);
  w.run(replay);
  assert.equal(w.state.services.mail.from.mail.heard, before, 'said again is not heard again');
  assert.equal(w.stateOf('mail').state, 'down');
  // an older beat, sequence higher or not, is none either
  const old = allWell((a) => { a.mail.beats = [{ ...beat('mail'), at: now() - 1000, seq: now() * 1000 + 5 }]; return a; });
  w.run(old);
  assert.equal(w.stateOf('mail').state, 'down');
});

test('an unknown value, another field or free text is refused and counts as silence', () => {
  const good = beat('files', [{ error: { kind: 'own', of: 'storage-full' }, since: 5 }]);
  assert.ok(accept('files', good));
  for (const bad of [
    { ...good, state: 'working' },
    { ...good, service: 'toaster' },
    { ...good, errors: [{ error: { kind: 'own', of: 'on-fire' }, since: 5 }] },
    { ...good, errors: [{ error: { kind: 'sad' }, since: 5 }] },
    { ...good, errors: [{ error: { kind: 'failing', of: 'teleport' }, since: 5 }] },
    { ...good, errors: [{ error: { kind: 'own', of: 'constructor' }, since: 5 }] },
    { ...good, errors: [{ error: { kind: 'unknown' }, since: 5, text: 'box7 is full' }] },
  ]) assert.equal(accept('files', bad), null, JSON.stringify(bad));
  const w = world();
  for (let i = 0; i < 3; i += 1) {
    later(BEAT_SECS);
    w.run(allWell((a) => { a.mail.beats = [{ ...beat('mail'), errors: [{ error: { kind: 'own', of: 'new-thing' }, since: 1 }] }]; return a; }));
  }
  assert.equal(w.stateOf('mail').state, 'down', 'never shown as working');
});

test('an error shows at once, counts, and opens an incident; its history is kept', () => {
  const w = world();
  w.beats(240);
  const errors = () => allWell((a) => { a.mail.beats = [beat('mail', [fail('send')])]; return a; });
  later(BEAT_SECS);
  w.run(errors());
  assert.deepEqual([w.stateOf('mail').state, w.stateOf('mail').affected], ['down', ['send']]);
  w.beats(600, errors);
  assert.equal(w.day('mail')[2], 600);
  assert.equal(w.kept.incidents.length, 1);
  assert.deepEqual(w.kept.errors.map((e) => [e.service, e.error.kind, e.to]), [['mail', 'failing', null]]);
  later(BEAT_SECS);
  w.run();
  assert.equal(w.kept.errors[0].to, now());
  assert.equal(w.kept.incidents[0].end, now());
  // trouble again within half an hour is the same incident; later is another
  w.beats(600);
  later(BEAT_SECS);
  w.run(errors());
  assert.equal(w.kept.incidents.length, 1);
  assert.equal(w.kept.incidents[0].end, null);
  later(BEAT_SECS); w.run();
  w.beats(3600);
  later(BEAT_SECS);
  w.run(errors());
  assert.equal(w.kept.incidents.length, 2);
});

test('an unknown error is slow and is reported as new once', () => {
  const w = world();
  const odd = () => allWell((a) => { a.mail.beats = [beat('mail', [{ error: { kind: 'unknown' }, since: now() }])]; return a; });
  later(BEAT_SECS);
  assert.equal(w.run(odd()).length, 1);
  assert.equal(w.stateOf('mail').state, 'slow');
  later(BEAT_SECS);
  assert.equal(w.run(odd()).length, 0);
});

test('when the collector is down, only its own row is down; the others are not heard, never working', () => {
  const w = world();
  w.beats(600);
  const [mailBefore, selfBefore] = [w.day('mail')[0], w.day('status')[0]];
  later(3600);
  w.run();
  assert.equal(w.day('status')[2], 3600, 'the status page was down');
  assert.equal(w.day('status')[0], selfBefore);
  assert.deepEqual(w.day('mail'), [mailBefore, 0, 0, 3600], 'not heard: not working, not down');
  assert.equal(w.stateOf('mail').state, 'working', 'it answers now');
  assert.deepEqual(w.kept.incidents.filter((i) => i.service === 'status').map((i) => [i.start, i.end]), [[now() - 3600, now()]]);
  // while the collector is not ticking, the public answer says no service works
  later(900);
  const view = publicView(w.state, w.kept, now());
  assert.deepEqual(view.services.filter((s) => s.service !== COMMONTY).map((s) => s.state), Array(6).fill(null));
  const [shared] = view.services;
  assert.deepEqual([shared.service, shared.state, shared.parts.map((p) => p.service)], [COMMONTY, 'down', ['status']]);
});

test('days before a service was listened for are blank', () => {
  const w = world();
  w.beats(2 * BEAT_SECS);
  const days = publicView(w.state, w.kept, now()).services[0].days;
  assert.equal(days.length, 90);
  assert.ok(days.slice(0, 89).every((d) => d === null));
  assert.equal(days[89][0], 2 * BEAT_SECS);
});

// ---- the one row for everything shared

const rowOf = (w, id) => publicView(w.state, w.kept, now()).services.find((s) => s.service === id);
const today = (w, id) => w.state.days[id]?.[Math.floor(now() / DAY)] ?? [0, 0, 0, 0];

test('the rows are the apps, and Commonty first with everything shared', () => {
  assert.deepEqual(ROWS, ['commonty', 'files', 'photos', 'movies', 'mail', 'git', 'computers']);
  assert.deepEqual(PARTS, ['sign-in', 'network', 'website', 'notifications', 'status']);
  assert.deepEqual([page.ROWS, page.PARTS], [ROWS, PARTS], 'the pages and the collector agree');
});

test('Commonty takes the worst of its parts, names them, and counts a moment once', () => {
  const w = world();
  w.beats(2 * BEAT_SECS);
  const both = () => allWell((a) => {
    a.users.beats = [beat('sign-in', [fail('sign-in')])];
    a.site.beats = [beat('website', [{ error: { kind: 'slow', of: 'download' }, since: now() }])];
    return a;
  });
  later(BEAT_SECS);
  w.run(both());
  w.beats(5 * BEAT_SECS, both);
  const row = rowOf(w, COMMONTY);
  assert.equal(row.state, 'down');
  assert.deepEqual(row.parts.flatMap((p) => sentences(p.service, p.state, p.affected)), ['Signing in is failing', 'Downloads and updates are slow']);
  assert.deepEqual(today(w, COMMONTY), [3 * BEAT_SECS, 0, 5 * BEAT_SECS, 0], 'two parts in trouble, the time counted once');
  assert.deepEqual(today(w, 'sign-in'), [3 * BEAT_SECS, 0, 5 * BEAT_SECS, 0]);
  assert.deepEqual(today(w, 'website'), [3 * BEAT_SECS, 5 * BEAT_SECS, 0, 0]);
  assert.deepEqual(w.kept.incidents.map((i) => i.service).sort(), ['sign-in', 'website'], 'an incident names the part');
  // nothing is copied to an app whose own state does not say so
  assert.deepEqual([rowOf(w, 'files').state, today(w, 'files')], ['working', [8 * BEAT_SECS, 0, 0, 0]]);
});

test('parts in trouble at different moments both count, and a silent part counts from its last beat', () => {
  const w = world();
  w.beats(2 * BEAT_SECS);
  for (let i = 0; i < 4; i += 1) { later(BEAT_SECS); w.run(without('site')); }
  w.beats(2 * BEAT_SECS);
  assert.deepEqual(today(w, COMMONTY), today(w, 'website'));
  assert.equal(today(w, COMMONTY)[2], 5 * BEAT_SECS);
});

test('the collector being down counts against Commonty; the apps are not heard', () => {
  const w = world();
  w.beats(600);
  later(3600);
  w.run();
  assert.deepEqual(today(w, COMMONTY), [600, 0, 3600, 0]);
  assert.deepEqual(today(w, 'files'), [600, 0, 0, 3600]);
});

// ---- the service's own judging (core/status Book, the same rules)

test('a service says failing only from enough requests, and its own check twice', async () => {
  const book = new Book('files');
  for (let i = 0; i < 19; i += 1) book.note('upload', true, false, now());
  assert.deepEqual(book.beat([], now()).errors, []);
  book.note('upload', true, false, now());
  assert.deepEqual(book.beat([], now()).errors.map((h) => h.error), [{ kind: 'failing', of: 'upload' }]);
  assert.deepEqual(book.beat([], now() + 360).errors, [], 'the window passed');
  let found = [true, false];
  const stuck = { kind: 'own', of: 'database-unreachable' };
  let runs = 0;
  const publish = broadcaster({ mail: new Book('mail') }, async () => (runs += 1, { mail: found.shift() ?? true ? [stuck] : [] }));
  assert.deepEqual((await publish(now())).beats[0].errors, [], 'a blip is not said');
  later(BEAT_SECS);
  assert.equal((await publish(now())).beats[0].errors.length, 1, 'found twice is');
  const asked = runs;
  await publish(now());
  assert.equal(runs, asked, 'the answer is kept a minute: asking again costs nothing');
  const crashed = broadcaster({ mail: new Book('mail') }, async () => { throw new Error('box7 exploded'); });
  const said = await crashed(now());
  assert.deepEqual(said.beats[0].errors.map((h) => h.error), [{ kind: 'unknown' }]);
  assert.ok(!JSON.stringify(said).includes('box7'), 'never the error\'s text');
});

// ---- the Worker: who can write, and what anyone can read

const dir = mkdtempSync(join(tmpdir(), 'status-'));
function sshKey(name) {
  const file = join(dir, name);
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', file]);
  return {
    public: readFileSync(`${file}.pub`, 'utf8').trim(),
    sign(message, namespace = 'commonty-status') {
      writeFileSync(`${file}.msg`, message);
      execFileSync('ssh-keygen', ['-q', '-Y', 'sign', '-n', namespace, '-f', file, `${file}.msg`], { stdio: 'ignore' });
      const sig = readFileSync(`${file}.msg.sig`, 'utf8');
      execFileSync('rm', [`${file}.msg.sig`]);
      return sig;
    },
  };
}
const admin = sshKey('admin');
const stranger = sshKey('stranger');

function ed() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  const raw = Buffer.from(publicKey.export({ format: 'jwk' }).x, 'base64url');
  return { hex: raw.toString('hex'), b64: raw.toString('base64'), sign: (m, enc = 'base64') => sign(null, Buffer.from(m), privateKey).toString(enc) };
}

const FLEET = 'f1'.repeat(32);

function service() {
  forget();
  const probe = ed();
  const names = ed();
  const device = ed();
  const table = () => JSON.stringify({ at: now(), devices: [device.hex] });
  const users = { fetch: async (request) => (new URL(request.url).pathname === '/v1/admins'
    ? ((text) => Response.json({ table: text, signature: names.sign(ADMINS_CONTEXT + text, 'hex') }))(table())
    : Response.json(allWell().users)) };
  const asked = [];
  const silent = new Set();
  const bindings = {};
  for (const [source, [binding]] of Object.entries(ASK)) {
    bindings[binding] = { fetch: async (request) => {
      asked.push(source);
      return silent.has(source) ? new Response('', { status: 500 }) : source === 'users' ? users.fetch(request) : Response.json(allWell()[source]);
    } };
  }
  const mail = [];
  const s = local({
    ...bindings, ADMIN_KEYS: admin.public, PROBES: JSON.stringify({ github: probe.b64 }), USERS_KEY: names.hex, FLEET_ID: FLEET,
    MAIL: { send: async (m) => mail.push(m) }, FROM: 'status@example.org', TO: 'admin@example.org',
  });
  const call = async (path, body, method = body === undefined ? 'GET' : 'POST') => {
    const answer = await worker.fetch(new Request(`https://status${path}`, { method, body: body === undefined ? undefined : JSON.stringify(body) }), s.env);
    return [answer.status, await answer.text()];
  };
  const tick = async () => {
    const jobs = [];
    await worker.scheduled({}, s.env, { waitUntil: (p) => jobs.push(p) });
    await Promise.all(jobs);
    forget();
    s.restart();
  };
  const check = (list, key = probe, at = now(), name = 'github') => {
    const report = JSON.stringify(list);
    return call('/api/check', { probe: name, at, report, sig: key.sign(`commonty status check v1\0${name}\0${at}\0${report}`) });
  };
  let orders = 0;
  const order = (body, key = admin, namespace) => {
    orders += 1;
    const message = JSON.stringify({ at: now() - 100 + orders, ...body });
    return call('/api/words', { message, signature: key.sign(message, namespace) });
  };
  const view = async () => {
    forget();
    s.restart();
    return JSON.parse((await call('/status.json'))[1]);
  };
  // an app's row, or a part of the Commonty row (absent there while it works)
  const of = async (name) => {
    const [shared, ...apps] = (await view()).services;
    if (!PARTS.includes(name)) return apps.find((x) => x.service === name);
    return shared.parts.find((x) => x.service === name) ?? { state: 'working' };
  };
  return { s, call, tick, check, order, view, of, device, mail, silent, asked };
}

test('a tick asks every source over its binding and the answer shows every service working', async () => {
  const t = service();
  await t.tick();
  assert.deepEqual([...new Set(t.asked)].sort(), Object.keys(ASK).sort());
  const { services } = await t.view();
  assert.deepEqual(services.map((s) => s.service), ROWS);
  assert.deepEqual(services.map((s) => s.state), Array(7).fill('working'));
  assert.deepEqual(services[0].parts, []);
});

test('a forged, foreign, replayed or skewed outside report is refused; a good one only adds trouble', async () => {
  const t = service();
  await t.tick();
  const bad = [{ service: 'website', ok: false }];
  assert.equal((await t.check(bad, ed()))[0], 403, 'another key');
  assert.equal((await t.check(bad, undefined, now(), 'laptop'))[0], 403, 'a place not listed');
  assert.equal((await t.check(bad, undefined, now() - 700))[0], 403, 'a clock too far off');
  assert.equal((await t.check([{ service: 'website', ok: false, note: 'x' }]))[0], 400);
  assert.equal((await t.check([{ service: 'box7', ok: false }]))[0], 400);
  const at = now();
  assert.equal((await t.check(bad, undefined, at))[0], 200);
  assert.equal((await t.check(bad, undefined, at))[0], 403, 'replayed');
  assert.equal((await t.of('website')).state, 'working', 'one failure is nothing');
  for (let i = 0; i < 2; i += 1) { later(60); await t.check(bad); }
  assert.equal((await t.of('website')).state, 'slow');
  // and a good outside check never overrules silence
  t.silent.add('mail');
  for (let i = 0; i < 3; i += 1) { later(BEAT_SECS); await t.tick(); }
  await t.check([{ service: 'mail', ok: true }]);
  assert.equal((await t.of('mail')).state, 'down');
});

test('only an admin key writes words, and words never raise a state', async () => {
  const t = service();
  await t.tick();
  const open = { action: 'open', service: 'photos', state: 'down', affected: ['view'], words: 'Some photos would not open in the app.' };
  assert.equal((await t.order(open, stranger))[0], 403);
  assert.equal((await t.order(open, admin, 'commonty-alerts'))[0], 403);
  assert.equal((await t.order({ ...open, state: 'working' }))[0], 400);
  assert.equal((await t.order({ ...open, words: 'box at 192.168.1.4 failed' }))[0], 400);
  assert.equal((await t.order(open))[0], 200);
  assert.equal((await t.of('photos')).state, 'down');
  const [incident] = (await t.view()).incidents;
  assert.equal(incident.words, open.words);
  assert.equal((await t.order({ action: 'words', id: incident.id, words: 'Fixed in the next app.' }))[0], 200);
  later(5);
  assert.equal((await t.order({ action: 'close', id: incident.id }))[0], 200);
  assert.equal((await t.of('photos')).state, 'working');
  assert.equal((await t.order({ action: 'planned', from: now(), to: now() + 3600, words: 'Mail may pause on Sunday.' }))[0], 200);
  assert.equal((await t.view()).notices.length, 1);
});

test('the error history is for an admin\'s device alone; an unknown error is mailed', async () => {
  const t = service();
  await t.tick();
  const signed = (key, at = now(), service = 'status', fleet = FLEET, nonce = randomBytes(16).toString('hex')) =>
    ({ device: key.hex, at, nonce, sig: key.sign(askMessage(service, fleet, key.hex, at, nonce), 'hex') });
  const ask = (key, at) => t.call('/api/errors', signed(key, at));
  assert.equal((await ask(ed()))[0], 403, 'not an admin');
  const at = now();
  const [status, text] = await ask(t.device, at);
  assert.equal(status, 200);
  assert.deepEqual(JSON.parse(text).parts.map((p) => p.service), PARTS, 'each part on its own');
  assert.equal((await ask(t.device, now() - 700))[0], 403);
  const refused = async (body, why) => assert.equal((await t.call('/api/errors', body))[0], 403, why);
  await refused(signed(t.device, now(), 'alerts'), 'signed for the alerts service');
  await refused(signed(t.device, now(), 'status', 'f2'.repeat(32)), 'signed for another fleet');
  await refused({ ...signed(t.device), nonce: '0'.repeat(32) }, 'the nonce is signed');
  const once = signed(t.device, now() + 1);
  const both = await Promise.all([t.call('/api/errors', once), t.call('/api/errors', once)]);
  assert.deepEqual(both.map(([code]) => code).sort(), [200, 403], 'two copies at once');
  await refused(once, 'replayed');
  assert.equal((await t.call('/api/errors', signed(t.device, now() + 1)))[0], 200, 'the same second, another nonce');
});

// Every public answer is walked: nothing about boxes, their places or their
// errors' kinds, and no field but these
test('no public response says anything of boxes', async () => {
  const t = service();
  await t.tick();
  t.silent.add('boxes');
  for (let i = 0; i < 4; i += 1) { later(BEAT_SECS); await t.tick(); }
  await t.order({ action: 'planned', from: now(), to: now() + 3600, words: 'Planned work tonight.' });
  const allowed = new Set(['at', 'heard', 'services', 'service', 'state', 'affected', 'since', 'days', 'parts', 'incidents', 'id', 'start', 'end', 'words', 'notices', 'from', 'to']);
  const walk = (v) => {
    if (Array.isArray(v)) return v.forEach(walk);
    if (v && typeof v === 'object') return Object.entries(v).forEach(([k, x]) => { assert.ok(allowed.has(k), `public field ${k}`); walk(x); });
  };
  for (const [path, body, method] of [['/status.json'], ['/api/errors', {}], ['/api/words', {}], ['/api/check', {}], ['/nothing'], ['/status.json', {}, 'POST']]) {
    const [status, text] = await t.call(path, body, method);
    assert.doesNotMatch(text, /box|home\d|github|storage-full|too-few|\d+\.\d+\.\d+\.\d+/i, `${path}: ${text}`);
    if (status === 200) walk(JSON.parse(text));
  }
});

test('a day of the collector stays small', async () => {
  const t = service();
  await t.tick();
  const before = { ...t.s.meter };
  for (let i = 0; i < 30; i += 1) { later(BEAT_SECS); await t.tick(); }
  assert.ok(t.s.meter.writes - before.writes <= 31, `${t.s.meter.writes - before.writes} rows for 30 quiet ticks`);
  assert.ok(JSON.stringify([...t.s.rows]).length < 100_000);
});

test('refusals are not counted, so a flood of them cannot hide a fault', async () => {
  const book = new Book('files');
  const say = async (status, times) => {
    for (let i = 0; i < times; i += 1) await observed([[book, 'upload']], async () => ({ status }), () => 1000);
  };
  await say(500, 40);
  await say(403, 400);
  assert.deepEqual(book.beat([], 1000).errors.map((h) => h.error), [{ kind: 'failing', of: 'upload' }]);
});

test('the public question of status says nothing and asks nothing', async () => {
  let asked = 0;
  const publish = async () => { asked += 1; return { beats: ['detail'] }; };
  const open = await answerStatus(new Request('https://files.example.org/status'), publish);
  assert.deepEqual([await open.json(), asked], [{ beats: [] }, 0]);
  const bound = await answerStatus(new Request('https://storage/status'), publish);
  assert.deepEqual([await bound.json(), asked], [{ beats: ['detail'] }, 1]);
});

test('an old table of admins is not taken, and a good one is kept a minute', async () => {
  const names = ed();
  let at = now() - 400;
  let asked = 0;
  const users = { fetch: async () => {
    asked += 1;
    const table = JSON.stringify({ at, devices: [] });
    return Response.json({ table, signature: names.sign(ADMINS_CONTEXT + table, 'hex') });
  } };
  const env = { USERS: users, USERS_KEY: names.hex };
  await assert.rejects(admins(env), /old table/);
  at = now();
  await admins(env);
  await admins(env);
  assert.equal(asked, 2);
});
