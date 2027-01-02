// The newest app release, as the download page shows it, checked as the
// app's updater checks it (app/core/src/release.rs, app_offer): app.json in
// the `index` release, signed with the app's update key (minisign, the key in
// app/tauri/tauri.conf.json), names the release; the release must be that
// tag. Every file offered is fetched and hashed here, and must verify against
// its own signature by that key (whose trusted comment names the file and
// the version); from SUMS_SINCE a signed SHA256SUMS must name it with the
// same hash. Its size and GitHub's digest must agree. Nothing unsigned is
// offered. Run at deploy time, in Node
import { createHash, createPublicKey, verify } from "node:crypto";

export const REPO = "David-Bascom05/Commonty";
const API = `https://api.github.com/repos/${REPO}`;
export const INDEX = `https://github.com/${REPO}/releases/download/index/app.json`;
export const SUMS = "SHA256SUMS";

// From this app release on, a SHA256SUMS signed with the update key names
// every file offered, the Mac disk images too (app/sign-sums.sh,
// docs/internal/releases.md step 6): the deploy refuses one without it.
// Releases before it had none
export const SUMS_SINCE = "0.13";
// No older release is ever shown: the deploy passes the live site's version
// too, and the newer of the two is the floor
export const FLOOR = "0.12";

// What the page offers, by kind: each file's exact name in a release. Every
// one must be signed. Before SUMS_SINCE nothing signed the Mac disk images,
// so a Mac is offered the app itself, the .app.tar.gz the updater signs
export function kinds(v) {
  const s = semver(v);
  const sums = compareVersions(v, SUMS_SINCE) >= 0;
  return {
    appimage: `Commonty_${s}_amd64.AppImage`,
    deb: `Commonty_${s}_amd64.deb`,
    exe: `Commonty_${s}_x64-setup.exe`,
    msi: `Commonty_${s}_x64_en-US.msi`,
    macArm: sums ? `Commonty_${s}_aarch64.dmg` : `Commonty_${s}_aarch64.app.tar.gz`,
    macIntel: sums ? `Commonty_${s}_x64.dmg` : `Commonty_${s}_x86_64.app.tar.gz`,
    apk: `commonty-${v}.apk`,
  };
}
export const KINDS = Object.keys(kinds("0.0"));

// A release's version in its one spelling: 0.14, and 0.14.3 for its third
// patch, never 0.14.0
const VERSION = /^(0|[1-9]\d*)\.(0|[1-9]\d*)(\.[1-9]\d*)?$/;
// as the files' names and signatures have it: 0.14 is 0.14.0
export function semver(v) { return v.split(".").length === 2 ? `${v}.0` : v; }

export function compareVersions(a, b) {
  const [x, y] = [a, b].map((v) => semver(v).split(".").map(Number));
  return x[0] - y[0] || x[1] - y[1] || x[2] - y[2];
}

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August",
  "September", "October", "November", "December"];

