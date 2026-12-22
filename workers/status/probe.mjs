// The outside check (docs/design/uptime.md): from somewhere that is not
// Cloudflare, fetch what anyone can, tell the status page what was seen, signed
// with this place's key, and write a plain copy of the page. Signs in to
// nothing. Node alone, no packages
//   node probe.mjs [--copy <folder>]      (env STATUS_URL, PROBE_PLACE, PROBE_KEY_FILE)
//   node probe.mjs --new-key <file>       makes a key, prints its public half
import { createPrivateKey, generateKeyPairSync, sign } from 'node:crypto';
import { mkdirSync, readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { ORDER, SERVICES } from './types.js';

// every public answer, and the services it speaks for
export const PUBLIC = [
  ['https://commonty.org/', ['website'], 'page'],
  ['https://commonty.org/version.json', ['website'], 'page'],
  ['https://commonty.org/status', ['website'], 'beats'],
  ['https://users.commonty.org/v1/status', ['sign-in'], 'beats'],
  ['https://storage.commonty.org/status', ['files', 'photos', 'network', 'notifications'], 'beats'],
  ['https://mail.commonty.org/status', ['mail'], 'beats'],
  ['https://alerts.commonty.org/status', ['files', 'photos', 'movies', 'network', 'computers'], 'beats'],
  ['https://controller.commonty.org/v2/status', ['git', 'computers'], 'beats'],
];
const TIMEOUT = 15000;

export async function fetched(fetcher, url, kind) {
  // a failing check is run once more before it is said
  for (let i = 0; i < 2; i += 1) {
    try {
      const answer = await fetcher(url, { signal: AbortSignal.timeout(TIMEOUT), redirect: 'follow' });
      if (answer.status !== 200) continue;
      if (kind !== 'beats' || Array.isArray((await answer.json()).beats)) return true;
    } catch { /* not reached */ }
  }
  return false;
}

// [{service, ok}]: a service is ok only if everything that speaks for it answered
export async function look(fetcher) {
  const seen = await Promise.all(PUBLIC.map(async ([url, services, kind]) => [services, await fetched(fetcher, url, kind)]));
  const ok = {};
  for (const [services, good] of seen) for (const s of services) ok[s] = (ok[s] ?? true) && good;
  return ORDER.filter((s) => s in ok).map((service) => ({ service, ok: ok[service] }));
}

export function newKey() {
  const { publicKey, privateKey } = generateKeyPairSync('ed25519');
  return {
    private: privateKey.export({ type: 'pkcs8', format: 'pem' }),
    public: publicKey.export({ type: 'spki', format: 'der' }).subarray(-32).toString('base64'),
  };
}

export function signed(pem, probe, at, list) {
  const report = JSON.stringify(list);
  const sig = sign(null, Buffer.from(`commonty status check v1\0${probe}\0${at}\0${report}`), createPrivateKey(pem)).toString('base64');
  return { probe, at, report, sig };
}

const escape = (s) => String(s).replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);

// one plain page, no script: it must open when little else does
export function copy(list, { at, reached, url }) {
  const rows = list.map(({ service, ok }) => `<li>${escape(SERVICES[service].name)}: ${ok ? 'answering' : '<strong>not answering</strong>'}</li>`);
  const main = reached
    ? `<p>The full status page is at <a href="${escape(url)}">${escape(url)}</a>.</p>`
    : '<p><strong>The status page itself cannot be reached.</strong> This is a plain copy, made from outside.</p>';
  return `<!doctype html>
<html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width, initial-scale=1">
<meta name="color-scheme" content="light dark"><title>Commonty status, plain copy</title></head>
<body style="font-family: system-ui, sans-serif; max-width: 32rem; margin: 2rem auto; padding: 0 1rem">
<h1>Commonty status</h1>
${main}
<ul>
${rows.join('\n')}
</ul>
<p>Checked ${escape(new Date(at * 1000).toISOString().slice(0, 16).replace('T', ' '))} UTC, by asking each service from outside.</p>
</body></html>
`;
}

export async function run({ fetcher = fetch, url, place, pem, out, at = Math.floor(Date.now() / 1000) }) {
  const list = await look(fetcher);
  const reached = Boolean(url) && await fetched(fetcher, `${url}/status.json`, 'page');
  let told = null;
  if (reached && pem) {
    const answer = await fetcher(`${url}/api/check`, {
      method: 'POST', body: JSON.stringify(signed(pem, place, at, list)), signal: AbortSignal.timeout(TIMEOUT),
    });
    told = answer.status;
  }
  if (out) {
    mkdirSync(out, { recursive: true });
    writeFileSync(join(out, 'index.html'), copy(list, { at, reached, url }));
  }
  return { list, reached, told };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [flag, value] = process.argv.slice(2);
  if (flag === '--new-key') {
    const key = newKey();
    writeFileSync(value, key.private, { mode: 0o600, flag: 'wx' });
    console.log(`public half, for PROBES: ${key.public}`);
  } else {
    const file = process.env.PROBE_KEY_FILE;
    const done = await run({
      url: process.env.STATUS_URL, place: process.env.PROBE_PLACE ?? 'github',
      pem: file ? readFileSync(file, 'utf8') : null, out: flag === '--copy' ? value : null,
    });
    const down = done.list.filter((s) => !s.ok).map((s) => s.service);
    console.log(`not answering: ${down.join(', ') || 'none'}; status page ${done.reached ? 'reached' : 'not reached'}; report ${done.told ?? 'not sent'}`);
    if (done.told !== null && done.told !== 200) process.exitCode = 1;
  }
}
