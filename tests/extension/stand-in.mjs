// The app's side for the quick tests (fill.mjs --quick), in this process: no
// Rust to build. It answers the extension as the real command does for the few
// questions those tests ask, by a plain rule for sites (the same, or one the
// other is under). It proves the extension's own scripts, not the app's rule:
// that is core/passwords' (fit.rs) own tests', and the whole set's, which runs
// through the real command and the real door
import { createServer } from "node:net";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

// what the browser starts: bytes from it to the test's process and back
const PIPE = (socket) => `#!${process.execPath}
const s = require("node:net").connect(${JSON.stringify(socket)});
process.stdin.pipe(s); s.pipe(process.stdout);
s.on("error", () => process.exit(1)); s.on("close", () => process.exit(0));
`;
const login = (id, name, user, site, more = {}) => ({ id, name, user, site, password: `made-up-${id}`, ...more });
const bare = (site) => new URL(site).hostname.replace(/^www\./, "");
const no = (error, why = "no") => ({ error, why });

/** Starts it in `dir`: the command for the browser, and `say`, as a person at
 *  the app: "lock", "unlock", "close", "open". `see` is told what the app is asked */
export async function standIn(dir, see) {
  let unlocked = false, open = true, waiting = [];
  const items = [
    login("ana", "Library, Ana", "ana.moreno", "https://library.test", { code: true }),
    login("family", "Library, family", "family@moreno.test", "https://www.library.test"),
    login("bank", "Bank", "4471", "https://bank.test"),
  ];
  // how a login fits a page: null not at all, "" here, else the host it is saved for
  const fit = (l, page) => {
    const [a, b] = [bare(l.site), bare(page)];
    if (!page.startsWith("https:")) return null;
    return a === b ? "" : a.endsWith(`.${b}`) || b.endsWith(`.${a}`) ? a : null;
  };
  const may = (a) => { const l = items.find((x) => x.id === a.id), f = l ? fit(l, a.origin) : null; return f === "" || (f && a.near === true) ? l : null; };
  const FOLDERS = [{ id: "f1", name: "Family" }, { id: "f2", name: "House" }];
  const answers = {
    folders: () => ({ folders: FOLDERS }),
    fits: (a) => ({ logins: items.filter((l) => fit(l, a.origin) !== null).map((l) => ({ id: l.id, name: l.name, user: l.user, near: fit(l, a.origin) || null, open: false, asks: false, code: l.code === true })).sort((x, y) => Boolean(x.near) - Boolean(y.near) || (x.name < y.name ? -1 : 1)) }),
    fill: (a) => { const l = may(a); return l && { username: l.user, password: l.password }; },
    code: (a) => may(a)?.code && { code: "287082" },
    make: (a) => {
      const plain = [..."abcdefghijkmnopqrstuvwxyzABCDEFGHJKLMNPQRSTUVWXYZ23456789"], all = a.symbols === false ? plain : [...plain, ..."!#$%&*+-=?@_"];
      const of = (from) => from[crypto.getRandomValues(new Uint32Array(1))[0] % from.length];
      return { password: `${Array.from({ length: (a.length ?? 20) - 1 }, () => of(all)).join("")}${a.symbols === false ? of(plain) : of("!#$%&*+-=?@_")}` };
    },
    used: () => ({}),
    // whose a pasted password is, where this site has no login with it
    elsewhere: (a) => {
      const same = items.filter((l) => l.password === a.password), its = same.some((l) => fit(l, a.origin) !== null) ? null : same[0];
      return { of: its ? { name: its.name, site: new URL(its.site).host } : null };
    },
    known: (a) => {
      const mine = items.filter((l) => fit(l, a.origin) === "" && (!a.user || l.user === a.user));
      if (mine.some((l) => l.password === a.password)) return { state: "same" };
      return mine.length ? { state: "changed", logins: mine.map(({ id, name, user }) => ({ id, name, user })) } : { state: "new", folders: FOLDERS };
    },
    keep: (a) => {
      const old = items.find((l) => l.id === a.id);
      if (old) Object.assign(old, { user: a.user, password: a.password });
      else {
        items.push(login(`new${items.length}`, a.name, a.user, a.origin, { password: a.password }));
        see(`in folder ${JSON.stringify(a.folder ?? null)}`);
      }
      return {};
    },
  };
  const said = { keep: (a) => `keep ${a.origin} ${a.user} ${a.password} ${JSON.stringify(a.name)} ${a.id ? `Some(${JSON.stringify(a.id)})` : "None"}`, known: (a) => `known ${a.origin} ${a.user}`, used: (a) => `used ${a.password}`, make: () => "make" };
  const answer = async (m) => {
    const what = String(m.ask.do).replace("passwords.", "");
    if (what === "open") { see("passwords window"); return { ok: null }; }
    if (!unlocked) {
      if (!m.person) return no("locked", "locked");
      // a person pressed: it waits for them at the app's window
      see("unlock window");
      await new Promise((done) => waiting.push(done));
    }
    if (!open) return no("closed", "closed");
    if (!Object.hasOwn(answers, what)) { see(`not in this stand-in: ${what}`); return no("not in this stand-in"); }
    see(said[what]?.(m.ask) ?? [what, m.ask.origin, m.ask.id].filter(Boolean).join(" "));
    const v = answers[what](m.ask);
    return v ? { ok: v } : no("no such login for this site");
  };
  const server = createServer((c) => {
    let got = Buffer.alloc(0);
    c.on("error", () => {});
    c.on("data", (d) => {
      got = Buffer.concat([got, d]);
      while (got.length >= 4 && got.length >= 4 + got.readUInt32LE(0)) {
        const n = got.readUInt32LE(0), m = JSON.parse(got.subarray(4, 4 + n));
        got = got.subarray(4 + n);
        answer(m).then((v) => {
          const out = Buffer.from(JSON.stringify({ n: m.n, ...v })), size = Buffer.alloc(4);
          size.writeUInt32LE(out.length);
          c.write(Buffer.concat([size, out]));
        });
      }
    });
  });
  const socket = join(dir, "app.sock"), command = join(dir, "command");
  await new Promise((done) => server.listen(socket, done));
  server.unref();
  writeFileSync(command, PIPE(socket), { mode: 0o700 });
  const say = async (w) => {
    if (w === "lock" || w === "unlock") { unlocked = w === "unlock"; if (unlocked) { waiting.forEach((f) => f()); waiting = []; } }
    else if (w === "close" || w === "open") open = w === "open";
    else throw new Error(`not in this stand-in: ${w}`);
  };
  return { command, say };
}
