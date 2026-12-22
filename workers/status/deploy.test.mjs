// What a deploy would upload, checked without deploying
import assert from 'node:assert/strict';
import { existsSync, mkdtempSync, readFileSync, readdirSync, statSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { test } from 'node:test';
import { fileURLToPath } from 'node:url';
import { build } from './build.mjs';
import { MODULES, settings, SERVICES_BOUND } from './settings.mjs';
import { ORDER, SOURCES } from './worker.js';

const WORKERS = fileURLToPath(new URL('..', import.meta.url));
const walk = (d) => readdirSync(d).flatMap((f) => (statSync(join(d, f)).isDirectory() ? walk(join(d, f)) : [join(d, f)]));
const imports = (file) => [...readFileSync(file, 'utf8').matchAll(/(?:from|import)\s+'([^']+)'/g)].map((m) => m[1]);

test('every module the Worker imports is uploaded', () => {
  for (const module of MODULES) {
    for (const asked of imports(join(WORKERS, module))) {
      const found = resolve(WORKERS, dirname(module), asked).slice(WORKERS.length);
      assert.ok(MODULES.includes(found), `${module} imports ${asked}`);
    }
  }
});

test('the built page has every file it asks for, and nothing from elsewhere', () => {
  const out = mkdtempSync(join(tmpdir(), 'status-'));
  build(out);
  for (const file of walk(out).filter((f) => /\.(html|css|js)$/.test(f))) {
    const text = readFileSync(file, 'utf8');
    const asked = [
      ...[...text.matchAll(/(?:from|import)\s+'([./][^']+)'/g)].map((m) => m[1]),
      ...[...text.matchAll(/<(?:link|script)[^>]+(?:href|src)="([^"]+)"/g)].map((m) => m[1]),
      ...[...text.matchAll(/url\(["']?([^"')]+)["']?\)/g)].map((m) => m[1]),
    ];
    for (const a of asked.filter((x) => !x.startsWith('data:'))) {
      assert.doesNotMatch(a, /^https?:/, `${file} loads ${a}`);
      const found = a.startsWith('/') ? join(out, a) : resolve(dirname(file), a);
      assert.ok(existsSync(found), `${file.slice(out.length)} asks for ${a}`);
    }
  }
});

test('each source of the services has a binding, and keys are public ones', () => {
  const s = settings({ adminKeys: ['ssh-ed25519 A'], usersNamesKey: 'ab' });
  const bound = s.bindings.filter((b) => b.type === 'service').map((b) => b.service);
  assert.equal(bound.length, Object.keys(SERVICES_BOUND).length);
  for (const service of ORDER) assert.ok(SOURCES[service]?.length, `${service} has a publisher`);
  assert.ok(!JSON.stringify(s).includes('secret'));
  assert.equal(s.migrations, undefined);
  assert.deepEqual(settings({ adminKeys: [], usersNamesKey: '' }, { first: true }).migrations.new_sqlite_classes, ['Status']);
});
