// The newest app release, as the download page shows it: read from GitHub at
// build time (build.mjs) and by the Worker for /release.json, so the page
// follows a release made after the site was deployed
export const REPO = "David-Bascom05/Commonty";
const API = `https://api.github.com/repos/${REPO}`;
// the pointer the app's updater trusts names the newest app release
export const INDEX = `https://github.com/${REPO}/releases/download/index/app.json`;

// what the page offers, by kind, and how each file is named in a release
export const KINDS = {
  appimage: /_amd64\.AppImage$/,
  deb: /_amd64\.deb$/,
  exe: /_x64-setup\.exe$/,
  msi: /_x64_en-US\.msi$/,
  dmgArm: /_aarch64\.dmg$/,
  dmgIntel: /_x64\.dmg$/,
  apk: /\.apk$/,
};

const MONTHS = ["January", "February", "March", "April", "May", "June", "July", "August",
  "September", "October", "November", "December"];

export function longDate(iso) {
  const d = new Date(iso);
  return `${d.getUTCDate()} ${MONTHS[d.getUTCMonth()]} ${d.getUTCFullYear()}`;
}

// GitHub's release (GET /releases/tags/<tag>) as the page's release, or an
// error naming what is missing
export function fromGitHub(release) {
  const tag = release.tag_name;
  if (!/^app-v\d+(\.\d+)*$/.test(tag ?? "")) throw new Error(`not an app release: ${tag}`);
  if (release.draft || release.prerelease) throw new Error(`${tag} is not published`);
  const files = {};
  for (const [kind, re] of Object.entries(KINDS)) {
    const a = (release.assets ?? []).find((x) => re.test(x.name));
    if (!a) throw new Error(`${tag} has no ${kind} file`);
    const sha256 = /^sha256:([0-9a-f]{64})$/.exec(a.digest ?? "")?.[1];
    if (!sha256) throw new Error(`${tag}: ${a.name} has no SHA-256`);
    if (!a.browser_download_url?.startsWith(`https://github.com/${REPO}/releases/download/`)) {
      throw new Error(`${tag}: ${a.name} is not on the release`);
    }
    files[kind] = { name: a.name, size: a.size, sha256, url: a.browser_download_url };
  }
  return {
    version: tag.slice("app-v".length),
    tag,
    date: release.published_at,
    notes: `https://github.com/${REPO}/releases/tag/${tag}`,
    files,
  };
}

const HEADERS = { "user-agent": "commonty-site", accept: "application/vnd.github+json" };

// the newest app release, by the updater's pointer
export async function latest(fetcher = fetch) {
  const ptr = await fetcher(INDEX, { headers: { "user-agent": "commonty-site" } });
  if (!ptr.ok) throw new Error(`app.json: HTTP ${ptr.status}`);
  const { tag } = await ptr.json();
  if (!/^app-v\d+(\.\d+)*$/.test(tag ?? "")) throw new Error(`app.json names ${tag}`);
  const r = await fetcher(`${API}/releases/tags/${tag}`, { headers: HEADERS });
  if (!r.ok) throw new Error(`release ${tag}: HTTP ${r.status}`);
  return fromGitHub(await r.json());
}

export const megabytes = (n) => `${Math.round(n / 1e6)} MB`;