export function longDate(iso) {
  const d = new Date(iso);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

export const megabytes = (n) => `${Math.round(n / 1e6)} MB`;

// ---- minisign, as Tauri writes it (the file in base64)
const b64 = (s) => Buffer.from(s.trim(), "base64");
const ED25519_SPKI = Buffer.from("302a300506032b6570032100", "hex");

export function publicKey(tauriKey) {
  const text = b64(tauriKey).toString("utf8").split("\n").map((l) => l.trim()).filter(Boolean);
  const raw = b64(text[text.length - 1]);
  if (raw.length !== 42 || raw.subarray(0, 2).toString() !== "Ed") throw new Error("the update key is not a minisign key");
  return { id: raw.subarray(2, 10), key: createPublicKey({ key: Buffer.concat([ED25519_SPKI, raw.subarray(10)]), format: "der", type: "spki" }) };
}

// The trusted comment's fields when `signature` is the key's over `data`, or
// over the file whose BLAKE2b-512 is `blake` (minisign's prehashed form)
export function checkSigned(signature, pk, { data, blake }) {
  const lines = b64(signature).toString("utf8").split("\n").map((l) => l.replace(/\r$/, ""));
  if (lines.length < 4 || !lines[2].startsWith("trusted comment: ")) throw new Error("not a minisign signature");
  const sig = b64(lines[1]);
  if (sig.length !== 74) throw new Error("not a minisign signature");
  const alg = sig.subarray(0, 2).toString();
  if (!sig.subarray(2, 10).equals(pk.id)) throw new Error("signed with another key");
  let message;
  if (alg === "ED") message = blake ?? createHash("blake2b512").update(data).digest();
  else if (alg === "Ed" && data) message = data;
  else throw new Error(`signature algorithm ${alg}`);
  if (!verify(null, message, pk.key, sig.subarray(10))) throw new Error("not signed with the update key");
  const comment = lines[2].slice("trusted comment: ".length);
  const global = b64(lines[3]);
  if (!verify(null, Buffer.concat([sig.subarray(10), Buffer.from(comment)]), pk.key, global)) {
    throw new Error("the trusted comment is not signed");
  }
  return Object.fromEntries(comment.split("\t").map((f) => [f.slice(0, f.indexOf(":")), f.slice(f.indexOf(":") + 1)]));
}

const GH = { "user-agent": "commonty-site" };

async function bytes(fetcher, url) {
  const r = await fetcher(url, { headers: GH });
  if (!r.ok) throw new Error(`${url}: HTTP ${r.status}`);
  return Buffer.from(await r.arrayBuffer());
}

// a file's SHA-256 and BLAKE2b-512, read as it streams
async function digests(fetcher, url) {
  const r = await fetcher(url, { headers: GH });
  if (!r.ok) throw new Error(`${url}: HTTP ${r.status}`);
  const sha = createHash("sha256"), blake = createHash("blake2b512");
  let size = 0;
  for await (const chunk of r.body) { sha.update(chunk); blake.update(chunk); size += chunk.length; }
  return { sha256: sha.digest("hex"), blake: blake.digest(), size };
}

// "<sha256>  <name>" lines
function parseSums(text) {
  const m = new Map();
  for (const line of text.split("\n")) {
    if (!line.trim()) continue;
    const x = /^([0-9a-f]{64}) [ *](\S+)$/.exec(line);
    if (!x) throw new Error(`${SUMS}: not a sums line: ${line}`);
    m.set(x[2], x[1]);
  }
  return m;
}

// the newest app release, every check passed
export async function latest({ key, minimum = FLOOR, fetcher = fetch, log = () => {} }) {
  if (!VERSION.test(minimum)) throw new Error(`not a version: ${minimum}`);
  if (compareVersions(minimum, FLOOR) < 0) minimum = FLOOR;
  const pk = publicKey(key);
  const index = await bytes(fetcher, INDEX);
  // any trusted comment, as the app takes it
  checkSigned((await bytes(fetcher, `${INDEX}.sig`)).toString("utf8"), pk, { data: index });
  const named = JSON.parse(index.toString("utf8"));
  const version = named.version;
  if (!VERSION.test(version ?? "")) throw new Error("the index names no version");
  if (compareVersions(version, minimum) < 0) throw new Error(`the index names ${version}, older than ${minimum}`);
  const tag = `app-v${version}`;
  const base = `https://github.com/${REPO}/releases/download/${tag}`;
  const want = { kind: "app", version, tag, base };
  if (Object.keys(named).length !== 4 || Object.entries(want).some(([k, v]) => named[k] !== v)) {
    throw new Error("the index does not name an app release of this repository");
  }
  const r = await fetcher(`${API}/releases/tags/${tag}`, { headers: { ...GH, accept: "application/vnd.github+json" } });
  if (!r.ok) throw new Error(`release ${tag}: HTTP ${r.status}`);
  const rel = await r.json();
  if (rel.tag_name !== tag) throw new Error(`asked for ${tag}, GitHub answered ${rel.tag_name}`);
  if (rel.draft || rel.prerelease) throw new Error(`${tag} is not published`);
  const assets = new Map((rel.assets ?? []).map((a) => [a.name, a]));

  const needSums = compareVersions(version, SUMS_SINCE) >= 0;
  let sums = null;
  if (needSums) {
    if (!assets.has(SUMS) || !assets.has(`${SUMS}.sig`)) throw new Error(`${tag} has no signed ${SUMS}`);
    const text = await bytes(fetcher, `${base}/${SUMS}`);
    const f = checkSigned((await bytes(fetcher, `${base}/${SUMS}.sig`)).toString("utf8"), pk, { data: text });
    if (f.file !== SUMS || f.version !== semver(version)) throw new Error(`${SUMS}'s signature names ${f.file} ${f.version}`);
    sums = parseSums(text.toString("utf8"));
  }

  const files = {};
  for (const [kind, name] of Object.entries(kinds(version))) {
    const a = assets.get(name);
    if (!a) throw new Error(`${tag} has no ${name}`);
    // every file is fetched and hashed here: the signed manifest's entry, the
    // file's own signature where it has one, its size and GitHub's digest
    // must all agree with the bytes
    const github = /^sha256:([0-9a-f]{64})$/.exec(a.digest ?? "")?.[1];
    if (!github) throw new Error(`${name}: GitHub has no SHA-256 for it`);
    const hasSig = assets.has(`${name}.sig`);
    // from SUMS_SINCE the disk images are signed like the packages too
    if (!hasSig) throw new Error(`${name} has no signature`);
    if (sums && !sums.has(name)) throw new Error(`${SUMS} does not name ${name}`);
    const d = await digests(fetcher, `${base}/${name}`);
    if (d.size !== a.size) throw new Error(`${name}: ${d.size} bytes, GitHub says ${a.size}`);
    if (sums && sums.get(name) !== d.sha256) throw new Error(`${name} is not the file ${SUMS} names`);
    {
      const f = checkSigned((await bytes(fetcher, `${base}/${name}.sig`)).toString("utf8"), pk, { blake: d.blake });
      if (f.file !== name || f.version !== semver(version)) throw new Error(`${name}'s signature names ${f.file} ${f.version}`);
    }
    if (github !== d.sha256) throw new Error(`${name}: GitHub's SHA-256 is not the signed file's`);
    const sha256 = d.sha256;
    log(`${name}: signed`);
    files[kind] = { name, size: a.size, sha256, url: `${base}/${name}` };
  }
  return { version, tag, date: rel.published_at, notes: `https://github.com/${REPO}/releases/tag/${tag}`, files };
}
