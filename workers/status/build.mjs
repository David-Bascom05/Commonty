// The status page's static files, put together from its own and the app's: the
// kit, the fonts and the modules both draw the page with
//   node build.mjs <out folder>
import { cpSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = fileURLToPath(new URL('.', import.meta.url));
const WEB = join(HERE, '../../app/web');

// nothing from anywhere else: no third party sees who reads the page
export const HEADERS = `/*
  Content-Security-Policy: default-src 'self'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'
  Referrer-Policy: no-referrer
  X-Content-Type-Options: nosniff
  Strict-Transport-Security: max-age=31536000
`;

export function build(out) {
  mkdirSync(join(out, 'assets'), { recursive: true });
  cpSync(join(HERE, 'static'), out, { recursive: true });
  for (const d of ['kit', 'fonts', 'status']) cpSync(join(WEB, d), join(out, d), { recursive: true });
  cpSync(join(HERE, '../site/static/icon.svg'), join(out, 'assets/icon.svg'));
  writeFileSync(join(out, '_headers'), HEADERS);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) build(process.argv[2]);
