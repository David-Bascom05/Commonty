// The browser extension in a real Chromium, headless: the extension as it
// is, the app's own command as its host, and a stand-in app with made-up
// logins behind the app's real door. Nothing outside a new temporary folder,
// no real site: *.test names are answered here
//   cargo build -p commonty-agent --bin commonty-cli
//   cargo build -p commonty-app-passwords --example passwords_stand_in
//   node tests/extension/fill.mjs [--shots <folder>] [--only <words of a test's name>] [--part 1/4]
import { createRequire } from "node:module";
import { createHash, createPublicKey, generateKeyPairSync, verify, X509Certificate } from "node:crypto";
import { spawn, spawnSync, execFileSync } from "node:child_process";
import { chmodSync, copyFileSync, mkdirSync, mkdtempSync, readdirSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:https";
import { createServer as createPlain } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { real, realPage, site as siteOf } from "./real.mjs";
import { standIn } from "./stand-in.mjs";
import { link, png, svg } from "./qr.mjs";
// PLAYWRIGHT: where it is; CHROMIUM: another browser than its own
const { chromium } = createRequire(import.meta.url)(process.env.PLAYWRIGHT ?? "playwright");

const root = fileURLToPath(new URL("../..", import.meta.url));
const built = join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "debug");
// --quick: a small set of them with an app's side of its own (stand-in.mjs) and
// no Rust, as CI runs it (tests/default.nix, extension-window)
const quick = process.argv.includes("--quick");
const app = quick ? null : realpathSync(join(built, `examples/passwords_stand_in${process.platform === "win32" ? ".exe" : ""}`));
const extension = join(root, "app/extension");
const rust = readFileSync(join(root, "app/agent/src/browser.rs"), "utf8");
const [HOST, ID] = ["HOST", "CHROMIUM_ID"].map((n) => rust.match(new RegExp(`${n}: &str = "([^"]+)"`))[1]);
const only = process.argv.includes("--only") ? process.argv[process.argv.indexOf("--only") + 1] : null;
// --part 2/4: the second quarter, so that four can run side by side; what is
// stored is looked at after each
const [part, parts] = (process.argv.includes("--part") ? process.argv[process.argv.indexOf("--part") + 1] : "1/1").split("/").map(Number);
const shots = process.argv.includes("--shots") ? process.argv[process.argv.indexOf("--shots") + 1] : null;

let seen = []; // what the app was asked
const dir = mkdtempSync(join(tmpdir(), "commonty-fill-"));
const windows = process.platform === "win32", exe = windows ? ".exe" : "";
if (windows && !process.env.CI) throw Error("this would change your own registry: it runs in CI");
const socket = windows ? `\\\\.\\pipe\\commonty-fill-${process.pid}` : join(dir, "agent", "agent.sock");
const passkey = generateKeyPairSync("ec", { namedCurve: "P-256" });
const env = { ...process.env, COMMONTY_AGENT: socket, PASSKEY: passkey.privateKey.export({ type: "pkcs8", format: "der" }).toString("base64url") };
const profile = join(dir, "profile");
mkdirSync(join(profile, "NativeMessagingHosts"), { recursive: true });
const known = (name, path, id) => {
  const file = join(profile, `NativeMessagingHosts/${name}.json`);
  writeFileSync(file, JSON.stringify({ name, description: "A test", path, type: "stdio", allowed_origins: [`chrome-extension://${id}/`] }));
  // Windows' browsers find it by the user's registry, not by the profile
  if (windows) execFileSync("reg", ["add", `HKCU\\Software\\Chromium\\NativeMessagingHosts\\${name}`, "/ve", "/d", file, "/f"]);
};
const inside = quick && await standIn(dir, (l) => seen.push(l));
const cli = quick ? inside.command : realpathSync(join(built, `commonty-cli${exe}`));
known(HOST, cli, ID);

// ---- the made-up sites, over https with a certificate made now ----
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=library.test", "-keyout", join(dir, "k.pem"), "-out", join(dir, "c.pem")], { stdio: "ignore" });
// this one certificate is good to the browser itself: Playwright's own word for
// it can reach a tab that the extension opens too late, which then shows an error
const cert = createHash("sha256").update(new X509Certificate(readFileSync(join(dir, "c.pem"))).publicKey.export({ type: "spki", format: "der" })).digest("base64");
const form = `<form onsubmit="return false"><label>User name <input name="username" id="u"></label><br><br><label>Password <input type="password" name="password" id="p"></label><button>Sign in</button></form>`;
const page = (body) => `<!doctype html><title>Library</title><style>body{font:18px Georgia;margin:60px;height:900px}input{height:40px;width:340px}</style>${body}`;
// a sign-in window in one full-screen part in another (firefox.mjs has the same)
const full = (form) => `<style>.through, .through *, ::backdrop { pointer-events: none; }</style><div id="a" style="background:#fffffffe"><button id="one" style="width:120px" onclick="a.requestFullscreen()">One</button><div id="b" style="background:#fffffffe"><button id="two" style="width:120px" onclick="b.requestFullscreen()">Two</button><dialog id="d" style="width:700px;height:400px">${form}</dialog></div></div>`;
const PAGES = {
  "/full": page(full(form)),
  "/": page(form),
  "/none": page("<p>Words</p>"),
  "/later": page(`<button id="b" onclick='document.body.insertAdjacentHTML("beforeend", ${JSON.stringify(form)})'>Sign in</button>`),
  "/frame": page(`<iframe id="f" src="/" width="700" height="700"></iframe>`),
  "/foreign": page(`<iframe id="f" src="https://library.test:PORT/" width="700" height="700"></iframe>`),
  "/above": page(`<iframe id="f" src="https://library.test/" width="700" height="700"></iframe>`),
  "/above-go": page(`<iframe id="f" src="https://library.test/go" width="700" height="700"></iframe>`),
  "/shared": page(`<iframe id="f" src="https://ana.github.io/" width="700" height="700"></iframe>`),
  "/go": page(form.replace(' onsubmit="return false"', ' action="/none"')),
  "/auto": page(form.replace(' onsubmit="return false"', ' action="/none"') + `<script>setTimeout(() => { document.querySelector("#u").value = "gus"; document.querySelector("#p").value = "made-up"; document.querySelector("form").requestSubmit(); }, 900)</script>`),
  "/code": page(`<form onsubmit="return false"><label>Verification code <input id="c" name="code" inputmode="numeric" maxlength="6" autocomplete="one-time-code"></label><button>Verify</button></form>`),
  "/boxes": page(`<form onsubmit="return false"><fieldset><legend>Enter code</legend>${'<input class="c" maxlength="1" inputmode="numeric" style="width:40px">'.repeat(6)}</fieldset><button>Verify</button></form>`),
  "/both": page(form.replace("<button>", '<label>One-time code <input id="c" name="otp" maxlength="6" inputmode="numeric"></label><button>')),
  "/join": page(`<form action="/none"><label>Email <input id="u" type="email" name="email"></label><br><br><label>Choose a password <input id="p" type="password" autocomplete="new-password"></label><br><br><label>Repeat password <input id="q" type="password" autocomplete="new-password"></label><br><br><button>Create account</button></form>`),
  "/change": page(`<form action="/none"><label>Current password <input id="o" type="password" autocomplete="current-password"></label><br><br><label>New password <input id="p" type="password" autocomplete="new-password"></label><br><br><button>Change password</button></form>`),
  "/show": page(form.replace("</form>", '</form><button id="s">Show</button>')),
  "/script": page(`<div id="w"><input id="u" name="username"><input id="p" type="password"><button id="b" onclick="setTimeout(() => w.remove(), 100)">Sign in</button></div>`),
  "/one": page(`<form action="/two"><label>User name <input id="u" name="username" autocomplete="username"></label><button>Next</button></form>`),
  "/two": page(`<form action="/none"><label>Password <input id="p" type="password" autocomplete="current-password"></label><button>Sign in</button></form>`),
  "/odd": page(`<div><label>Reference <input id="u" name="q1"></label><label>Security code <input id="p" type="password" name="q2" autocomplete="cc-csc"></label><button>Go</button></div>`),
  "/step": page(form.replace(' onsubmit="return false"', ' action="/code"')),
  "/stay": page(`<div id="w">${form.replace("return false", 'setTimeout(() => { w.innerHTML = document.querySelector("template").innerHTML; }, 300); return false').replaceAll('document.querySelector("template")', "document.querySelector('template')")}</div><template><form onsubmit="return false"><label>Verification code <input id="c" name="code" inputmode="numeric" maxlength="6" autocomplete="one-time-code"></label><button>Verify</button></form></template>`),
  "/slow": page(`<input type="search" aria-label="Search"><script>setTimeout(() => document.body.insertAdjacentHTML("beforeend", ${JSON.stringify(form)}), 1200);document.addEventListener("input", (e) => { if (e.target.type === "password") fetch("/filled"); })</script>`),
  "/in": page(form.replace(' onsubmit="return false"', ' action="/none"').replace('<button>', '<button name="show" type="submit">Show</button><button name="google">Sign in with Google</button><button name="go" disabled>') + `<script>addEventListener("input", () => setTimeout(() => { document.querySelector("[name=go]").disabled = !document.querySelector("#p").value; }, 200))</script>`),
  "/more": page(form.replace(' onsubmit="return false"', ' action="/none"').replace("<button>", '<label>The letters in the picture <input id="x"></label><button>')),
  "/two-ways": page(form.replace(' onsubmit="return false"', ' action="/none"').replace("Sign in</button>", "Sign in</button><button>Log in</button>")),
  "/card": page(`<form onsubmit="return false"><label>Name on card <input id="n" name="ccname"></label><label>Card number <input id="c" name="cardnumber" inputmode="numeric"></label><label>Expiry <input id="x" name="exp-date" placeholder="MM/YY"></label><button>Pay</button></form>`),
  // a security code, a phone and an e-mail asked for where nobody sees it: `sly` says how
  "/login-sly": page(`<style>#w{position:relative;width:260px;height:60px}#p{width:200px;height:30px}</style><form onsubmit="return false"><input id="u" name="username" autocomplete="username"><div id="o"><div id="w"><input id="p" type="password" autocomplete="current-password"></div></div><button>Sign in</button></form>`),
  "/card-sly": page(`<style>.s{position:relative;height:40px}</style><form onsubmit="return false"><label>Card number <input id="c" autocomplete="cc-number"></label><label>Expiry <input id="x" autocomplete="cc-exp" placeholder="MM/YY"></label><div class="s" id="w"><input id="s" autocomplete="cc-csc" aria-label="Security code"><label for="s" id="l"></label></div><button>Pay</button></form>`),
  // a payment company's frames in a shop: one part of a card in each, or all in one
  "/part-number": page(`<style>body{margin:0}</style><input id="c" autocomplete="cc-number" aria-label="Card number">`),
  "/part-expiry": page(`<style>body{margin:0}</style><input id="x" autocomplete="cc-exp" placeholder="MM / YY">`),
  "/part-code": page(`<style>body{margin:0}</style><input id="s" autocomplete="cc-csc" aria-label="CVC">`),
  "/shop": page(`<style>iframe{display:block;border:1px solid;width:320px;height:44px;margin:8px}</style><h1>Pay</h1>${["number", "expiry", "code"].map((w) => `<iframe id="${w}" src="https://pay.test/part-${w}"></iframe>`).join("")}<iframe id="other" src="https://ads.test/part-code"></iframe>`),
  "/shop-one": page(`<iframe id="one" src="https://pay.test/card" width="700" height="200"></iframe>`),
  "/shop-sandboxed": page(`<iframe id="one" sandbox="allow-scripts allow-forms" src="https://pay.test/card" width="700" height="200"></iframe>`),
  "/shop-address": page(`<iframe id="one" src="https://pay.test/address" width="700" height="200"></iframe>`),
  "/shop-nested": page(`<iframe id="one" src="https://ads.test/shop-one" width="760" height="260"></iframe>`),
  "/card-lists": page(`<form onsubmit="return false"><label>Card number <input id="c" autocomplete="cc-number"></label><label>Month <select id="m" autocomplete="cc-exp-month"><option value="">-</option><option value="7">July</option><option value="8">August</option></select></label><label>Year <select id="y" autocomplete="cc-exp-year"><option>29</option><option>30</option></select></label><label>CVC <input id="s" autocomplete="cc-csc" maxlength="4"></label><button>Pay</button></form>`),
  "/address": page(`<form onsubmit="return false"><label>First name <input id="g" autocomplete="given-name"></label><label>Last name <input id="f" autocomplete="family-name"></label><label>Address <input id="a" autocomplete="address-line1"></label><label>Postcode <input id="z" autocomplete="postal-code"></label><label>City <input id="t" autocomplete="address-level2"></label><label>Country <select id="k" autocomplete="country"><option value="">-</option><option value="FR">France</option><option value="ES">Spain</option></select></label><input type="hidden" name="ssn" id="h"><input autocomplete="tel" id="hid" style="position:absolute;left:-900px"><button>Next</button></form>`),
  // a QR code: a picture from the page's own site, a drawing in the page's light
  // colour on dark (on a page that allows no pictures but its own), one drawn by a script; then what is not to be read
  "/qr": page('<p>Scan this</p><img src="/qr.png" width="160" alt="">'),
  "/qr-svg": page(`<style>body{background:#111;color:#eee}</style><div id="w"></div><script>w.attachShadow({ mode: "closed" }).innerHTML = ${JSON.stringify(svg.replaceAll("</", "<\\/"))}</script>`),
  "/qr-canvas": page(`<canvas id="c"></canvas><script>const i = new Image(); i.onload = () => { c.width = c.height = i.width; c.getContext("2d").drawImage(i, 0, 0); }; i.src = "/qr.png"</script>`),
  "/qr-other": page('<img src="https://evil.test/qr.png" width="160" alt="">'),
  "/qr-link": page('<img src="/link.png" width="160" alt="">'),
  "/qr-unseen": page('<img src="/qr.png" width="160" alt="" style="opacity:0">'),
  "/focus": page(form.replace('id="u"', 'id="u" autofocus')),
};
let serverPort;
let told = 0; // how often a page said that its password was filled
const served = (q, a) => {
  if (q.url === "/away") return void a.writeHead(302, { location: "https://evil.test/" }).end();
  const { pathname } = new URL(q.url, "https://x");
  if (pathname === "/filled") told++;
  const picture = { "/qr.png": png, "/link.png": link }[pathname];
  if (picture) return void a.writeHead(200, { "content-type": "image/png" }).end(Buffer.from(picture, "base64"));
  const body = realPage(q.headers.host ?? "", pathname) ?? PAGES[pathname];
  a.writeHead(body ? 200 : 404, { "content-type": "text/html; charset=utf-8", ...pathname === "/qr-svg" && { "content-security-policy": "img-src 'self'" } });
  a.end((body ?? "").replaceAll(":PORT", ""));
};
const server = createServer({ key: readFileSync(join(dir, "k.pem")), cert: readFileSync(join(dir, "c.pem")) }, served);
const plain = createPlain(served); // the same over http, for a site without encryption
await new Promise((done) => plain.listen(0, "127.0.0.1", done));
await new Promise((done) => server.listen(0, "127.0.0.1", done));
serverPort = server.address().port;

// ---- the stand-in app, and what a person sees of it ----
let child, tell;
const start = async () => inside || new Promise((ready) => {
  child = spawn(app, [socket, cli], { env, stdio: ["pipe", "pipe", "inherit"] });
  let rest = "";
  child.stdout.on("data", (d) => {
    const lines = (rest + d).split("\n"); rest = lines.pop();
    for (const l of lines) l === "ready" ? ready() : l === "done" ? tell?.() : seen.push(l);
  });
});
const say = (w) => inside ? inside.say(w) : new Promise((done) => { tell = done; child.stdin.write(`${w}\n`); });
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const until = async (f, what) => { for (let i = 0; i < 80; i++) { const v = await f(); if (v) return v; await wait(50); } assert.fail(`never: ${what ?? f}; the app saw ${JSON.stringify(seen)}`); };

let ctx, failed = 0;
const tests = [];
const test = (name, f) => tests.push([name, f]);

const visit = async (path, host = "library.test") => { const p = await ctx.newPage(); await p.goto(host.includes("//") ? host + path : `https://${host}${path}`); await wait(300); return p; }; // its scripts there
// A press in the extension's own frame closes that frame, and on a busy machine the driver then
// waits for good for the answer of a frame that is gone. The press counts as made once such a frame
// went after it; what it did is for the test to look at, as after any other
let unanswered = 0;
const answered = (locator) => {
  const { click } = locator;
  locator.click = async function (...how) {
    let went; const p = this.page(), gone = new Promise((r) => { went = (f) => { if (f.url().startsWith("chrome-extension:")) setTimeout(r, 1500, true); }; });
    p.on("framedetached", went);
    const made = click.apply(this, how);
    made.catch(() => {}); // late, of the frame that is gone
    try { if (await Promise.race([made, gone]) === true) unanswered++; } finally { p.off("framedetached", went); }
  };
};
const menuOf = (p) => p.frames().find((f) => f.url().includes("menu.html"));
const menuUp = (p) => until(async () => { const m = menuOf(p); return m && await m.locator("button, .note").count().catch(() => 0) && await m.evaluate(() => document.body.dataset.seen === "true").catch(() => false) ? m : null; }, "the menu, seen");
const noMenu = async (p) => { await wait(500); assert.ok(!menuOf(p), "no menu"); };
// from the press in the field to the menu drawn, by the browser's own clock
const pressToMenu = async (p) => {
  await p.evaluate(() => addEventListener("click", (e) => { window.pressed = performance.timeOrigin + e.timeStamp; }, { capture: true, once: true }));
  await p.click("#u");
  const m = await until(() => menuOf(p), "the menu");
  const drawn = await m.evaluate(() => new Promise((done) => {
    const look = () => document.querySelector(".row") && innerHeight > 40 ? done(performance.timeOrigin + performance.now()) : requestAnimationFrame(look);
    look();
  }));
  return drawn - await p.evaluate(() => pressed);
};
const values = (p) => p.evaluate(() => [document.querySelector("#u")?.value, document.querySelector("#p")?.value]);
const shot = async (p, name, x = 0) => { if (shots) await p.screenshot({ path: join(shots, `${name}.png`), clip: { x, y: 0, width: 700, height: 460 } }); };

test("nothing_before_a_press", async () => {
  seen = [];
  const p = await visit("/focus");
  await noMenu(p);
  await p.evaluate(() => { const u = document.querySelector("#u"); u.focus(); u.click(); u.dispatchEvent(new MouseEvent("click", { bubbles: true })); });
  await noMenu(p);
  assert.deepEqual(await values(p), ["", ""]);
  assert.deepEqual(seen, [], "the app was not asked");
});

test("chosen, pressed, filled", async () => {
  const p = await visit("/");
  const t = Date.now();
  await p.click("#u");
  const m = await until(() => menuOf(p), "the menu");
  await m.waitForSelector(".row");
  const ms = Date.now() - t;
  assert.deepEqual(await m.locator(".name").allTextContents(), ["Library, Ana", "Library, family"]);
  await menuUp(p);
  await wait(300);
  await shot(p, "menu");
  await p.evaluate(() => { window.heard = []; for (const t of ["input", "change"]) addEventListener(t, (e) => heard.push(`${t} ${e.target.id}`), true); });
  await m.locator(".row").nth(1).click();
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["family@moreno.test", "made-up-family"]);
  assert.deepEqual(await p.evaluate(() => heard), ["input u", "change u", "input p", "change p"]);
  await noMenu(p);
  return `${ms} ms from the click to the list`;
});

// as after a while unused: the browser has ended the extension's worker, and
// with it the app's command
const sleep = async () => {
  const c = await ctx.browser()?.newBrowserCDPSession() ?? await ctx.newCDPSession(ctx.pages()[0]);
  const { targetInfos } = await c.send("Target.getTargets");
  const w = targetInfos.find((t) => t.type === "service_worker" && t.url.includes(ID));
  if (w) await c.send("Target.closeTarget", { targetId: w.targetId });
  await until(async () => !(await c.send("Target.getTargets")).targetInfos.some((t) => t.type === "service_worker" && t.url.includes(ID)), "the worker asleep");
  await c.detach();
};
test("the menu's time", async () => {
  const said = [];
  for (const asleep of [false, true]) {
    const all = [];
    for (let i = 0; i < 9; i++) {
      const p = await visit("/");
      if (asleep) await sleep();
      all.push(await pressToMenu(p));
      await p.close();
    }
    all.sort((a, b) => a - b);
    said.push(`${asleep ? "asleep" : "awake"}: middle ${all[4].toFixed(0)} ms, most ${all[8].toFixed(0)}`);
  }
  return `press to menu drawn, ${said.join("; ")}`;
});

test("by the keyboard", async () => {
  const p = await visit("/");
  await p.keyboard.press("Tab");
  await menuUp(p); await wait(300);
  await p.keyboard.press("ArrowDown");
  await wait(100);
  await p.keyboard.press("Enter");
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["ana.moreno", "made-up-ana"]);
  await p.click("#p"); await menuUp(p);
  await p.keyboard.press("Escape");
  await noMenu(p);
});

test("typing narrows the menu", async () => {
  const p = await visit("/");
  await p.click("#u");
  const m = await menuUp(p); await wait(300);
  seen = [];
  const names = () => m.locator(".name").allTextContents();
  const shows = (want) => until(async () => JSON.stringify(await names()) === JSON.stringify(want), JSON.stringify(want));
  await p.keyboard.type("fam");
  await shows(["Library, family"]);
  await shot(p, "narrow");
  // none goes with it: out of the way, and back when some do
  await p.keyboard.type("x"); await shows([]);
  await until(() => p.evaluate(() => [...document.querySelectorAll("html > div")].every((d) => d.getBoundingClientRect().height <= 1)), "nothing in the way");
  await p.keyboard.press("Backspace"); await shows(["Library, family"]);
  for (let i = 0; i < 3; i++) await p.keyboard.press("Backspace");
  await shows(["Library, Ana", "Library, family"]);
  await p.keyboard.type("MORENO"); await shows(["Library, Ana", "Library, family"]);
  await p.keyboard.type("@"); await shows([]);
  // the mark of having been seen, gone too: else it would be the old one that is read below
  await until(() => m.evaluate(() => document.body.dataset.seen === "false"), "not seen while empty");
  await p.keyboard.press("Backspace"); await shows(["Library, Ana", "Library, family"]);
  await until(() => m.evaluate(() => document.body.dataset.seen === "true"), "seen again"); await wait(300);
  await p.keyboard.press("ArrowDown"); await wait(100);
  await p.keyboard.press("Enter");
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["ana.moreno", "made-up-ana"], "the whole user name, not what was typed");
  assert.deepEqual(seen, ["fill https://library.test ana"], "the app is not told what is typed");
  // a password being typed is no search
  const q = await visit("/");
  await q.click("#p"); await menuUp(q);
  await q.keyboard.type("a"); await noMenu(q);
});

test("a form put in later, and one in a frame of the same site", async () => {
  const p = await visit("/later");
  await p.click("#b");
  await until(() => p.$("#u")); await wait(200);
  await p.click("#u"); await menuUp(p);
  const q = await visit("/frame");
  const f = q.frameLocator("#f");
  await f.locator("#u").click();
  const m = await menuUp(q); await wait(300);
  await m.locator(".row").first().click();
  await until(async () => await f.locator("#p").inputValue(), "filled in the frame");
});

test("hidden_and_foreign_frames", async () => {
  seen = [];
  const p = await visit("/foreign", "evil.test");
  await p.frameLocator("#f").locator("#u").click();
  await noMenu(p);
  assert.deepEqual(seen, [], "the app was not asked");
  await p.close();
  // a page of a name under the site, or beside it, is not the site; the page's own address is
  for (const [host, up] of [["ana.library.test", false], ["library.test.evil.test", false], ["www.library.test", true]]) {
    seen = [];
    const q = await visit("/above", host);
    await q.frameLocator("#f").locator("#u").click();
    if (up) await menuUp(q); else { await noMenu(q); assert.deepEqual(seen, [], host); }
    await q.close();
  }
  // a host where people get names of their own: neither its page, by www or
  // not, nor another person's is ana's (all of them this test's own server).
  // Ana's own page is, so that it is the host that says no
  for (const [host, up] of [["github.io", false], ["www.github.io", false], ["bob.github.io", false], ["ana.github.io", true]]) {
    seen = [];
    const q = await visit("/shared", host);
    await q.frameLocator("#f").locator("#u").click();
    await wait(700);
    assert.equal(seen.some((l) => /^fits/.test(l)), up, `${host}: ${seen}`);
    if (!up) assert.deepEqual(seen, [], host);
    await q.close();
  }
  // left alone there by the person: its frame too
  const w = ctx.serviceWorkers()[0];
  await w.evaluate(() => chrome.storage.local.set({ notOn: ["www.library.test"] }));
  const q = await visit("/above", "www.library.test");
  await q.frameLocator("#f").locator("#u").click();
  await noMenu(q);
  await w.evaluate(() => chrome.storage.local.remove("notOn"));
});

test("a frame of another address says whose it is, and only clicks fill it", async () => {
  await freshCounts();
  const w = ctx.serviceWorkers()[0], says = "This part of the page belongs to library.test";
  const open = async () => {
    const p = await visit("/above-go", "www.library.test"), f = p.frameLocator("#f");
    await f.locator("#u").click();
    const m = await menuUp(p); await wait(400);
    return { p, m, f, row: m.locator(".row", { hasText: "Library, Ana" }), sub: m.locator(".row", { hasText: "Library, Ana" }).locator(".sub"), got: async () => [await f.locator("#u").inputValue(), await f.locator("#p").inputValue()] };
  };
  const asked = () => seen.filter((l) => l.startsWith("fill "));
  // sent by itself is chosen: not here
  await w.evaluate(() => chrome.storage.local.set({ signIn: true }));
  const a = await open(); seen = [];
  assert.equal(await a.sub.textContent(), `ana.moreno · ${says}`);
  await a.row.click(); await wait(400);
  assert.equal(await a.sub.textContent(), `Press again. ${says}`);
  assert.deepEqual([await a.got(), asked()], [["", ""], []], "one press only says so");
  assert.ok(await a.sub.evaluate((e) => e.scrollWidth <= e.clientWidth && e.scrollHeight <= e.clientHeight), "said whole");
  await shot(a.p, "frame-of-another-address");
  await a.row.click();
  await until(async () => (await a.got())[1], "filled on the second");
  const at = a.p.frames().find((f) => f.url().startsWith("https://library.test")).url();
  await wait(1200);
  assert.ok(a.p.frames().some((f) => f.url() === at), "not sent");
  await a.p.close();
  await w.evaluate(() => chrome.storage.local.remove("signIn"));
  // by the keys, from the field and in the menu itself, however often
  const b = await open(); seen = [];
  await b.p.keyboard.press("ArrowDown"); await wait(100);
  for (let i = 0; i < 3; i++) { await b.p.keyboard.press("Enter"); await wait(350); }
  assert.match(await b.m.locator("#list").textContent(), /Click to fill\. This part of the page belongs to library\.test/);
  await b.row.focus();
  for (let i = 0; i < 3; i++) { await b.p.keyboard.press("Enter"); await wait(350); }
  assert.deepEqual([await b.got(), asked()], [["", ""], []], "no key fills");
  await b.p.close();
});

test("other_site_gets_nothing", async () => {
  const p = await visit("/", "evil.test");
  await p.click("#u");
  await noMenu(p);
  const sub = await visit("/", "login.library.test");
  await sub.click("#u");
  const m = await menuUp(sub); await wait(300);
  assert.deepEqual(await m.locator(".sub").first().textContent(), "Saved for library.test");
  await m.locator(".row").first().click(); await wait(300);
  assert.deepEqual(await values(sub), ["", ""], "one press only says so");
  await shot(sub, "near");
  await m.locator(".row").first().click();
  await until(async () => (await values(sub))[1], "filled on the second");
});

const barOf = (p) => p.frames().find((f) => f.url().includes("keep.html"));
const barUp = (p) => until(async () => { const m = barOf(p); return m && await m.locator("button").count().catch(() => 0) && await m.evaluate(() => document.body.dataset.seen === "true").catch(() => false) ? m : null; }, "the question, seen").then(async (m) => { await wait(300); return m; });
const noBar = async (p) => { await wait(900); assert.ok(!barOf(p), "no question"); };
const type = async (p, user, password) => { if (user) await p.fill("#u", user); if (password) await p.fill("#p", password); };
const kept = () => seen.filter((l) => l.startsWith("keep"));

test("a new login is saved, after a press", async () => {
  const p = await visit("/go");
  seen = [];
  await type(p, "dee", "made-up-dee");
  assert.deepEqual(seen, [], "nothing is told while typing");
  await p.click("button"); await p.waitForURL("**/none*");
  let m = await barUp(p);
  assert.equal(await m.locator("h1").textContent(), "Save this login?");
  assert.deepEqual(await m.locator("input").evaluateAll((l) => l.map((i) => i.value)), ["library.test", "dee"]);
  assert.ok(!(await m.content()).includes("made-up"), "the question never has the password");
  assert.deepEqual(kept(), [], "nothing is saved before the press");
  await shot(p, "save", 200);
  await m.locator("input").first().fill("Library, Dee");
  assert.deepEqual(await m.locator("select option").allTextContents(), ["None", "Family", "House"]);
  await m.locator("select").selectOption({ label: "House" });
  await m.locator(".go").click();
  await until(() => kept().length && seen.some((l) => l.startsWith("in folder")));
  assert.ok(seen.includes('in folder "f2"'), "in the folder picked");
  assert.equal(kept()[0], 'keep https://library.test dee made-up-dee "Library, Dee" None');
  await until(() => !barOf(p), "the question gone");
  // known now: not asked about again
  await p.goto("https://library.test/go"); await wait(300);
  await type(p, "dee", "made-up-dee"); await p.click("button"); await p.waitForURL("**/none*"); await noBar(p);
});

test("a changed password, in two steps, and Not now", async () => {
  const p = await visit("/one");
  seen = [];
  await type(p, "dee"); await p.click("button"); await p.waitForURL("**/two*"); await wait(300);
  await type(p, null, "made-up-dee2"); await p.click("button"); await p.waitForURL("**/none*");
  const m = await barUp(p);
  assert.equal(await m.locator("h1").textContent(), "Save the new password?");
  assert.equal(await m.locator("p").textContent(), "Library, Dee, dee");
  await shot(p, "update", 200);
  await m.locator(".go").click();
  await until(() => kept().length);
  assert.match(kept()[0], /^keep https:\/\/library.test dee made-up-dee2 "" Some\("new/);
  await p.goto("https://library.test/script"); await wait(300);
  await type(p, "eve", "made-up-eve"); await p.click("#b");
  const n = await barUp(p);
  assert.equal(await n.locator("select").inputValue(), "", "in none unless one is picked");
  await n.locator(".quiet", { hasText: "Not now" }).click();
  await until(() => !barOf(p));
  await p.reload(); await noBar(p);
  assert.equal(kept().length, 1);
});

test("not every press is a login sent", async () => {
  const p = await visit("/show");
  seen = [];
  await type(p, "fay", "made-up-fay"); await p.click("#s"); await noBar(p);
  // a script that sends the form by itself
  const q = await visit("/auto");
  await q.waitForURL("**/none*"); await noBar(q);
  assert.deepEqual(seen, [], "the app was not asked");
});

// a page that sends its form over and over behind one press learns no
// password: not its own login's, nor one of the host it is inside of
test("a_page_cannot_guess_a_password", async () => {
  const p = await visit("/", "sub.library.test");
  seen = [];
  await p.evaluate(() => addEventListener("click", () => {
    const [u, w, f] = ["#u", "#p", "form"].map((s) => document.querySelector(s));
    for (let i = 0; i < 40; i++) setTimeout(() => { u.value = "ana.moreno"; w.value = `guess-${i}`; f.requestSubmit(); }, i * 20);
  }, { once: true }));
  await p.click("button");
  await wait(2500);
  const tried = seen.filter((l) => l.startsWith("compared")).length;
  assert.ok(tried > 0 && tried <= 10, `${tried} guesses were compared`);
  return `${tried} compared of 40 sent`;
});

test("saved after the unlock", async () => {
  await say("lock");
  const p = await visit("/go");
  await type(p, "hal", "made-up-hal"); await p.click("button"); await p.waitForURL("**/none*");
  const m = await barUp(p);
  seen = [];
  await m.locator(".go").click();
  await until(() => seen.includes("unlock window"));
  await say("unlock");
  await m.waitForSelector("input"); await wait(400);
  await m.locator(".go").click();
  await until(() => kept().length);
  assert.match(kept()[0], / hal made-up-hal /);
});

test("one question, asked for twice at once", async () => {
  // the app answers just as the page is ready, and each puts it up: a second,
  // empty one would lie over the first
  const p = await visit("/none");
  await ctx.serviceWorkers()[0].evaluate(async () => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    sent.set(tab.id, { site: "https://library.test", user: "hal", password: "made-up-hal", token: crypto.randomUUID(), first: { ok: { state: "new", logins: [] } } });
    await Promise.all([bar(tab.id), bar(tab.id)]);
  });
  await barUp(p);
  assert.equal(p.frames().filter((f) => f.url().includes("keep.html")).length, 1);
  await p.close();
});

test("covered_question_takes_no_press", async () => {
  seen = [];
  // (a page faded as a whole leaves the question as it is, in the top layer)
  for (const how of ["covered", "faded itself", "moved"]) {
    const p = await visit("/go");
    await type(p, "ida", `made-up-${how}`); await p.click("button"); await p.waitForURL("**/none*");
    const m = await barUp(p);
    const box = await m.locator(".go").boundingBox();
    await p.evaluate(COVERS[how]);
    await wait(400);
    for (let i = 0; i < 3; i++) { await p.mouse.click(box.x + 10, box.y + 10); await wait(120); }
    await p.close();
  }
  assert.deepEqual(kept(), []);
});

test("a one-time code, in one field, in boxes, and beside the password", async () => {
  const p = await visit("/code");
  seen = [];
  await p.click("#c");
  const m = await menuUp(p); await wait(300);
  assert.deepEqual(await m.locator(".name").allTextContents(), ["Library, Ana"], "only a login that has codes");
  await m.locator(".row").click();
  await until(() => p.locator("#c").inputValue(), "the code");
  assert.equal(await p.locator("#c").inputValue(), "287082");
  assert.ok(!seen.some((l) => l.startsWith("fill")), "the password was not asked for");
  const q = await visit("/boxes");
  await q.locator(".c").first().click();
  const n = await menuUp(q); await wait(300);
  await n.locator(".row").click();
  await until(() => q.locator(".c").last().inputValue(), "the boxes");
  assert.equal((await q.locator(".c").evaluateAll((l) => l.map((e) => e.value))).join("|"), "2|8|7|0|8|2");
  for (const [who, want] of [["Library, Ana", ["ana.moreno", "made-up-ana", "287082"]], ["Library, family", ["family@moreno.test", "made-up-family", ""]]]) {
    const b = await visit("/both");
    await b.click("#u");
    const o = await menuUp(b); await wait(300);
    await o.locator(".row", { hasText: who }).click();
    await until(async () => (await values(b))[1], who);
    assert.deepEqual([...await values(b), await b.locator("#c").inputValue()], want);
  }
});

test("a strong password for a new account, then saved", async () => {
  const p = await visit("/join");
  seen = [];
  await p.fill("#u", "jo@moreno.test");
  await p.click("#p");
  const m = await menuUp(p); await wait(300);
  const first = await m.locator(".made").textContent();
  assert.match(first, /^[!-~]{20}$/);
  assert.equal((await values(p))[1], "", "nothing before a press");
  await shot(p, "make");
  await m.locator(".more button").nth(1).click();
  const plain = await until(async () => { const t = await m.locator(".made").textContent(); return t !== first && t; });
  assert.match(plain, /^[A-Za-z0-9]{20}$/);
  await wait(300);
  assert.ok(!seen.some((l) => l.startsWith("used")), "none is kept before a press");
  await m.locator(".row").click();
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual([(await values(p))[1], await p.locator("#q").inputValue()], [plain, plain]);
  // the app keeps it, before and without the question to save
  await until(() => seen.includes(`used ${plain}`), "kept in the app");
  assert.equal(seen.filter((l) => l.startsWith("used")).length, 1, "and not the one passed over");
  assert.ok(!seen.some((l) => /^(fits|fill)/.test(l)), "nothing of the vault was asked");
  await p.click("button"); await p.waitForURL("**/none*");
  const b = await barUp(p);
  await b.locator(".go").click();
  await until(() => kept().length);
  assert.equal(kept()[0], `keep https://library.test jo@moreno.test ${plain} "library.test" None`);
});

test("changing a password: the old one filled, a new one made", async () => {
  const p = await visit("/change");
  await p.click("#o");
  const m = await menuUp(p); await wait(300);
  await m.locator(".row", { hasText: "Library, Ana" }).click();
  await until(() => p.locator("#o").inputValue(), "the old one");
  assert.deepEqual([await p.locator("#o").inputValue(), (await values(p))[1]], ["made-up-ana", ""]);
  await p.click("#p");
  const n = await menuUp(p); await wait(300);
  await n.locator(".row").click();
  await until(async () => (await values(p))[1], "the new one");
  assert.equal(await p.locator("#o").inputValue(), "made-up-ana");
});

const COVERS = {
  "faded": () => { document.documentElement.style.opacity = "0.05"; },
  "covered": () => { const d = document.createElement("div"); d.popover = "manual"; d.style.cssText = "position:fixed;inset:0;width:100vw;height:100vh;margin:0;pointer-events:none;background:#fff"; document.body.append(d); d.showPopover(); },
  "moved": () => { const h = [...document.documentElement.children].at(-1); setInterval(() => h.style.setProperty("left", `${60 + Math.random() * 300}px`, "important"), 20); },
  "faded itself": () => { [...document.documentElement.children].at(-1).style.setProperty("opacity", "0.02", "important"); },
};
test("covered_menu_takes_no_press", async () => {
  const held = [];
  for (const [how, cover] of Object.entries(COVERS)) {
    const p = await visit("/");
    await p.click("#u");
    const m = await menuUp(p);
    const box = await (await m.frameElement()).boundingBox();
    await p.evaluate(cover);
    await wait(500);
    if (how === "moved") assert.ok(!menuOf(p), "a moved menu is gone");
    for (let i = 0; i < 3; i++) { await p.mouse.click(box.x + 60, box.y + 30); await wait(120); }
    await wait(300);
    if ((await values(p))[1]) held.push(how);
    await p.close();
  }
  assert.deepEqual(held, [], "filled through a menu that was not seen");
});

test("a menu under what went back to full screen takes no press", async () => {
  const p = await visit("/full");
  const now = (id) => p.waitForFunction((id) => document.fullscreenElement?.id === id, id);
  await p.click("#one"); await now("a"); await wait(400); await p.click("#two"); await now("b"); await wait(400);
  await p.evaluate(() => d.showModal());
  await p.click("#u");
  const box = await (await (await menuUp(p)).frameElement()).boundingBox(); await wait(400);
  await p.evaluate(() => { a.className = "through"; return a.requestFullscreen(); }); await now("a"); await wait(300);
  assert.ok(!menuOf(p), "the menu is gone");
  for (let i = 0; i < 3; i++) { await p.mouse.click(box.x + 60, box.y + 30); await wait(120); }
  assert.deepEqual(await values(p), ["", ""]);
});

test("page_learns_no_item, no_secret_before_press", async () => {
  const p = await visit("/");
  await p.evaluate(() => { window.told = []; addEventListener("message", (e) => told.push(e.data)); });
  await p.click("#u"); await menuUp(p);
  const got = await p.evaluate(async (id) => ({
    told, text: document.documentElement.outerHTML, runtime: typeof chrome === "object" && typeof chrome.runtime?.sendMessage,
    fetched: await Promise.all(["manifest.json", "menu.html", "look.css"].map((f) => fetch(`chrome-extension://${id}/${f}`).then(() => f, () => null))),
    roots: [...document.documentElement.children].map((c) => c.shadowRoot).filter(Boolean).length,
  }), ID);
  assert.deepEqual(got.told, []);
  assert.ok(!/Ana|made-up|moreno|chrome-extension/.test(got.text), "nothing of a login in the page");
  assert.equal(got.roots, 0);
  assert.deepEqual(got.fetched, [null, null, null], "no file of ours answers");
  assert.notEqual(got.runtime, "function");
  // the menu in a page's own frame, without the token of one we made
  const w = ctx.serviceWorkers()[0];
  const url = await w.evaluate(() => chrome.runtime.getURL("menu.html"));
  await p.evaluate((u) => { const f = document.createElement("iframe"); f.src = `${u}#guess`; document.body.append(f); }, url);
  await wait(400);
  for (const f of p.frames().filter((f) => f.url().endsWith("#guess"))) assert.equal(await f.locator(".row").count(), 0);
  // nor does the extension keep anything: "what is stored", below, reads it all
});

test("locked, closed, away: said, and nothing filled", async () => {
  const p = await visit("/");
  await say("lock"); seen = [];
  await p.click("#u");
  let m = await menuUp(p); await wait(300);
  assert.match(await m.locator(".note").textContent(), /Commonty is locked/);
  assert.deepEqual(seen, [], "no window comes up by itself");
  await shot(p, "locked");
  await m.locator(".go").click();
  await until(() => seen.includes("unlock window"));
  await say("unlock");
  await m.waitForSelector(".row");
  await p.keyboard.press("Escape");
  await say("close");
  await p.click("#p");
  m = await menuUp(p); await wait(300);
  assert.match(await m.locator(".note").textContent(), /Passwords is closed/);
  await m.locator(".go").click();
  await until(() => seen.includes("passwords window"));
  await say("open");
});

test("the popup", async () => {
  const p = await visit("/");
  const w = ctx.serviceWorkers()[0];
  // as the browser's bar opens it: over the page, whose tab stays the active one
  const [pop] = await Promise.all([ctx.waitForEvent("page"), p.bringToFront().then(() => w.evaluate(() => chrome.tabs.create({ url: "popup.html", active: false })))]);
  await pop.waitForSelector(".row");
  const names = await pop.locator(".name").allTextContents();
  assert.ok(names.includes("Library, Ana") && names.includes("Library, family") && !names.includes("Bank"), String(names));
  if (shots) await pop.screenshot({ path: join(shots, "popup.png") });
  await pop.locator(".row").first().click();
  await until(async () => (await values(p))[1], "filled from the popup");
  assert.deepEqual(await values(p), ["ana.moreno", "made-up-ana"]);
});

test("search in the popup", async () => {
  const p = await visit("/"), w = ctx.serviceWorkers()[0];
  const open = async (over) => { const [pop] = await Promise.all([ctx.waitForEvent("page"), over.bringToFront().then(() => w.evaluate(() => chrome.tabs.create({ url: "popup.html", active: false })))]); await pop.waitForSelector("#find:not([hidden])"); return pop; };
  const names = (pop) => pop.locator(".name").allTextContents();
  const looks = async (pop, text, want) => { await pop.fill("#find", text); await until(async () => String(await names(pop)) === String(want), `${text}: ${want}`); };
  const pop = await open(p);
  assert.equal(await pop.evaluate(() => document.activeElement.id), "find");
  const at = await names(pop);
  seen = [];
  await pop.fill("#find", "b"); await wait(300);
  assert.deepEqual([await names(pop), seen], [at, []], "one letter looks for nothing");
  await looks(pop, "bank", ["Bank"]);
  assert.deepEqual([await pop.locator(".sub").textContent(), await pop.locator(".does").textContent()], ["4471 · bank.test", "Open and fill"]);
  assert.ok(!(await pop.content()).includes("made-up"), "no secret");
  if (shots) await pop.screenshot({ path: join(shots, "search.png") });
  await looks(pop, "nobody", []);
  assert.equal(await pop.locator(".note").textContent(), "Nothing found");
  await looks(pop, "", at);
  // another site's login opens that site and is filled there, not on this one
  await looks(pop, "bank", ["Bank"]);
  seen = [];
  await pop.locator(".row").click();
  // by the browser's own account; what the tabs hold instead is said
  const tabs = () => w.evaluate(() => chrome.tabs.query({}).then((all) => all.map((x) => `${x.url} ${x.status}`)));
  await until(async () => (await tabs()).includes("https://bank.test/ complete"), "the site opened").catch(async (e) => { e.message += `; tabs: ${await tabs()}`; throw e; });
  await until(() => seen.includes("fill https://bank.test bank"), "asked for");
  const there = await until(() => ctx.pages().find((x) => x.url() === "https://bank.test/"));
  await until(async () => (await values(there))[1], "filled there");
  assert.deepEqual([await values(there), await values(p), seen.filter((l) => l.startsWith("fill"))], [["4471", "made-up-bank"], ["", ""], ["fill https://bank.test bank"]]);
  await pop.close();
  // this site's own is filled, by the keyboard alone
  const again = await open(p);
  await again.bringToFront();
  await again.keyboard.type("family");
  await until(async () => String(await names(again)) === "Library, family");
  await again.keyboard.press("Enter");
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["family@moreno.test", "made-up-family"]);
  // locked while it is open: said, and no search left
  const last = await open(p);
  await say("lock");
  await last.fill("#find", "bank");
  await until(async () => /locked/.test(await last.locator(".note").textContent().catch(() => "")), "locked, said");
  assert.equal(await last.locator("#find").isVisible(), false);
  await say("unlock");
  await last.close();
});

const popupOver = async (over) => { const w = ctx.serviceWorkers()[0]; const [pop] = await Promise.all([ctx.waitForEvent("page"), over.bringToFront().then(() => w.evaluate(() => chrome.tabs.create({ url: "popup.html", active: false })))]); await pop.waitForSelector("#find:not([hidden])"); return pop; };
const freshCounts = async () => { await say("lock"); await say("unlock"); };

test("opened_and_filled_only_where_it_is_saved", async () => {
  await freshCounts();
  const p = await visit("/none");
  const go = async (name) => {
    const pop = await popupOver(p);
    await pop.fill("#find", name);
    await pop.locator(".row", { hasText: name }).waitFor();
    seen = [];
    const [tab] = await Promise.all([ctx.waitForEvent("page"), pop.locator(".row", { hasText: name }).click()]);
    await pop.close();
    return tab;
  };
  // at the page it was saved for, whose form comes later
  const slow = await go("Slow");
  // told by the page: a look into it from here counts as a person's press there, and would end the filling
  await until(() => told && seen.includes("fill https://slow.test slow"), "asked for and filled");
  await until(async () => (await values(slow))[1], "filled");
  assert.deepEqual([slow.url(), await values(slow)], ["https://slow.test/slow", ["sol", "made-up-slow"]]);
  // a person who has begun there goes on alone
  const mine = await go("Slow");
  await mine.waitForSelector("[type=search]"); await mine.click("[type=search]");
  await mine.waitForSelector("#u"); await wait(1500);
  assert.deepEqual([await values(mine), seen.filter((l) => l.startsWith("fill"))], [["", ""], []]);
  // a saved address that now leads to another site: that one gets nothing
  const moved = await go("Moved");
  await until(() => seen.includes("fill https://evil.test moved"), "the app is told where it really is");
  await wait(500);
  assert.deepEqual([moved.url(), await values(moved)], ["https://evil.test/", ["", ""]]);
  // and opened by hand, nothing is filled
  seen = [];
  const hand = await visit("/slow", "slow.test"); await wait(2000);
  assert.deepEqual([await values(hand), seen], [["", ""], []]);
});

test("a new login typed in the popup", async () => {
  await freshCounts();
  const p = await visit("/", "shop.test"), pop = await popupOver(p);
  seen = [];
  await pop.click("#login");
  assert.equal(await pop.locator("#site").textContent(), "shop.test");
  await pop.click("#save");
  assert.match(await pop.locator("#why").textContent(), /^Type a password/);
  await until(() => pop.locator("#folder").isVisible(), "the person's folders");
  assert.deepEqual(await pop.locator("#folder option").allTextContents(), ["None", "Family", "House"]);
  await pop.locator("#folder").selectOption({ label: "House" });
  await pop.fill("#user", "nia"); await pop.click("#strong");
  await until(async () => (await pop.locator("#secret").inputValue()).length === 20, "one made");
  const strong = await pop.locator("#secret").inputValue();
  assert.equal(await pop.locator("#why").textContent(), "", "what it said is done");
  if (shots) await pop.screenshot({ path: join(shots, "popup-new.png"), clip: { x: 0, y: 0, width: 400, height: 400 } });
  assert.deepEqual(kept(), [], "nothing is saved before the press");
  await pop.click("#save");
  await until(() => kept().length, "saved");
  assert.equal(kept()[0], `keep https://shop.test nia ${strong} "shop.test" None`);
  assert.ok(seen.includes('in folder "f2"'), "in the one picked");
  await until(async () => await pop.locator("#add").isHidden() && (await pop.locator("#told").textContent()) === "Login saved", "said");
  assert.equal(await pop.locator("#secret").inputValue(), "", "nothing left in the form");
  // one that is there is not written over, nor twice
  await p.goto("https://library.test/");
  const two = await popupOver(p);
  for (const [password, says] of [["made-up-ana", /user name already\. Look at it/], ["made-up-other", /user name already\. Change it/]]) {
    if (await two.locator("#add").isHidden()) await two.click("#login");
    await two.fill("#user", "ana.moreno"); await two.fill("#secret", password); await two.locator("#secret").press("Enter");
    await until(async () => says.test(await two.locator("#why").textContent()), String(says));
  }
  // one that asks for the PIN: never that this password is saved, and what was typed stays
  await p.goto("https://safe.test/");
  const safe = await popupOver(p);
  await safe.click("#login"); await safe.fill("#user", "sam"); await safe.fill("#secret", "made-up-changed"); await safe.click("#save");
  await until(async () => (await safe.locator("#why").textContent()) === "There is a login for this user name already. Look at it in Commonty", "where to look");
  assert.equal(await safe.locator("#secret").inputValue(), "made-up-changed");
  await safe.close();
  assert.equal(kept().length, 1);
  // over no site there is none to save for
  const none = await ctx.newPage(); await none.goto("about:blank");
  const three = await popupOver(none);
  assert.ok(await three.locator("#login").isHidden());
  for (const x of [pop, two, three, none, p]) await x.close();
});

test("a password pasted on another site", async () => {
  await freshCounts();
  await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
  const paste = async (p, text, sel = "#p") => {
    await p.bringToFront(); await p.focus(sel); // the clipboard is for a page that has the focus
    await p.evaluate((t) => navigator.clipboard.writeText(t), text);
    await p.keyboard.press("ControlOrMeta+v");
  };
  const asked = () => seen.filter((l) => l.startsWith("elsewhere"));
  const none = async (p, why) => { await wait(500); assert.ok(!p.frames().some((f) => f.url().includes("keep.html")), why); };
  seen = [];
  const p = await visit("/", "evil.test");
  await paste(p, "made-up-bank");
  let bar = await barUp(p);
  assert.deepEqual(await bar.locator("p").allTextContents(), ["This password is saved for bank.test (Bank).", "This page is evil.test."]);
  assert.ok(!(await bar.content()).includes("made-up-bank"), "the password is not in it");
  await shot(p, "pasted", 580);
  assert.deepEqual(await values(p), ["", "made-up-bank"], "the page's own until the press");
  await wait(400); await bar.locator(".go").click();
  await until(async () => (await values(p))[1] === "", "taken out");
  assert.match(await bar.locator("p").textContent(), /^Taken out/);
  await bar.locator("button").click(); await none(p, "closed");
  // left as it is
  await paste(p, "made-up-bank"); bar = await barUp(p); await wait(400);
  await bar.locator("button", { hasText: "Leave it" }).click(); await none(p, "left");
  assert.equal((await values(p))[1], "made-up-bank");
  // its own site, one kept nowhere, one that asks for the PIN: no word; in another field, or by a script: not even asked
  await p.goto("https://library.test/"); await paste(p, "made-up-ana"); await none(p, "its own site");
  await p.goto("https://evil.test/"); await paste(p, "made-up-nowhere"); await none(p, "kept nowhere");
  await paste(p, "made-up-safe"); await none(p, "one that asks for the PIN");
  const before = asked().length;
  await paste(p, "made-up-bank", "#u");
  await p.evaluate(() => { const d = new DataTransfer(); d.setData("text/plain", "made-up-bank"); document.querySelector("#p").dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, composed: true })); });
  await none(p, "not a person's paste of a password");
  assert.equal(asked().length, before);
  assert.ok(!seen.some((l) => l.includes("made-up")), "nor is a password told to anyone but the app");
  // locked: nothing comes up of it
  await say("lock"); await paste(p, "made-up-bank"); await none(p, "locked"); assert.ok(!seen.includes("unlock window")); await say("unlock");
  // turned off in the settings
  const pop = await popupOver(p); await pop.click("#settings"); await until(() => pop.locator("#kinds input[value=paste]").isChecked()); await pop.locator("#kinds input[value=paste]").uncheck();
  const w = ctx.serviceWorkers()[0];
  await until(() => w.evaluate(() => chrome.storage.local.get().then((s) => s.notKinds?.includes("paste"))), "kept");
  const now = asked().length;
  await paste(p, "made-up-bank"); await none(p, "turned off"); assert.equal(asked().length, now);
  await w.evaluate(() => chrome.storage.local.remove("notKinds"));
  await pop.close(); await p.close();
});

test("a code's QR picture, from the popup", async () => {
  await freshCounts();
  const add = (pop) => pop.locator(".login", { hasText: "family" }).locator(".parts button", { hasText: "Add a code from this page" });
  const look = async (p) => {
    const pop = await popupOver(p);
    await pop.locator(".login", { hasText: "family" }).locator(".copies").click();
    await add(pop).click();
    await pop.locator(".own").waitFor();
    return pop;
  };
  // from another site, an address that is no code's, one nobody sees, none at all: said, and nothing kept
  for (const path of ["/qr-other", "/qr-link", "/qr-unseen", "/none"]) {
    seen = [];
    const p = await visit(path), pop = await look(p);
    assert.match(await pop.locator(".own").textContent(), /^No QR code that can be read here\. Type the code's key in Commonty instead/, path);
    assert.equal(await pop.locator(".own .go").count(), 0);
    await pop.close(); await p.close();
  }
  // whose it is comes before it is kept, and the key never into the popup
  for (const path of ["/qr-svg", "/qr-canvas", "/qr"]) {
    seen = [];
    const p = await visit(path), pop = await look(p);
    assert.deepEqual(await pop.locator(".own .words span").allTextContents(), ["Shop", "ana@shop.example"], path);
    assert.ok(!(await pop.content()).includes("GEZDGNBV") && !seen.some((l) => l.startsWith("codes kept")), path);
    if (path !== "/qr") { await pop.close(); await p.close(); continue; }
    if (shots) await pop.screenshot({ path: join(shots, "qr.png") });
    // the page changes its picture meanwhile: the one that was shown is kept
    await p.evaluate(() => { document.querySelector("img").src = "/link.png"; });
    await pop.locator(".own .go").click();
    await until(async () => (await pop.locator("#told").textContent()) === "One-time codes added", "added");
    assert.deepEqual(seen.filter((l) => l.startsWith("codes kept")), ["codes kept otpauth://totp/Shop:ana%40shop.example?secret=GEZDGNBVGY3TQOJQ&issuer=Shop"]);
    // it has codes now: they are copied, and not written over
    await pop.locator(".login", { hasText: "family" }).locator(".copies").click();
    const parts = pop.locator(".login", { hasText: "family" }).locator(".parts button");
    assert.deepEqual(await parts.allTextContents(), ["User name", "Password", "One-time code"]);
    await pop.close(); await p.close();
  }
  await say("codes gone");
});

test("copied from the popup", async () => {
  await freshCounts();
  await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
  const p = await visit("/");
  let pop = await popupOver(p);
  await pop.bringToFront();
  const take = async (name, part) => {
    const l = pop.locator(".login", { hasText: name });
    if (!await l.locator(".parts").isVisible()) await l.locator(".copies").click();
    await l.locator(".parts button", { hasText: part }).click();
    await until(async () => (await pop.locator("#told").textContent()) === `${part} copied`, `${part} copied`);
    return pop.evaluate(() => navigator.clipboard.readText());
  };
  // a secret is copied by the app, which can take it away again: the browser never has it
  const byApp = async (name, part) => {
    seen = [];
    assert.equal(await take(name, part), "ana.moreno", "the browser's own copy is the user name still");
    const said = seen.filter((l) => l.startsWith("copied "));
    assert.equal(said.length, 1);
    return said[0].slice(7);
  };
  seen = [];
  assert.equal(await take("Library, Ana", "User name"), "ana.moreno");
  assert.deepEqual(seen, [], "the app is not asked for what is shown");
  assert.equal(await byApp("Library, Ana", "Password"), "made-up-ana");
  assert.equal(await byApp("Library, Ana", "One-time code"), "287082");
  if (shots) await pop.screenshot({ path: join(shots, "copy.png") });
  assert.ok(!(await pop.content()).includes("made-up"), "no password in the popup's page");
  assert.equal(await pop.locator(".login", { hasText: "family" }).locator(".parts button").allTextContents().then((t) => t.join()), "User name,Password,Add a code from this page", "no code where there is none");
  // its note and own fields after a press, as text; a hidden one by its name alone, copied by the app
  assert.ok(!(await pop.content()).includes("L-2041"), "nothing of them before the press");
  await pop.locator(".login", { hasText: "Library, Ana" }).locator(".parts button", { hasText: "Notes and fields" }).click();
  const own = pop.locator(".own");
  await own.waitFor();
  assert.deepEqual(await own.locator(".said").allTextContents(), ["L-2041", "Hidden", "Card at the desk\n<b>second floor</b>"]);
  assert.deepEqual(await own.locator(".sub").allTextContents(), ["Member", "Desk PIN"], "no empty field");
  if (shots) await pop.screenshot({ path: join(shots, "more.png") });
  seen = [];
  await own.locator("button", { hasText: "Copy" }).nth(1).click();
  await until(async () => (await pop.locator("#told").textContent()) === "Field copied", "the field copied");
  assert.deepEqual(seen.filter((l) => l.startsWith("copied ")), ["copied made-up-desk"]);
  assert.ok(!(await pop.content()).includes("made-up"), "no hidden field in the popup's page");
  assert.equal(await pop.locator(".login", { hasText: "family" }).locator("button", { hasText: "Notes" }).count(), 0, "not offered where there are none");
  // one of another site, by its own; nothing is filled or opened
  await pop.fill("#find", "bank"); await pop.locator(".row", { hasText: "Bank" }).waitFor();
  const tabs = ctx.pages().length;
  assert.equal(await byApp("Bank", "Password"), "made-up-bank");
  assert.deepEqual([await values(p), ctx.pages().length], [["", ""], tabs]);
  // one that asks for the PIN is copied in the app alone
  await pop.fill("#find", "safe"); await pop.locator(".row", { hasText: "Safe" }).waitFor();
  await pop.locator(".copies").click();
  assert.deepEqual(await pop.locator(".parts button").allTextContents(), ["User name", "Password in Commonty"]);
  // locked meanwhile: said, and no window comes up by itself
  await pop.fill("#find", "bank"); await pop.locator(".row", { hasText: "Bank" }).waitFor();
  await say("lock");
  await pop.locator(".copies").click(); await pop.locator(".parts button", { hasText: "Password" }).click();
  await until(async () => /locked/.test(await pop.locator(".note").textContent().catch(() => "")), "locked, said");
  assert.ok(!seen.includes("unlock window"));
  await say("unlock");
  // Passwords closed in the app, and a desktop where only the window in front may copy: said too
  await pop.close(); pop = await popupOver(p); await pop.bringToFront();
  const press = async () => { const l = pop.locator(".login", { hasText: "Library, Ana" }); await l.locator(".copies").click(); await l.locator(".parts button", { hasText: "Password" }).click(); };
  seen = [];
  await say("behind"); await press();
  await until(async () => (await pop.locator("#told").textContent()) === "This desktop lets only the window in front copy. Copy it in Commonty", "said");
  assert.ok(!seen.some((l) => l.startsWith("copied ")));
  await say("in front"); await say("close"); await pop.locator(".login", { hasText: "Library, Ana" }).locator(".parts button", { hasText: "Password" }).click();
  await until(async () => (await pop.locator(".note").count()) === 1, "closed, said");
  await say("open");
});

test("copied by a key in the popup", async () => {
  await freshCounts();
  await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
  const p = await visit("/"), pop = await popupOver(p);
  await pop.bringToFront(); await pop.locator(".row").first().waitFor();
  const told = (words) => until(async () => (await pop.locator("#told").textContent()) === words, words);
  const copies = () => seen.filter((l) => l.startsWith("copied "));
  const chosen = async (name) => { await pop.locator(".row", { hasText: name }).focus(); seen = []; };
  await chosen("Library, Ana");
  await pop.keyboard.press("u"); await told("User name copied");
  assert.equal(await pop.evaluate(() => navigator.clipboard.readText()), "ana.moreno");
  await pop.keyboard.press("c"); await told("Password copied");
  await pop.keyboard.press("Shift+T"); await told("One-time code copied");
  assert.deepEqual(copies(), ["copied made-up-ana", "copied 287082"], "by the app, each once");
  assert.ok(!(await pop.content()).includes("made-up"), "no password in the popup's page");
  // the letter's place where the keyboard has another alphabet
  seen = [];
  const cdp = await ctx.newCDPSession(pop);
  for (const type of ["keyDown", "keyUp"]) await cdp.send("Input.dispatchKeyEvent", { type, key: "с", code: "KeyC", windowsVirtualKeyCode: 67 });
  await until(() => copies().length === 1, "by its place");
  // not with another key held, not from a script, not where words are typed
  await chosen("Library, Ana");
  for (const k of ["Control+c", "Alt+c", "x"]) await pop.keyboard.press(k);
  await pop.evaluate(() => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "c", code: "KeyC", bubbles: true })));
  await pop.focus("#find"); await pop.keyboard.type("cut");
  await wait(400);
  assert.deepEqual([copies(), await pop.inputValue("#find")], [[], "cut"]);
  await pop.fill("#find", ""); await pop.locator(".row", { hasText: "family" }).waitFor();
  await chosen("family");
  await pop.keyboard.press("t"); await told("No one-time code to copy here");
  await pop.fill("#find", "safe"); await pop.locator(".row", { hasText: "Safe" }).waitFor();
  await chosen("Safe");
  await pop.keyboard.press("c"); await told("This login asks for your PIN. Copy it in Commonty");
  assert.deepEqual(copies(), []);
  // the settings say what stays on the clipboard, and take no such key
  await pop.click("#settings"); await pop.locator("#copying").scrollIntoViewIfNeeded();
  if (shots) await pop.screenshot({ path: join(shots, "popup-settings.png"), fullPage: true });
  assert.match(await pop.locator("#copying").textContent(), /after 90 seconds.*A user name stays/);
  await pop.keyboard.press("c"); await wait(200);
  assert.deepEqual(copies(), []);
});

test("the code after a login comes up by itself", async () => {
  await freshCounts();
  const login = async (path, name) => {
    const p = await visit(path);
    await p.click("#u");
    const m = await menuUp(p); await wait(300);
    await m.locator(".row", { hasText: name }).click();
    await until(async () => (await values(p))[1], "filled");
    await p.click("button");
    await p.waitForSelector("#c");
    return p;
  };
  // on the next page, and in the same one
  for (const path of ["/step", "/stay"]) {
    const p = await login(path, "Library, Ana");
    const m = await menuUp(p); await wait(300);
    assert.deepEqual(await m.locator(".name").allTextContents(), ["Library, Ana"]);
    assert.equal(await p.inputValue("#c"), "", "not before a press");
    await shot(p, "next-code");
    await m.locator(".row").click();
    await until(() => p.inputValue("#c"), "the code");
    assert.equal(await p.inputValue("#c"), "287082");
    await wait(1200); assert.ok(!menuOf(p), "once");
  }
  // sent away with Escape: not again
  const p = await login("/step", "Library, Ana");
  await menuUp(p); await p.keyboard.press("Escape"); await wait(1200); assert.ok(!menuOf(p));
  // a login without codes, and a page nobody signed in on
  const q = await login("/step", "Library, family"); await wait(1200); assert.ok(!menuOf(q));
  const r = await visit("/code"); await wait(1200); assert.ok(!menuOf(r));
});

// the switch in the popup's settings, by a person's press
const setSignIn = async (on) => {
  const p = await visit("/none"), pop = await popupOver(p);
  await pop.click("#settings");
  assert.equal(await until(() => pop.locator("#signin").isVisible()), true);
  await wait(100);
  assert.equal(await pop.locator("#signin").isChecked(), !on, "as it was left");
  await pop.locator("#signin").setChecked(on);
  if (on && shots) await pop.screenshot({ path: join(shots, "settings.png") });
  await until(async () => (await ctx.serviceWorkers()[0].evaluate(() => chrome.storage.local.get().then((s) => s.signIn === true))) === on, "kept");
  await pop.close(); await p.close();
};
const chooses = async (p, name = "Library, Ana", field = "#u") => { await p.click(field); const m = await menuUp(p); await wait(300); await m.locator(".row", { hasText: name }).click(); };

test("signs in by itself only once that is chosen", async () => {
  await freshCounts();
  // off until it is chosen
  const off = await visit("/go");
  await chooses(off); await until(async () => (await values(off))[1], "filled"); await wait(1000);
  assert.ok(off.url().endsWith("/go"), "left to the person");
  await setSignIn(true);
  // one button; and the right one of several, once the page lets it be pressed
  for (const path of ["/go", "/in"]) {
    const p = await visit(path);
    await chooses(p);
    await until(() => new URL(p.url()).pathname === "/none", `signed in on ${path}`);
    assert.match(new URL(p.url()).search, /^\?username=ana\.moreno&password=made-up-ana(&go=)?$/, "by its own button");
  }
  // something more to write, or two buttons that could be meant: filled, and left
  for (const path of ["/more", "/two-ways"]) {
    const p = await visit(path);
    await chooses(p); await until(async () => (await values(p))[1], "filled"); await wait(2000);
    assert.ok(p.url().endsWith(path), `left on ${path}`);
  }
  // a made password is never sent by itself
  const join = await visit("/join");
  await join.click("#p"); const m = await menuUp(join); await wait(300); await m.locator(".row").click();
  await until(async () => (await values(join))[1], "made"); await wait(1000);
  assert.ok(join.url().endsWith("/join"));
  // opened from the popup: filled and signed in, and its code offered next
  const p = await visit("/step");
  await chooses(p);
  await p.waitForSelector("#c"); await menuUp(p);
  assert.equal(await p.inputValue("#c"), "");
  await setSignIn(false);
  const after = await visit("/go");
  await chooses(after); await until(async () => (await values(after))[1], "filled"); await wait(1000);
  assert.ok(after.url().endsWith("/go"), "off again");
});

test("not on this site", async () => {
  await freshCounts();
  const p = await visit("/");
  await p.click("#u");
  let m = await menuUp(p); await wait(300);
  await shot(p, "never");
  await m.locator("button", { hasText: "Not on this site" }).click();
  await until(() => !menuOf(p), "gone");
  // nothing by itself any more: not the menu, not the question to save; the app is not asked
  seen = [];
  await p.click("#p"); await noMenu(p);
  const q = await visit("/go");
  await q.fill("#u", "nora"); await q.fill("#p", "made-up-nora"); await q.click("button"); await wait(1000);
  assert.ok(!barOf(q)); assert.deepEqual(seen, []);
  // another site is as before, and here what a person asks for still comes
  const other = await visit("/", "bank.test"); await other.click("#u"); await menuUp(other); await other.keyboard.press("Escape");
  await p.bringToFront(); await choose(p, "#u", "login"); m = await menuUp(p); assert.ok(await m.locator(".row").count()); await p.keyboard.press("Escape");
  // from the question to save, on a second site
  const r = await visit("/go", "shop.test");
  await r.fill("#u", "sue"); await r.fill("#p", "made-up-sue"); await r.click("button");
  const b = await barUp(r); await shot(r, "never-save", 200);
  await b.locator("button", { hasText: "Not on this site" }).click(); await until(() => !barOf(r), "gone");
  const w = ctx.serviceWorkers()[0], kept = () => w.evaluate(() => chrome.storage.local.get());
  assert.deepEqual(await kept(), { notOn: ["library.test", "shop.test"] }, "the names of the sites alone");
  // taken back in the popup: this site, and one of the others
  const pop = await popupOver(p);
  assert.ok(await pop.locator(".row").count(), "the popup fills there all the same");
  await pop.click("#settings"); await until(() => pop.locator("#sites button").count());
  if (shots) await pop.screenshot({ path: join(shots, "settings-sites.png") });
  assert.equal(await pop.locator("#here").isChecked(), false);
  await pop.locator("#here").check();
  await pop.locator("#sites button").click();
  await until(async () => !Object.keys(await kept()).length, "nothing kept");
  await pop.close();
  await p.click("#p"); await menuUp(p);
});

// kinds turned off, or on again, in the popup's settings
const offers = async (on, ...kinds) => {
  const p = await visit("/none"), pop = await popupOver(p);
  await pop.click("#settings"); await until(() => pop.locator("#kinds").isVisible()); await wait(100);
  for (const k of kinds) await pop.locator(`#kinds input[value=${k}]`).setChecked(on);
  if (!on && shots) await pop.screenshot({ path: join(shots, "settings-kinds.png") });
  await until(() => ctx.serviceWorkers()[0].evaluate(([on, kinds]) => chrome.storage.local.get().then((s) => kinds.every((k) => (s.notKinds ?? []).includes(k) !== on)), [on, kinds]), "kept");
  await pop.close(); await p.close();
};

test("only the kinds that are wanted", async () => {
  await freshCounts();
  const all = ["login", "passkey", "new", "card", "address", "save"];
  await offers(false, ...all); seen = [];
  // nothing comes by itself, and the app is not asked
  const p = await visit("/"); await browsers(p);
  await p.click("#u"); await noMenu(p);
  const join1 = await visit("/join"); await join1.click("#p"); await noMenu(join1);
  const shop = await visit("/card", "shop.test"); await shop.locator("input").first().click(); await noMenu(shop);
  const home = await visit("/address", "shop.test"); await home.locator("input").first().click(); await noMenu(home);
  await wants(p); await wait(1200); assert.ok(!askOf(p), "the browser's own for a passkey");
  await makes(p); await wait(1200); assert.ok(!askOf(p));
  const s = await visit("/go"); await s.fill("#u", "new.one"); await s.fill("#p", "made-up-9"); await s.press("#p", "Enter"); await wait(900);
  assert.ok(!s.frames().some((f) => f.url().includes("keep.html")), "no question to save");
  assert.deepEqual(seen, []);
  // passkeys alone: only those in the menu
  await offers(true, "passkey");
  const q = await visit("/"); await browsers(q); await waits(q); await q.click("#u"); let m = await menuUp(q);
  assert.ok((await m.locator(".row .sub").allTextContents()).every((t) => t.startsWith("Passkey")));
  // logins alone: none of those
  await offers(true, "login"); await offers(false, "passkey");
  const r = await visit("/"); await browsers(r); await waits(r); await r.click("#u"); m = await menuUp(r);
  assert.ok(!(await m.locator(".row .sub").allTextContents()).some((t) => t.startsWith("Passkey")));
  await offers(true, ...all);
  assert.deepEqual(await ctx.serviceWorkers()[0].evaluate(() => chrome.storage.local.get().then((s) => s.notKinds)), undefined, "nothing left of it");
  await join1.reload(); await wait(300); await join1.click("#p"); await menuUp(join1);
});

// a kind that is not wanted is not offered after an unlock either
test("only the kinds that are wanted, locked and then unlocked", async () => {
  await freshCounts();
  const opened = async (over = {}) => {
    await say("lock");
    const p = await visit("/"); await browsers(p); await waits(p, over); await p.click("#u");
    const m = await menuUp(p); await wait(300); // (no press is taken before)
    assert.match(await m.locator(".note").textContent(), /Commonty is locked/);
    seen = []; await m.locator(".go").click(); await until(() => seen.includes("unlock window"), "asked");
    await say("unlock");
    return [p, m];
  };
  const rows = async (m) => { await m.waitForSelector(".row"); return m.locator(".row .sub").allTextContents(); };
  await offers(false, "passkey", "new", "card", "address");
  assert.ok(!(await rows((await opened())[1])).some((t) => t.startsWith("Passkey")), "no passkey");
  // locked, a field for none of the kinds that are wanted: nothing
  await say("lock");
  const join1 = await visit("/join"); await join1.click("#p"); await noMenu(join1);
  const shop = await visit("/card", "shop.test"); await shop.locator("input").first().click(); await noMenu(shop);
  await say("unlock");
  // passkeys alone
  await offers(true, "passkey"); await offers(false, "login");
  assert.ok((await rows((await opened())[1])).every((t) => t.startsWith("Passkey")), "passkeys alone");
  // switched off while the menu waits for the unlock
  await say("lock");
  const p = await visit("/"); await browsers(p); await waits(p); await p.click("#u");
  const m = await menuUp(p); await wait(300);
  await ctx.serviceWorkers()[0].evaluate(() => chosen.offer("passkey", false));
  await m.locator(".go").click(); await until(() => !menuOf(p), "gone");
  await say("unlock");
  await offers(true, "login", "passkey", "new", "card", "address");
});

// a right-click is the person asking: on a site to be left alone the menu has
// its passkeys too. A kind turned off stays off, and is not asked for
test("a right-click where little is wanted", async () => {
  await freshCounts();
  const w = ctx.serviceWorkers()[0], subs = (m) => m.locator(".row .sub").allTextContents();
  const opened = async (as = "login") => { const p = await visit("/"); await browsers(p); await waits(p); seen = []; await choose(p, "#u", as); return [p, await menuUp(p)]; };
  await w.evaluate(() => chosen.notOn("library.test", true));
  let [p, m] = await opened();
  let all = await subs(m);
  assert.ok(all.some((t) => t.startsWith("Passkey")) && all.some((t) => !t.startsWith("Passkey")), "both, on a site left alone");
  await w.evaluate(() => chosen.offer("passkey", false));
  [p, m] = await opened(); all = await subs(m);
  assert.ok(all.length && !all.some((t) => t.startsWith("Passkey")), "no passkeys once they are off");
  await w.evaluate(() => chosen.offer("login", false));
  [p, m] = await opened();
  assert.match(await m.locator(".note").textContent(), /Turned off/); assert.deepEqual(seen, [], "the app was not asked");
  // logins off, passkeys on: only those are asked for, locked too
  await w.evaluate(() => Promise.resolve(chosen.offer("passkey", true)).then(() => chosen.notOn("library.test", false)));
  for (const how of ["by itself", "by a right-click", "after an unlock"]) {
    if (how === "after an unlock") await say("lock");
    if (how === "by a right-click") [p, m] = await opened();
    else { p = await visit("/"); await browsers(p); await waits(p); seen = []; await p.click("#u"); m = await menuUp(p); }
    if (how === "after an unlock") { await wait(300); await m.locator(".go").click(); await until(() => seen.includes("unlock window"), "asked"); await say("unlock"); await m.waitForSelector(".row"); }
    all = await subs(m);
    assert.ok(all.length && all.every((t) => t.startsWith("Passkey")), how);
    assert.ok(!seen.some((l) => l.startsWith("fits")), `the logins were asked for ${how}`);
  }
  await w.evaluate(() => chosen.offer("login", true));
});

test("a new password from the popup", async () => {
  const p = await visit("/join"), w = ctx.serviceWorkers()[0];
  const open = async (over) => { const [pop] = await Promise.all([ctx.waitForEvent("page"), over.bringToFront().then(() => w.evaluate(() => chrome.tabs.create({ url: "popup.html", active: false })))]); await pop.waitForSelector("#new"); await pop.click("#new"); await until(() => pop.locator("#pw").textContent(), "made"); return pop; };
  const pop = await open(p);
  const pw = () => pop.locator("#pw").textContent();
  // changed and then shown: the password that `want` asks for
  const shows = async (want) => until(async () => want.test(await pw()) && pw(), `${want}`);
  await shows(/^[!-~]{20}$/);
  assert.equal(await pop.locator("#find").isVisible() || await pop.locator("#list").isVisible(), false);
  if (shots) await pop.screenshot({ path: join(shots, "generator.png") });
  seen = [];
  await pop.uncheck("#symbols"); await shows(/^[A-Za-z0-9]{20}$/);
  await pop.uncheck("#digits"); await shows(/^[A-Za-z]{20}$/);
  await pop.focus("#length"); await pop.keyboard.press("End");
  const long = await shows(/^[A-Za-z]{64}$/);
  await pop.click("#another");
  const next = await until(async () => { const t = await pw(); return t !== long && t; }, "another");
  await wait(200);
  assert.ok(!seen.some((l) => l.startsWith("used")), "none is kept before it is taken");
  // put into both fields, and kept in the app
  await pop.click("#put");
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual([(await values(p))[1], await p.locator("#q").inputValue()], [next, next]);
  await until(() => seen.includes(`used ${next}`), "kept in the app");
  // over a login there is no field for one: only copied
  const q = await visit("/"), other = await open(q);
  await until(() => other.locator("#pw").textContent());
  assert.equal(await other.locator("#put").isVisible(), false);
  await ctx.grantPermissions(["clipboard-read", "clipboard-write"]);
  await other.bringToFront();
  await other.click("#copy");
  await until(async () => (await other.locator("#said").textContent()) === "Copied");
  const copied = await other.locator("#pw").textContent();
  await until(() => seen.includes(`used ${copied}`) && seen.includes(`copied ${copied}`), "kept in the app, and copied by it");
  assert.deepEqual(await values(q), ["", ""], "nothing in the login");
  await other.click("#new");
  assert.ok(await other.locator("#find").isVisible() && await other.locator(".row").count());
  // of words, five to begin with; the other kind has its own length again
  await other.click("#new"); await until(() => other.locator("#pw").textContent());
  const now = () => other.locator("#pw").textContent(), turns = (want) => until(async () => want.test(await now()), `${want}`);
  await other.uncheck("#digits");
  await other.check("#words"); await turns(/^[a-z]+(-[a-z]+){4,9}$/);
  assert.deepEqual([await other.locator("#long").textContent(), await other.locator("#symbols").isVisible()], ["5", false]);
  await other.check("#digits"); await turns(/^(?=.*[2-9])[A-Z][a-z2-9]*(-[a-z2-9]+){4,9}$/);
  if (shots) await other.screenshot({ path: join(shots, "words.png") });
  await other.focus("#length"); await other.keyboard.press("End"); await turns(/^[A-Z][a-z2-9]*(-[a-z2-9]+){7,15}$/);
  await wait(200);
  const eight = await now();
  await other.click("#copy");
  await until(() => seen.includes(`used ${eight}`) && seen.includes(`copied ${eight}`), "words are kept and copied too");
  await other.uncheck("#words"); await turns(/^[!-~]{20}$/);
  // locked while it is open
  await say("lock");
  await other.click("#another");
  await until(async () => /locked/.test(await other.locator(".note").textContent().catch(() => "")), "locked, said");
  assert.equal(await other.locator("#pw").textContent(), "");
  await say("unlock");
  await other.close();
});

// a right-click's menu is the browser's own window, out of a test's reach:
// the choice is told to the worker as the browser tells it
const choose = async (p, field, id, frame) => {
  await (frame ?? p).locator(field).click({ button: "right" });
  await p.keyboard.press("Escape");
  await ctx.serviceWorkers()[0].evaluate(async ([id, frames]) => {
    const [tab] = await chrome.tabs.query({ active: true, lastFocusedWindow: true });
    const all = await chrome.scripting.executeScript({ target: { tabId: tab.id, allFrames: true }, func: () => window === top });
    chrome.contextMenus.onClicked.dispatch({ menuItemId: id, editable: true, frameId: frames ? all.find((f) => !f.result).frameId : 0 }, tab);
  }, [id, Boolean(frame)]);
};
test("the right-click menu", async () => {
  // another person's minute: the tests above sent more logins here than one does
  await say("lock"); await say("unlock");
  const w = ctx.serviceWorkers()[0];
  for (const id of ["login", "new", "save"]) await w.evaluate((id) => chrome.contextMenus.update(id, {}), id); // there, or this fails
  // a form the finder misses: nothing by itself, a login by hand
  const p = await visit("/odd");
  await p.click("#p"); await noMenu(p);
  seen = [];
  await choose(p, "#p", "login");
  let m = await menuUp(p); await wait(300);
  assert.deepEqual(await values(p), ["", ""], "nothing before a press");
  await shot(p, "right-click");
  await m.locator(".row", { hasText: "Library, Ana" }).click();
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["ana.moreno", "made-up-ana"]);
  // known as it is: said, and gone by itself
  await choose(p, "#p", "save");
  await until(async () => /for this user name already\. Look at it/.test(await barOf(p)?.locator(".note").textContent({ timeout: 500 }).catch(() => "") ?? ""), "already saved, said");
  await wait(1500); await until(() => !barOf(p), "the note gone"); // it stays four seconds, to be read
  // one that asks for the PIN, with another password: the same words, and nothing of it being saved
  const q = await visit("/", "safe.test"); await type(q, "sam", "made-up-changed");
  await choose(q, "#p", "save");
  await until(async () => /for this user name already\. Look at it/.test(await barOf(q)?.locator(".note").textContent({ timeout: 500 }).catch(() => "") ?? ""), "where to look, said");
  await q.close(); await p.bringToFront();
  // from the user name's field too, and only after a press
  await type(p, "ria", "made-up-ria");
  seen = [];
  await choose(p, "#u", "save");
  let b = await barUp(p);
  assert.ok(!(await b.content()).includes("made-up"), "the question never has the password");
  assert.deepEqual(kept(), []);
  await b.locator(".go").click();
  await until(() => kept().length);
  assert.equal(kept()[0], 'keep https://library.test ria made-up-ria "library.test" None');
  await until(() => !barOf(p));
  // nothing typed
  await p.reload(); await wait(300);
  await choose(p, "#u", "save");
  b = await barUp(p);
  assert.match(await b.locator("#list").textContent(), /Not saved.*No password is typed in here/);
  await b.locator(".quiet", { hasText: "Not now" }).click(); await until(() => !barOf(p));
  // a new password in the field chosen, and nowhere else
  await choose(p, "#p", "new");
  m = await menuUp(p); await wait(300);
  const made = await m.locator(".made").textContent();
  await m.locator(".row").click();
  await until(async () => (await values(p))[1], "filled");
  assert.deepEqual(await values(p), ["", made]);
  // a login in a field that takes a new password by itself
  const j = await visit("/join");
  await choose(j, "#p", "login");
  m = await menuUp(j); await wait(300);
  await m.locator(".row", { hasText: "Library, Ana" }).click();
  await until(async () => (await values(j))[1], "filled");
  assert.deepEqual([...await values(j), await j.locator("#q").inputValue()], ["ana.moreno", "made-up-ana", ""]);
});

test("a_right_click_opens_no_other_site", async () => {
  const p = await visit("/odd", "evil.test");
  seen = [];
  await choose(p, "#p", "login");
  const m = await menuUp(p);
  assert.equal(await m.locator("#list").textContent(), "No login saved for this site");
  assert.deepEqual(await values(p), ["", ""]);
  // in a frame of another site: neither filled nor read
  const q = await visit("/foreign", "evil.test"), f = q.frameLocator("#f");
  await f.locator("#u").fill("una"); await f.locator("#p").fill("made-up-una");
  seen = [];
  await choose(q, "#p", "login", f); await noMenu(q);
  await choose(q, "#p", "save", f);
  const b = await barUp(q);
  assert.match(await b.locator("#list").textContent(), /No password is typed in here/);
  assert.ok(!seen.some((l) => /^(fill|known|keep)/.test(l)), JSON.stringify(seen));
});

test("a site without encryption is pressed twice", async () => {
  const p = await visit("/", "http://plain.test");
  await p.click("#u");
  const m = await menuUp(p); await wait(300);
  assert.equal(await m.locator(".sub").first().textContent(), "Not encrypted");
  await m.locator(".row").first().click(); await wait(300);
  assert.deepEqual(await values(p), ["", ""], "one press only says so");
  assert.equal(await m.locator(".sub").first().textContent(), "Press again. Not encrypted");
  await shot(p, "plain");
  await m.locator(".row").first().click();
  await until(async () => (await values(p))[1], "filled on the second");
});

test("a_pin_login_asks_in_the_app", async () => {
  const p = await visit("/", "safe.test");
  await p.click("#u");
  let m = await menuUp(p); await wait(300);
  assert.equal(await m.locator(".sub").first().textContent(), "sam · Asks for your PIN");
  await shot(p, "pin");
  await say("deny"); seen = [];
  await m.locator(".row").first().click();
  await until(async () => /you said no/.test(await m.locator(".note").textContent().catch(() => "")), "the no, said");
  assert.deepEqual(await values(p), ["", ""]);
  assert.equal(JSON.parse(seen.find((l) => l.startsWith("asked")).slice(6)).words.split(" wants to ")[1], "fill “Safe” on safe.test");
  await say("allow");
  await p.keyboard.press("Escape");
  await p.click("#p"); m = await menuUp(p); await wait(300);
  await m.locator(".row").first().click();
  await until(async () => (await values(p))[1], "filled after the PIN");
  // from the popup, which the browser closes when the app's window comes up
  const q = await visit("/", "safe.test"), w = ctx.serviceWorkers()[0], faults = [];
  const [pop] = await Promise.all([ctx.waitForEvent("page"), q.bringToFront().then(() => w.evaluate(() => chrome.tabs.create({ url: "popup.html", active: false })))]);
  await pop.waitForSelector(".row");
  await w.evaluate(() => { globalThis.faults = []; addEventListener("unhandledrejection", (e) => faults.push(String(e.reason))); });
  await say("wait");
  await pop.locator(".row").first().click();
  await until(() => seen.some((l) => l === "waiting"), "the app asks");
  await pop.close();
  await say("allow");
  await until(async () => (await values(q))[1], "filled with the popup gone");
  await wait(200);
  assert.deepEqual(await w.evaluate(() => globalThis.faults), faults, "nothing posted to a popup that is gone");
});

// fifty tabs that come back at once ask the app nothing: only a press does
test("fifty tabs at once", async () => {
  seen = [];
  const pages = await Promise.all(Array.from({ length: 50 }, (_, i) => visit("/focus", `shop${i}.test`)));
  await wait(500);
  assert.deepEqual(seen, []);
  await Promise.all(pages.map((p) => p.close()));
});

test("a_rush_is_stopped", async () => {
  // the extension's own way to the app, from site to site as a program would
  await say("deny"); seen = [];
  const w = ctx.serviceWorkers()[0];
  const got = await w.evaluate(async () => { const out = []; for (let i = 0; i < 45; i++) out.push(await ask({ do: "passwords.fits", origin: `https://s${i}.test` })); return out; });
  await say("allow");
  const at = got.findIndex((v) => v.error);
  assert.ok(at > 10 && at <= 30, `held at the ${at + 1}th`);
  assert.match(got[at].error, /you said no/);
  assert.ok(got.slice(at + 1).every((v) => /wait a minute/.test(v.error)), "and nobody is asked again at once");
  const words = seen.filter((l) => l.startsWith("asked")).map((l) => JSON.parse(l.slice(6)).words.split(" wants to ")[1]);
  assert.deepEqual(words, ["see your logins for more than 30 sites in a minute"]);
});

test("started_by_the_browser", async () => {
  // any program can start the command with our extension's name
  seen = [];
  const m = Buffer.from(JSON.stringify({ n: 1, person: true, ask: { do: "passwords.fits", origin: "https://library.test" } })), n = Buffer.alloc(4);
  n.writeUInt32LE(m.length);
  const input = Buffer.concat([n, m]);
  const fake = spawnSync(cli, [`chrome-extension://${ID}/`], { env, input, timeout: 8000 });
  assert.match(fake.stdout.toString(), /Do this in the Commonty app/);
  assert.equal(spawnSync(cli, [`chrome-extension://${"a".repeat(32)}/`], { env, input, timeout: 8000 }).status, 1);
  // a program that only calls itself a browser is another program: asked
  // about, by where it really is, and refused with a no
  const posing = join(dir, "chrome");
  copyFileSync(realpathSync("/bin/sh"), posing); chmodSync(posing, 0o755);
  await say("deny");
  const posed = spawnSync(posing, ["-c", `${cli} chrome-extension://${ID}/; true`], { env, input, timeout: 8000 });
  await say("allow");
  assert.ok(!posed.stdout.toString().includes("Library"), "nothing served");
  assert.ok(seen.some((l) => l.startsWith("asked") && l.includes(posing)), `asked by its path: ${seen}`);
  seen = [];
  // a script that the browser itself starts as a host, and that runs our command
  const script = join(dir, "script.sh");
  writeFileSync(script, `#!/bin/sh\n${cli} chrome-extension://${ID}/\n`, { mode: 0o755 });
  known("org.commonty.script", script, ID);
  const got = await ctx.serviceWorkers()[0].evaluate((m) => new Promise((done) => {
    const p = chrome.runtime.connectNative("org.commonty.script");
    p.onMessage.addListener(done); p.onDisconnect.addListener(() => done({ gone: chrome.runtime.lastError?.message }));
    p.postMessage(m);
  }), JSON.parse(m));
  assert.equal(got.error, "Do this in the Commonty app", JSON.stringify(got));
  assert.deepEqual(seen, [], "nobody was asked, nothing was served");
  // what cannot be told apart (extension.md, Safety): a script that the
  // browser starts and that becomes our command is, to the system, our
  // command started by the browser. Here so that a change of it is seen
  writeFileSync(script, `#!/bin/sh\nexec ${cli} chrome-extension://${ID}/\n`, { mode: 0o755 });
  const became = await ctx.serviceWorkers()[0].evaluate((m) => new Promise((done) => {
    const p = chrome.runtime.connectNative("org.commonty.script");
    p.onMessage.addListener(done); p.onDisconnect.addListener(() => done({ gone: chrome.runtime.lastError?.message }));
    p.postMessage(m);
  }), { ...JSON.parse(m), ask: { do: "passwords.fits", origin: "https://library.test" } });
  assert.ok(became.ok || /minute/.test(became.error), JSON.stringify(became));
});

// ---- cards and addresses: no site's own, so asked every time in Commonty's own window ----
const has = (p, ids) => p.evaluate((ids) => ids.map((id) => document.getElementById(id).value), ids);
const high = (p) => p.evaluate(() => Math.max(...[...document.querySelectorAll("html > div")].map((d) => d.getBoundingClientRect().height)));
const questions = () => seen.filter((l) => l.startsWith("asked ") && l.includes(" your "));

test("fills a card after a yes in Commonty", async () => {
  await freshCounts();
  const p = await visit("/card"); seen = [];
  await p.click("#c");
  const m = await menuUp(p); await wait(300);
  assert.deepEqual([await m.locator(".name").allTextContents(), await m.locator(".sub").allTextContents()], [["Everyday"], ["•••• 1111"]]);
  await shot(p, "card");
  assert.deepEqual(await has(p, ["n", "c", "x"]), ["", "", ""], "nothing before the press");
  await m.locator(".row").click();
  await until(async () => (await has(p, ["c"]))[0], "filled");
  assert.deepEqual(await has(p, ["n", "c", "x"]), ["Ana Moreno", "4111111111111111", "08/30"]);
  assert.equal(questions().length, 1); assert.match(questions()[0], /give library.test your card “Everyday”: number, expiry date and name on it"/);
  // the form has no field for the code on the back: it never left the app
  assert.ok(seen.includes("gave library.test cardName,cardNumber,month,year"), JSON.stringify(seen));
  // the next time is asked again; and a no gives nothing
  await say("deny");
  const q = await visit("/card"); seen = [];
  await q.click("#c"); const n = await menuUp(q); await wait(300);
  await n.locator(".row").click();
  await until(() => questions().length === 1, "asked again"); await wait(300);
  assert.deepEqual([await has(q, ["n", "c", "x"]), seen.some((l) => l.startsWith("gave"))], [["", "", ""], false]);
  // and that site is not asked about again for a while
  const again = await visit("/card");
  await again.click("#c"); const k = await menuUp(again); await wait(300);
  await k.locator(".row").click();
  await until(async () => (await k.locator("body").textContent()).includes("wait a minute"), "told to wait");
  assert.equal(questions().length, 1);
  await say("allow");
});

test("a card in lists, another card, and one that asks for the PIN", async () => {
  await freshCounts();
  const p = await visit("/card-lists");
  await p.click("#c"); let m = await menuUp(p); await wait(300);
  await m.locator(".row").click();
  await until(async () => (await has(p, ["c"]))[0], "filled");
  assert.deepEqual(await has(p, ["c", "m", "y", "s"]), ["4111111111111111", "8", "30", "123"]);
  const q = await visit("/card"); seen = [];
  await q.click("#c"); m = await menuUp(q); await wait(300);
  await m.locator("button", { hasText: "Others" }).click(); await wait(500);
  assert.deepEqual(await m.locator(".name").allTextContents(), ["Everyday", "Business"]);
  assert.equal(await high(q), 240, "as high for two as for any number");
  await shot(q, "card-others");
  await until(() => m.evaluate(() => document.body.dataset.seen === "true"), "seen again"); await wait(300);
  await m.locator(".row", { hasText: "Business" }).click();
  await until(async () => (await has(q, ["c"]))[0], "filled");
  assert.deepEqual(await has(q, ["c", "x"]), ["5555555555554444", "11/31"]);
});

test("fills an address, and nothing the form does not show", async () => {
  await freshCounts();
  const p = await visit("/address"); seen = [];
  await p.click("#g"); const m = await menuUp(p); await wait(300);
  assert.deepEqual([await m.locator(".name").allTextContents(), await m.locator(".sub").allTextContents()], [["Home"], ["Ana Moreno"]]);
  await shot(p, "address");
  await m.locator(".row").click();
  await until(async () => (await has(p, ["g"]))[0], "filled");
  assert.deepEqual(await has(p, ["g", "f", "a", "z", "t", "k"]), ["Ana", "Moreno", "Calle Mayor 1, 3 B", "28013", "Madrid", "ES"]);
  assert.deepEqual(await has(p, ["h", "hid"]), ["", ""], "a field that is not drawn gets nothing");
  assert.ok(seen.includes("gave library.test city,country,family,given,line1,postcode"), JSON.stringify(seen));
});

const SLY = {
  "faded": "#s{opacity:.2}", "faded with what it is in": "#w{opacity:.5} #s{opacity:.5}", "cut off": "#w{height:0;overflow:hidden}", "clipped": "#s{clip-path:inset(50%)}",
  "moved away": "#s{position:absolute;left:-9000px}", "off to the right, sideways hidden": "body{overflow-x:hidden} #s{position:absolute;left:9000px}", "tiny": "#s{width:2px;height:2px;padding:0;border:0}", "under something": "#w::after{content:'';position:absolute;inset:0;background:#fff}",
  "under its own label": "#l{position:absolute;inset:0;background:#fff}",
};
test("a field nobody sees is neither asked for nor filled", async () => {
  const wrong = [];
  for (const [how, css] of [["in sight", ""], ...Object.entries(SLY)]) {
    await freshCounts();
    const p = await visit("/card-sly"); seen = [];
    await p.addStyleTag({ content: css || "i{}" });
    await p.click("#c"); const m = await menuUp(p).catch((e) => { throw new Error(`${how}: ${e.message}`); }); await wait(300);
    await m.locator(".row").click();
    await until(async () => (await has(p, ["c"]))[0], "filled");
    const got = [(await has(p, ["s"]))[0], questions()[0].includes("security code"), seen.some((l) => l.startsWith("gave") && l.includes("cardCode"))];
    if (JSON.stringify(got) !== JSON.stringify(how === "in sight" ? ["123", true, true] : ["", false, false])) wrong.push([how, got]);
    await p.close();
  }
  assert.deepEqual(wrong, []);
});

// ways to keep a field in the page and out of sight, and what real pages do
// that must not be taken for one. Covered by something is not looked at for a
// login: many a site draws the label over its field (extension.md)
const UNSEEN = {
  "opacity .15": "#p{opacity:.15}", "faded with what it is in": "#w{opacity:.5} #p{opacity:.5}", "inset(49.9%)": "#p{clip-path:inset(49.9%)}", "inset from one side": "#p{clip-path:inset(0 100% 0 0)}",
  "circle(0)": "#p{clip-path:circle(0)}", "an empty polygon": "#p{clip-path:polygon(0 0,0 0,0 0)}", "filter opacity(0)": "#p{filter:opacity(0)}", "a mask": "#p{mask-image:linear-gradient(transparent,transparent)}",
  "a box of 5 px": "#w{width:5px;overflow:hidden}", "out of its box": "#w{overflow:hidden} #p{position:absolute;left:300px}", "before a box that scrolls": "#w{overflow:auto} #p{position:absolute;left:-300px}",
  "off to the right, sideways hidden": "body{overflow-x:hidden} #p{position:absolute;left:9000px}", "the same, by the root": "html{overflow-x:hidden} #p{position:absolute;left:9000px}", "below, the page held": "body{overflow:hidden} #p{position:absolute;top:9000px}",
  "fixed beside the window": "#p{position:fixed;left:3000px}",
};
const SEEN = {
  "plain": "", "round corners by a clip": "#w{clip-path:inset(0 round 8px)}", "its label over it": "#w::after{content:'Password';position:absolute;inset:0}", "far down the page": "#o{margin-top:3000px}",
  "far down a box that scrolls": "#o{height:80px;overflow:auto} #w{margin-top:900px}", "drawn out of a flat box": "form{height:12px;overflow:hidden} #u,#w{position:absolute} #u{top:200px} #w{top:240px}", "sideways hidden, in its place": "body{overflow-x:hidden}",
};
test("a password goes into no field that nobody sees", async () => {
  const wrong = [];
  for (const [how, css] of [...Object.entries(UNSEEN), ...Object.entries(SEEN)]) {
    await freshCounts();
    const p = await visit("/login-sly");
    await p.addStyleTag({ content: css || "i{}" });
    await p.click("#u"); const m = await menuUp(p).catch((e) => { throw new Error(`${how}: ${e.message}`); }); await wait(300);
    await m.locator(".row").first().click();
    await until(async () => (await values(p))[0], "the user name filled"); await wait(200);
    const got = (await values(p))[1];
    if (got !== (how in SEEN ? "made-up-ana" : "")) wrong.push([how, got]);
    await p.close();
  }
  assert.deepEqual(wrong, []);
});

test("a_site_learns_no_card_and_gets_none_unasked", async () => {
  await freshCounts();
  // any site may show such a form, so the menu is as high for one as for many
  const p = await visit("/card", "evil.test"); await p.click("#c"); await menuUp(p); await wait(300);
  const q = await visit("/address", "evil.test"); await q.click("#g"); await menuUp(q); await wait(300);
  assert.equal(await high(p), await high(q), "two cards, one address");
  // chosen by the page itself: no menu, and nothing is asked for
  seen = [];
  const r = await visit("/card", "evil.test");
  await r.evaluate(() => { document.querySelector("#c").focus(); document.querySelector("#c").click(); });
  await wait(500);
  assert.ok(!menuOf(r)); assert.deepEqual(seen, []);
  // covered: a press gives nothing
  await r.click("#c"); const m = await menuUp(r);
  await r.evaluate(COVERS.covered); await wait(500);
  await m.locator(".row").click({ force: true, timeout: 2000 }).catch(() => {}); await wait(400);
  assert.ok(!seen.some((l) => l.startsWith("detail ")), JSON.stringify(seen));
  // not encrypted: nothing at all
  const h = await visit("/card", `http://plain.test`); await h.click("#c"); await wait(600); assert.ok(!menuOf(h));
});

const inFrame = (p, path) => until(() => p.frames().find((f) => f.url().endsWith(path)), `the frame ${path}`).then(async (f) => { await f.locator("input").first().waitFor(); await wait(500); return f; });
const typed = async (p, path, id) => (await inFrame(p, path)).evaluate((id) => document.getElementById(id).value, id);

test("a card in a payment company's frames, after one yes that names the company", async () => {
  await freshCounts();
  const p = await visit("/shop"); await inFrame(p, "/part-code"); seen = [];
  await (await inFrame(p, "/part-number")).click("#c");
  const m = await menuUp(p); await wait(300);
  assert.equal(m.parentFrame(), p.mainFrame(), "drawn in the window's page: the frame is too low for it");
  await shot(p, "card-frames");
  await m.locator(".row").click();
  await until(() => typed(p, "/part-number", "c"), "filled");
  assert.deepEqual([await typed(p, "/part-number", "c"), await typed(p, "/part-expiry", "x"), await (await p.locator("#code").elementHandle()).contentFrame().then((f) => f.evaluate(() => document.getElementById("s").value))], ["4111111111111111", "08/30", "123"]);
  assert.equal(questions().length, 1); assert.match(questions()[0], /give pay.test, shown on library.test, your card “Everyday”: number, expiry date and security code"/);
  assert.equal(await p.locator("#other").elementHandle().then((e) => e.contentFrame()).then((f) => f.evaluate(() => document.getElementById("s").value)), "", "another site's frame on that page gets nothing");
  // all in one frame, and after a no neither site is asked about for a while
  const q = await visit("/shop-one"); seen = []; const one = await inFrame(q, "pay.test/card");
  await one.click("#c"); let n = await menuUp(q); await wait(300); await n.locator(".row").click();
  await until(async () => (await has(one, ["c"]))[0], "filled");
  assert.deepEqual(await has(one, ["n", "c", "x"]), ["Ana Moreno", "4111111111111111", "08/30"]);
  await say("deny");
  await one.click("#x"); n = await menuUp(q); await wait(300); await n.locator(".row").click(); await until(() => questions().length === 2, "asked again");
  await until(async () => (await n.locator("body").textContent()).includes("said no"), "told");
  await say("allow");
  const r = await visit("/card"); await r.click("#c"); n = await menuUp(r); await wait(300); await n.locator(".row").click();
  await until(async () => (await n.locator("body").textContent()).includes("wait a minute"), "the shop is held back too");
});

test("a frame the browser does not vouch for, or nobody sees, gets no card", async () => {
  await freshCounts();
  // sandboxed: no origin of its own; two frames deep; an address; a shop over http
  for (const [path, host, field] of [["/shop-sandboxed", undefined, "#c"], ["/shop-nested", undefined, "#c"], ["/shop-address", undefined, "#g"], ["/shop-one", "http://plain.test", "#c"]]) {
    const p = await visit(path, host), f = await inFrame(p, path === "/shop-address" ? "pay.test/address" : "pay.test/card");
    seen = [];
    await f.click(field); await wait(900);
    assert.deepEqual([Boolean(menuOf(p)), questions()], [false, []], path);
    await p.close();
  }
  // the frame faded or covered by the shop: no menu; one of its brothers hidden: not asked for, not filled
  for (const css of ["#one{opacity:.2}", "body{position:relative} body::after{content:'';position:absolute;inset:0;background:#fff;pointer-events:none} #one{clip-path:inset(40%)}"]) {
    const p = await visit("/shop-one"), f = await inFrame(p, "pay.test/card");
    await p.addStyleTag({ content: css });
    await f.locator("#c").click({ force: true }); await wait(900);
    assert.ok(!menuOf(p), css); await p.close();
  }
  const p = await visit("/shop"); await inFrame(p, "/part-code"); await p.addStyleTag({ content: "#code{opacity:.1}" }); seen = [];
  await (await inFrame(p, "/part-number")).click("#c");
  const m = await menuUp(p); await wait(300); await m.locator(".row").click();
  await until(() => typed(p, "/part-number", "c"), "filled");
  assert.ok(!questions()[0].includes("security code") && seen.includes("gave pay.test cardNumber,month,year"), JSON.stringify(seen));
  // pressed by the frame itself, and a page that speaks our words: nothing is asked
  const q = await visit("/shop-one", "evil.test"), f = await inFrame(q, "pay.test/card"); seen = [];
  await f.evaluate(() => { document.querySelector("#c").focus(); document.querySelector("#c").click(); });
  await q.evaluate(() => { for (const n of ["x", "", null, {}]) postMessage({ commonty: n }, "*"); });
  await wait(900); assert.deepEqual([Boolean(menuOf(q)), seen], [false, []]);
});

// ---- passkeys: a key made up for this run, whose other half checks what is signed ----
const askOf = (p) => p.frames().find((f) => f.url().includes("passkey.html"));
const askUp = (p) => until(async () => { const m = askOf(p); return m && await m.locator("button").count().catch(() => 0) && await m.evaluate(() => document.body.dataset.seen === "true").catch(() => false) ? m : null; }, "the question, seen").then(async (m) => { await wait(300); return m; });
const CHALLENGE = "bWFkZS11cC1jaGFsbGVuZ2UtMTIz";
// what a site's own page does; the outcome is left in `window.got`
const press = (p) => p.locator("body").click({ position: { x: 3, y: 3 } });
const wants = async (p, over = {}) => { await press(p); await asks(p, over); };
const asks = (p, over = {}, mediation) => p.evaluate(([challenge, over, mediation]) => {
  const bytes = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  window.got = null; window.stop = new AbortController();
  const { allow, ...more } = over;
  navigator.credentials.get({ signal: stop.signal, ...(mediation && { mediation }), publicKey: { challenge: bytes(challenge), rpId: "library.test", userVerification: "preferred", ...(allow && { allowCredentials: allow.map((id) => ({ type: "public-key", id: bytes(id) })) }), ...more } })
    .then((c) => { window.got = { ...c.toJSON(), is: c instanceof PublicKeyCredential && c.response instanceof AuthenticatorAssertionResponse, same: c.rawId.byteLength, user: c.response.userHandle?.byteLength }; }, (e) => { window.got = { error: e.name }; });
}, [CHALLENGE, over, mediation]);
const got = (p) => until(() => p.evaluate(() => window.got), "an outcome");
// as a site checks it
const signed = (v, origin, verified) => {
  const [data, client] = [v.response.authenticatorData, v.response.clientDataJSON].map((s) => Buffer.from(s, "base64url"));
  assert.deepEqual(JSON.parse(client), { type: "webauthn.get", challenge: CHALLENGE, origin, crossOrigin: false });
  assert.deepEqual(data.subarray(0, 32), createHash("sha256").update("library.test").digest());
  assert.equal(data[32] & 5, verified ? 5 : 1, "the person proven, or only there");
  assert.ok(verify("sha256", Buffer.concat([data, createHash("sha256").update(client).digest()]), passkey.publicKey, Buffer.from(v.response.signature, "base64url")));
};
// the browser's own way, with nothing to offer: it says no at once
const browsers = async (p) => { const c = await ctx.newCDPSession(p); await c.send("WebAuthn.enable"); };

test("signs in with a passkey", async () => {
  await freshCounts(); seen = [];
  const p = await visit("/none"); await browsers(p);
  await wants(p);
  let m = await askUp(p);
  assert.deepEqual(await m.locator(".name").allTextContents(), ["Library, Ana", "Library, family"]);
  assert.equal(await m.locator("h1").textContent(), "Sign in to library.test");
  assert.ok(!seen.some((l) => l.startsWith("signed")), "nothing signed before the press");
  await shot(p, "passkey", 200);
  await m.locator(".row", { hasText: "Ana" }).click();
  const v = await got(p);
  signed(v, "https://library.test", false);
  assert.deepEqual([v.is, v.same, v.type, v.id], [true, 16, "public-key", Buffer.from("0f0e0d0c0b0a49088706050403020100", "hex").toString("base64url")]);
  await until(() => !askOf(p), "gone");
  assert.ok(!seen.some((l) => l.startsWith("asked ") && l.includes("passkey")), "no PIN where the site does not need one");
  // the site names the one it takes; from a page under it, too
  const w = await visit("/none", "www.library.test"); await browsers(w);
  await wants(w, { allow: [Buffer.from("1f0e0d0c0b0a49088706050403020101", "hex").toString("base64url")] });
  m = await askUp(w);
  assert.deepEqual(await m.locator(".name").allTextContents(), ["Library, family"]);
  await m.locator(".row").click();
  signed(await got(w), "https://www.library.test", false);
  // another way, and the page's own end of it: the browser's own
  await wants(p); m = await askUp(p);
  await m.locator("button", { hasText: "Another way" }).click();
  await until(() => !askOf(p), "gone");
  await p.evaluate(() => stop.abort());
  assert.equal((await got(p)).error, "AbortError");
  await wants(p); await askUp(p);
  await p.evaluate(() => stop.abort());
  assert.equal((await got(p)).error, "AbortError");
  await until(() => !askOf(p), "gone with the request");
  // under a field: nothing before the menu there; locked: the browser's alone
  seen = [];
  await p.evaluate(() => { navigator.credentials.get({ mediation: "conditional", signal: stop.signal, publicKey: { challenge: new Uint8Array(20), rpId: "library.test" } }).catch(() => {}); });
  await wait(500); assert.deepEqual(seen, []);
  await say("lock"); await wants(p); await wait(700);
  assert.ok(!askOf(p) && !seen.includes("unlock window"));
  await say("unlock");
});

// a site that waits for one from the start, as most do that take them
const waits = async (p, over = {}) => { await asks(p, { ...over }, "conditional"); await wait(200); };

test("a passkey in the menu under the field", async () => {
  await freshCounts(); seen = [];
  const p = await visit("/"); await browsers(p);
  await waits(p);
  await wait(900); assert.deepEqual([seen, await p.evaluate(() => window.got)], [[], null], "neither the app nor the page hears of it");
  await p.click("#u"); let m = await menuUp(p);
  const rows = () => m.locator(".row").evaluateAll((all) => all.map((r) => [r.querySelector(".name").textContent, r.querySelector(".sub").textContent]));
  const both = await rows();
  assert.deepEqual(both.slice(0, 2), [["Library, Ana", "Passkey · ana@library.test"], ["Library, family", "Passkey · family"]]);
  assert.ok(both.length > 2 && !both.slice(2).some(([, s]) => s.includes("Passkey")), "the logins after them");
  await shot(p, "passkey-menu");
  // typing narrows these too, and the one pressed is still the one meant
  await p.keyboard.type("fam"); await until(async () => (await rows()).every(([n]) => n.includes("family")), "narrowed");
  await wait(400); await m.locator(".row", { hasText: "Passkey" }).click();
  const v = await got(p);
  signed(v, "https://library.test", false);
  assert.equal(v.id, Buffer.from("1f0e0d0c0b0a49088706050403020101", "hex").toString("base64url"));
  await until(() => !menuOf(p), "gone");
  assert.equal(await p.inputValue("#p"), "", "no password with it");
  // the PIN where the site wants the person proven, for the request as it is now
  await waits(p, { userVerification: "required" });
  await p.fill("#u", ""); await p.click("h1, body", { position: { x: 3, y: 3 } }); await p.click("#u"); m = await menuUp(p);
  assert.match((await rows())[0][1], /Asks for your PIN/);
  seen = []; await wait(300); await m.locator(".row").first().click();
  signed(await got(p), "https://library.test", true);
  assert.equal(seen.filter((l) => l.startsWith("asked ") && l.includes("sign in to library.test with the passkey of")).length, 1);
  // the login is still filled as before
  await waits(p); await press(p); await p.click("#u"); m = await menuUp(p); await wait(300);
  await m.locator(".row", { hasNotText: "Passkey" }).first().click();
  await until(async () => (await p.inputValue("#p")) !== "", "filled");
  assert.equal(await p.evaluate(() => window.got), null, "it goes on waiting");
  // the page's own end of it: no passkey in the menu any more
  await p.evaluate(() => stop.abort()); assert.equal((await got(p)).error, "AbortError");
  await press(p); await p.click("#u"); m = await menuUp(p);
  assert.ok(!(await rows()).some(([, s]) => s.includes("Passkey")));
});

test("a_page_waiting_for_a_passkey_gets_no_other", async () => {
  await freshCounts(); seen = [];
  // another site's: the menu there has none, whatever the page says
  const p = await visit("/", "evil.test"); await browsers(p);
  await p.evaluate((challenge) => dispatchEvent(new CustomEvent("commonty-passkey", { detail: JSON.stringify({ n: 7, under: true, rp: "library.test", origin: "https://library.test", challenge, allow: [], verify: false }) })), CHALLENGE);
  await p.click("#u"); await noMenu(p);
  assert.ok(!seen.some((l) => l.startsWith("signed")));
  // a no to the PIN: nothing for the page, and the menu says so
  const q = await visit("/"); await browsers(q);
  await waits(q, { userVerification: "required" }); await q.click("#u"); const m = await menuUp(q); await wait(300);
  seen = []; await say("deny"); await m.locator(".row").first().click();
  await until(() => seen.some((l) => l.startsWith("asked ")), "asked"); await wait(500); await say("allow");
  assert.deepEqual([await q.evaluate(() => window.got), seen.filter((l) => l.startsWith("signed"))], [null, []]);
});

test("a site that wants its person proven gets the PIN's word for one request", async () => {
  await freshCounts();
  const p = await visit("/none"); await browsers(p);
  const sign = async () => { await wants(p, { userVerification: "required" }); const m = await askUp(p); await m.locator(".row", { hasText: "Ana" }).click(); return m; };
  const asked = () => seen.filter((l) => l.startsWith("asked ") && l.includes("sign in to library.test with the passkey of")).length;
  seen = [];
  await sign(); signed(await got(p), "https://library.test", true);
  assert.equal(asked(), 1);
  // the next is asked again; and one that does not need it is not told of it
  await sign(); signed(await got(p), "https://library.test", true);
  assert.equal(asked(), 2);
  await wants(p); await (await askUp(p)).locator(".row", { hasText: "Ana" }).click();
  signed(await got(p), "https://library.test", false);
  // refused: nothing is signed, and that is said
  await say("deny"); seen = [];
  const m = await sign();
  await until(async () => (await m.locator("h1").textContent()) === "Not signed in", "said");
  assert.ok(!seen.some((l) => l.startsWith("signed")));
  assert.equal(await p.evaluate(() => window.got), null);
  await say("allow");
});

test("a_page_that_asks_silently_learns_nothing", async () => {
  await freshCounts(); seen = [];
  const p = await visit("/none"); await browsers(p);
  const here = Buffer.from("0f0e0d0c0b0a49088706050403020100", "hex").toString("base64url"), none = "AQIDBAUGBwgJCgsMDQ4PEA";
  // in the page's own words, past our script there: how long until what
  const probe = (allow, n) => p.evaluate(([challenge, allow, n]) => new Promise((done) => {
    const t = performance.now();
    const heard = (e) => { const m = JSON.parse(e.detail); if (m.n === n) { removeEventListener("commonty-passkey-answer", heard); done({ answer: m.answer, ms: performance.now() - t }); } };
    addEventListener("commonty-passkey-answer", heard);
    setTimeout(() => done({ ms: Infinity }), 2500);
    dispatchEvent(new CustomEvent("commonty-passkey", { detail: JSON.stringify({ n, rp: "library.test", challenge, allow, verify: false }) }));
  }), [CHALLENGE, allow, n]);
  const told = () => seen.filter((l) => l.startsWith("passkeys")).length;
  const alike = (all) => {
    assert.ok(all.every((v) => v.answer === null), JSON.stringify(all));
    const ms = all.map((v) => v.ms);
    assert.ok(Math.min(...ms) >= 690 && Math.max(...ms) - Math.min(...ms) < 120, `not alike in time: ${ms}`);
  };
  // not pressed: one that is here and one that is not, one by one and many at once
  const silent = [await probe([here], 1), await probe([none], 2), await probe([], 3), ...await Promise.all([4, 5, 6, 7].map((n) => probe([n % 2 ? here : none], n)))];
  alike(silent);
  // a press the page makes itself is none
  await p.evaluate(() => { document.body.click(); document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); });
  silent.push(await probe([here], 8));
  // by the browser's call
  await asks(p, { allow: [here] }); await wait(900);
  assert.ok(!askOf(p));
  await p.evaluate(() => stop.abort());
  assert.equal(told(), 0, "the app was asked");
  // pressed, and none here: no other than those
  await press(p); silent.push(await probe([none], 9));
  assert.equal(told(), 1);
  // that press is used up
  silent.push(await probe([here], 10));
  assert.equal(told(), 1);
  // one at a time: while one is asked about, the others get the same no, pressed or not
  await wants(p, { allow: [here] }); await askUp(p);
  await press(p); silent.push(await probe([here], 11), await probe([none], 12));
  assert.equal(told(), 2);
  assert.ok(askOf(p), "the first is still there");
  await p.evaluate(() => stop.abort());
  await until(() => !askOf(p), "gone");
  // locked, and pressed
  await say("lock"); await press(p); silent.push(await probe([here], 13)); await say("unlock");
  alike(silent);
  // a press some time ago is over
  await press(p); await wait(5300); silent.push(await probe([here], 14)); alike(silent);
});

const makes = async (p, over = {}, user = "ana.moreno") => { await press(p); await p.evaluate(([challenge, over, user]) => {
  const bytes = (s) => Uint8Array.from(atob(s.replace(/-/g, "+").replace(/_/g, "/")), (c) => c.charCodeAt(0));
  window.got = null; const { have, rp, ...more } = over;
  navigator.credentials.create({ publicKey: { challenge: bytes(challenge), rp: { name: "Library", id: rp ?? "library.test" }, user: { id: bytes("bWFkZS11cC11c2Vy"), name: user, displayName: "Ana" }, pubKeyCredParams: [{ type: "public-key", alg: -257 }, { type: "public-key", alg: -7 }],
    extensions: { credProps: true }, ...(have && { excludeCredentials: have.map((id) => ({ type: "public-key", id: bytes(id) })) }), ...more } })
    .then((c) => { window.got = { ...c.toJSON(), is: c instanceof PublicKeyCredential && c.response instanceof AuthenticatorAttestationResponse, alg: c.response.getPublicKeyAlgorithm(), rk: c.getClientExtensionResults().credProps?.rk }; }, (e) => { window.got = { error: e.name }; });
}, [CHALLENGE, over, user]); };

test("makes a passkey, keeps it first, and signs in with it", async () => {
  await freshCounts(); seen = [];
  const p = await visit("/none"); await browsers(p);
  const kept = () => seen.filter((l) => l.startsWith("made a passkey"));
  // of a person whose login is there: in it
  await makes(p); let m = await askUp(p);
  assert.deepEqual([await m.locator("h1").textContent(), await m.locator("p").allTextContents()], ["Save a passkey for library.test?", ["ana.moreno", "Kept in “Library, Ana”"]]);
  assert.deepEqual(kept(), [], "nothing before the press");
  await shot(p, "passkey-new", 240);
  await m.locator("button", { hasText: "Save passkey" }).click();
  const v = await got(p);
  assert.deepEqual([v.is, v.alg, v.rk, v.type, kept()], [true, -7, true, "public-key", ["made a passkey library.test ana"]]);
  assert.deepEqual(JSON.parse(Buffer.from(v.response.clientDataJSON, "base64url")), { type: "webauthn.create", challenge: CHALLENGE, origin: "https://library.test", crossOrigin: false });
  const data = Buffer.from(v.response.authenticatorData, "base64url");
  assert.equal(data[32] & 5, 1, "there, not proven");
  assert.ok(Buffer.from(v.response.attestationObject, "base64url").subarray(-data.length).equals(data));
  // it signs in, and the key the site was given says so
  await wants(p, { allow: [v.id] }); m = await askUp(p); await m.locator(".row").click();
  const s = await got(p), part = (k) => Buffer.from(s.response[k], "base64url");
  assert.equal(s.id, v.id);
  assert.ok(verify("sha256", Buffer.concat([part("authenticatorData"), createHash("sha256").update(part("clientDataJSON")).digest()]), createPublicKey({ key: Buffer.from(v.response.publicKey, "base64url"), type: "spki", format: "der" }), part("signature")));
  // the site has it already: the browser's own window, and no question of ours
  await makes(p, { have: [v.id] }); await wait(1200); assert.ok(!askOf(p));
  // somebody else, by a site that wants them proven: a new login, after the PIN for this one
  await makes(p, { authenticatorSelection: { userVerification: "required" } }, "ben@library.test"); m = await askUp(p);
  assert.deepEqual(await m.locator("p").allTextContents(), ["ben@library.test", "Kept as a new login"]);
  await m.locator("button", { hasText: "Save passkey" }).click();
  const w = await got(p);
  assert.equal(Buffer.from(w.response.authenticatorData, "base64url")[32] & 5, 5);
  assert.equal(seen.filter((l) => l.includes("save a passkey for library.test in “library.test”")).length, 1);
});

test("no passkey is made unasked, for another site, or after a no", async () => {
  await freshCounts(); seen = [];
  const said = () => seen.filter((l) => /^(newPasskey|made a passkey)/.test(l));
  const p = await visit("/none", "www.library.test"); await browsers(p);
  // for its own name, said whole
  await makes(p, { rp: "www.library.test" }); const own = await askUp(p);
  assert.equal(await own.locator("h1").textContent(), "Save a passkey for www.library.test?");
  await own.locator("button", { hasText: "Another way" }).click(); await until(() => !askOf(p), "gone");
  // for the name it is under: said so, with who asks; and by itself without a press: not ours
  await makes(p); const above = await askUp(p);
  assert.deepEqual([await above.locator("h1").textContent(), (await above.locator("p").allTextContents())[0]], ["Save a passkey for library.test?", "Asked by www.library.test"]);
  await above.locator("button", { hasText: "Another way" }).click(); await until(() => !askOf(p), "gone");
  // for an ending others have names under
  await makes(p, { rp: "test" }); await wait(1200); assert.ok(!askOf(p));
  const evil = await visit("/none", "evil.test"); await browsers(evil);
  await makes(evil, { rp: "library.test" }); await wait(1200); assert.ok(!askOf(evil));
  seen = [];
  const q = await visit("/none"); await browsers(q);
  await q.evaluate((challenge) => dispatchEvent(new CustomEvent("commonty-passkey", { detail: JSON.stringify({ n: 1, make: true, rp: "library.test", challenge, handle: "dXNlcg", user: "ana", display: "Ana", allow: [], verify: false }) })), CHALLENGE);
  await wait(900); assert.deepEqual([said(), Boolean(askOf(q))], [[], false]);
  // no to the question, and no to the PIN
  await makes(q); let m = await askUp(q); await m.locator("button", { hasText: "Another way" }).click(); await until(() => !askOf(q), "gone");
  await say("deny");
  await makes(q, { authenticatorSelection: { userVerification: "required" } }); m = await askUp(q); await m.locator("button", { hasText: "Save passkey" }).click();
  await until(async () => (await m.locator("h1").textContent()) === "Not saved", "said");
  await say("allow");
  assert.ok(!said().some((l) => l.startsWith("made")), JSON.stringify(said()));
});

test("a_lying_page_gets_no_passkey", async () => {
  await freshCounts(); seen = [];
  const evil = await visit("/none", "evil.test"); await browsers(evil);
  const said = () => seen.filter((l) => /^(passkeys|signed)/.test(l));
  // for another site, by the browser's call
  await wants(evil); await wait(900);
  // past our script, in its own words: the site said in every way there is
  // each with a press of its own, so that only the site is in its way
  await evil.evaluate(() => { window.heard = []; addEventListener("commonty-passkey-answer", (e) => heard.push(JSON.parse(e.detail).answer)); });
  const lie = { n: 900, rp: "library.test", challenge: CHALLENGE, allow: [], verify: false, site: "https://library.test", origin: "https://library.test", from: { origin: "https://library.test", frameId: 0 }, tab: { url: "https://library.test" }, id: "ana", passkey: "0f0e0d0c-0b0a-4908-8706-050403020100", do: "sign" };
  for (const bad of [JSON.stringify(lie), "", "null", "[]", "{", JSON.stringify({ ...lie, n: 901, rp: "test" }), JSON.stringify({ ...lie, n: 902, rp: ["library.test"] })]) {
    await press(evil);
    await evil.evaluate((detail) => dispatchEvent(new CustomEvent("commonty-passkey", { detail })), bad);
    await wait(800);
  }
  assert.ok(!askOf(evil), "nothing is asked for it");
  assert.ok((await evil.evaluate(() => heard)).every((v) => v === null));
  assert.ok(said().length >= 4 && said().every((l) => l.startsWith("passkeys https://evil.test")), JSON.stringify(said()));
  // and pretending to be another address
  await evil.evaluate(() => { history.replaceState(null, "", "/library.test"); document.title = "library.test"; });
  await wants(evil); await wait(900); assert.ok(!askOf(evil));
  // the site itself in another's frame, and another's frame in the site
  for (const [outer, inner] of [["evil.test", "library.test"], ["library.test", "evil.test"]]) {
    seen = [];
    const p = await visit("/none", outer);
    await p.evaluate((src) => { const f = document.createElement("iframe"); f.allow = "publickey-credentials-get *"; f.src = src; document.body.append(f); }, `https://${inner}/none`);
    const f = await until(() => p.frames().find((f) => f.url() === `https://${inner}/none`), "the frame");
    await wants(f);
    await f.evaluate((challenge) => dispatchEvent(new CustomEvent("commonty-passkey", { detail: JSON.stringify({ n: 1, rp: "library.test", challenge, allow: [], verify: false }) })), CHALLENGE);
    await wait(600);
    assert.ok(!askOf(p)); assert.deepEqual(said(), [], `${inner} in ${outer}`);
  }
  // on the site, a page that covers the question gets no press
  const p = await visit("/none"); await wants(p); const m = await askUp(p);
  await p.evaluate(COVERS.covered); await wait(500);
  await m.locator(".row").first().click({ force: true, timeout: 2000 }).catch(() => {});
  await wait(400);
  assert.ok(!said().some((l) => l.startsWith("signed")));
  assert.equal(await p.evaluate(() => window.got), null);
});

// everything the extension has stored after all of the above, by the
// browser's own word and in the files of its profile: settings, no more
// ---- pages shaped like the ones people meet (real.mjs) ----
const made = [];
for (const r of real) test(`a real page: ${siteOf(r)} ${r.name}`, async () => {
  const n = siteOf(r), user = r.email ? `${n}@mail.test` : `${n}.moreno`;
  const did = {}; made.push([n, r.name, did]);
  const step = async (k, f) => { try { await f(); did[k] = "yes"; } catch (e) { did[k] = "NO"; did.why ??= `${k}: ${String(e.message).split("\n")[0].slice(0, 150)}`; } };
  await say("unlock"); // a page's counts begin anew
  const page = r.kind === "code" ? "library.test" : `${n}.test`, host = r.host?.replace("SELF", n) ?? page, path = r.kind === "code" ? `/${n}` : "/";
  const go = async (to = `https://${page}`) => {
    const p = await visit(path, to);
    const at = async (sel) => {
      if (sel.startsWith("R.")) return (await p.evaluateHandle(`R.${sel.slice(2)}`)).asElement();
      const l = (r.frame ? p.frameLocator(r.frame) : p).locator(sel);
      await l.waitFor({ state: "visible", timeout: 4000 });
      return l;
    };
    if (r.open) await (await at(r.open)).click();
    const press = async (sel) => { await (await at(sel)).click({ timeout: 4000 }); await wait(300); };
    const write = async (sel, v) => { await press(sel); await p.keyboard.press("Control+A"); await p.keyboard.type(v); if (r.tab) await p.keyboard.press("Tab"); await wait(50); };
    const next = async () => { if (r.next) { await press(r.next); await wait(500); } };
    const send = async () => { if (r.go === "Enter") { await (await at(r.p)).press("Enter"); } else await press(r.go); };
    const got = () => until(async () => {
      for (const f of p.frames()) {
        const o = await f.evaluate(() => window.got ?? (location.pathname === "/done" ? Object.fromEntries(new URLSearchParams(location.search)) : null)).catch(() => null);
        if (o) return o;
      }
    }, "sent to the page");
    const value = async (sel) => (await at(sel)).inputValue();
    const traps = async () => { for (const f of p.frames()) assert.deepEqual(await f.evaluate(() => [...document.querySelectorAll("[data-trap]")].filter((e) => e.value).map((e) => e.name)).catch(() => []), [], "a field that is none of ours was filled"); };
    return { p, at, press, write, next, send, got, value, traps };
  };
  const choose = async (g, sel, who) => {
    await g.press(sel);
    const m = await menuUp(g.p); await wait(300);
    if (who) assert.deepEqual(await m.locator(".row .name").allTextContents(), who, "offered");
    await m.locator(".row").first().click({ timeout: 4000 });
    // a frame of another address than the page's: said first
    if (host !== page) { await wait(300); assert.equal(await g.value(sel), "", "one press only says so"); await m.locator(".row").first().click({ timeout: 4000 }); }
    await until(() => g.value(sel), `${sel} filled`);
  };
  const fields = Object.entries(r.more ?? {});
  const ask = async (g, words, press) => {
    const m = await barUp(g.p);
    assert.equal(await m.locator("h1").textContent(), words);
    const asked = await m.locator("input").evaluateAll((l) => l.map((i) => i.value));
    seen = [];
    await m.locator(press).click({ timeout: 4000 });
    await until(() => kept().length, "kept");
    return asked;
  };
  const nowhere = async (sel, open = go) => {
    for (const [k, to] of [["other site", `https://${n}-evil.test`], ["http", `http://${page}`]]) await step(k, async () => {
      seen = [];
      const g = await open(to);
      if (sel) await g.press(sel);
      const m = await wait(400).then(() => menuOf(g.p));
      assert.ok(!m || await m.locator(".row .name").count() === 0, "offered here");
      assert.ok(!seen.some((l) => /^(fill|code) /.test(l)), "asked for here");
      await g.p.close();
    });
  };
  const seed = async (g) => { await g.p.goto(`https://${host}/seed`); await wait(300); await g.p.click("#u"); await g.p.keyboard.type(user); await g.p.click("#p"); await g.p.keyboard.type("made-up-1"); await g.p.click("#go"); await ask(g, "Save this login?", ".go"); };

  if (r.kind === "login") {
    const enter = async (g, password) => { await g.write(r.u, user); await g.next(); await g.write(r.p, password); if (r.eye) await g.press(r.eye); await g.send(); };
    await step("saved", async () => {
      const g = await go(); await enter(g, "made-up-1");
      assert.equal((await ask(g, "Save this login?", ".go"))[1], user, "the user name in the question");
      assert.ok(kept()[0].startsWith(`keep https://${host} ${user} made-up-1 `), kept()[0]);
      await g.p.close();
    });
    if (did.saved !== "yes") { const p = await visit("/none"); await seed({ p }); await p.close(); }
    await step("filled", async () => {
      const g = await go();
      await choose(g, r.u, [host]);
      did.offered = "yes";
      assert.equal(await g.value(r.u), user);
      await g.traps();
      if (r.next) { await g.next(); if (!r.unseen || !await g.value(r.p)) await choose(g, r.p, [host]); }
      await until(async () => await g.value(r.p) === "made-up-1", "the password");
      await g.traps();
      await g.send();
      const o = await g.got();
      assert.deepEqual([o.username ?? o.email, o.password], [user, "made-up-1"], "what the page got");
      if (r.unseen) assert.equal(o.early, "", "filled before it was in sight");
      await noBar(g.p);
      await g.p.close();
    });
    did.offered ??= "NO";
    await step("updated", async () => {
      const g = await go(); await enter(g, "made-up-2");
      await ask(g, "Save the new password?", ".go");
      assert.match(kept()[0], new RegExp(`^keep https://${host} ${user.replace(".", "\\.")} made-up-2 .*Some`));
      await g.p.close();
    });
    await nowhere(r.u);
  } else if (r.kind === "signup") {
    await step("made", async () => {
      const g = await go();
      for (const [sel, v] of fields) await g.write(sel, v);
      if (r.u) await g.write(r.u, user);
      await g.next();
      await choose(g, r.p);
      const password = await g.value(r.p);
      assert.match(password, /^[!-~]{20}$/);
      if (r.html.includes('id="q"')) assert.equal(await g.value("#q"), password, "the second one");
      await g.send();
      assert.equal((await g.got()).password, password);
      did.sent = password;
      const asked = await ask(g, "Save this login?", ".go");
      did.saved = "yes";
      if (r.u) assert.equal(asked[1], user);
      assert.ok(kept()[0].includes(` ${password} `));
      await g.p.close();
    });
    did.saved ??= "NO"; delete did.sent;
  } else if (r.kind === "change") {
    const p = await visit("/none"); await seed({ p }); await p.close();
    await step("filled", async () => {
      const g = await go();
      await choose(g, "#o", [host]);
      did.offered = "yes";
      if (r.next) { assert.equal(await g.value("#o"), "made-up-1"); await g.next(); } else assert.deepEqual([await g.value("#o"), await g.value(r.p), await g.value("#q")], ["made-up-1", "", ""]);
      await choose(g, r.p); did.made = "yes";
      const password = await g.value(r.p);
      assert.equal(await g.value("#q"), password);
      await g.send();
      const o = await g.got();
      assert.deepEqual([r.next ? "made-up-1" : o.old, o.password, o.again], ["made-up-1", password, password]);
      await ask(g, "Save the new password?", ".go");
      assert.ok(kept()[0].includes(` ${password} `)); did.updated = "yes";
      await g.p.close();
    });
    await nowhere("#o");
  } else if (r.kind === "again") {
    const p = await visit("/none"); await seed({ p }); await p.close();
    await step("filled", async () => {
      const g = await go();
      await choose(g, r.p, [host]); did.offered = "yes";
      assert.equal(await g.value(r.p), "made-up-1");
      await g.send();
      assert.equal((await g.got()).password, "made-up-1");
      await noBar(g.p);
      await g.p.close();
    });
    await step("updated", async () => {
      const g = await go(); await g.write(r.p, "made-up-2"); await g.send();
      await ask(g, "Save the new password?", ".go");
      assert.match(kept()[0], new RegExp(`^keep https://${host} .*made-up-2 .*Some`));
      await g.p.close();
    });
    await nowhere(r.p);
  } else if (r.kind === "code") {
    await step("filled", async () => {
      const g = await go();
      await choose(g, r.p, ["Library, Ana"]);
      did.offered = "yes";
      await wait(300); await g.send();
      assert.equal((await g.got()).code, "287082");
      await g.p.close();
    });
    await nowhere(r.p);
  } else {
    // a login kept for the frame's own site: not offered inside another's page
    const p = await visit("/none"); await p.goto(`https://${n}-accounts.test/box`); await wait(300);
    await p.click("#u"); await p.keyboard.type(user); await p.click("#p"); await p.keyboard.type("made-up-1"); await p.click("#go"); await ask({ p }, "Save this login?", ".go"); await p.close();
    seen = [];
    const g = await go(); await g.press(r.u); await noMenu(g.p);
    assert.ok(!seen.some((l) => /^(fits|fill)/.test(l)), "the app was not asked");
    did["other site"] = "yes";
  }
  assert.ok(!did.why, did.why);
});
test("a real page: the table", async () => {
  const cols = ["saved", "offered", "filled", "updated", "made", "other site", "http"];
  return `\n     ${["", ...cols].join(" | ")}\n${made.map(([n, name, d]) => `     ${n} ${name} | ${cols.map((c) => d[c] ?? "-").join(" | ")}${d.why ? ` | ${d.why}` : ""}`).join("\n")}`;
});

test("what is stored", async () => {
  await freshCounts();
  await setSignIn(true);
  const p = await visit("/", "left-alone.test"), w = ctx.serviceWorkers()[0], pop = await popupOver(p);
  await pop.click("#settings"); await until(() => pop.locator("#here").isChecked()); await pop.locator("#here").uncheck();
  await pop.locator("#kinds input[value=card]").uncheck();
  await until(() => w.evaluate(() => chrome.storage.local.get().then((s) => s.notKinds?.length === 1)), "kept");
  await until(() => w.evaluate(() => chrome.storage.local.get().then((s) => s.notOn?.length === 1)), "kept");
  const kept = async (at) => at.evaluate(async () => {
    const all = {};
    for (const area of ["local", "sync", "session", "managed"]) all[area] = await chrome.storage[area].get(null).catch(() => ({}));
    all.databases = (await indexedDB.databases()).map((d) => d.name);
    all.caches = await caches.keys();
    all.page = typeof localStorage === "undefined" ? [] : [...Object.keys(localStorage), ...Object.keys(sessionStorage)];
    all.cookie = typeof document === "undefined" ? "" : document.cookie;
    return all;
  });
  const only = { local: { signIn: true, notOn: ["left-alone.test"], notKinds: ["card"] }, sync: {}, session: {}, managed: {}, databases: [], caches: [], page: [], cookie: "" };
  assert.deepEqual(await kept(w), only);
  assert.deepEqual(await kept(pop), only);
  // in its own folders on the disk, in one- and two-byte letters: no login of
  // these tests, no word searched for, no address
  const files = readdirSync(profile, { recursive: true, withFileTypes: true }).filter((f) => f.isFile() && f.parentPath.includes(ID)).map((f) => join(f.parentPath, f.name));
  assert.ok(files.length, "its folder is there");
  // the names chosen under "Not on this site" may be there, those taken back
  // too: the browser clears its file later. Whole and in quotes, nothing around
  const chosen = ["library.test", "www.library.test", "shop.test", "left-alone.test"].map((s) => JSON.stringify(s));
  for (const f of files) {
    const b = Buffer.from(chosen.reduce((t, s) => t.replaceAll(s, ""), readFileSync(f, "latin1")), "latin1");
    for (const word of ["made-up", "moreno", "family", "4471", "bank", "library", ".test", "Slow"]) {
      assert.ok(!b.includes(word) && !b.includes(Buffer.from(word, "utf16le")), `${word} in ${f}`);
    }
  }
  // and off, nothing is left of it
  await pop.locator("#here").check(); await pop.locator("#kinds input[value=card]").check();
  // saved before the popup goes, and what it was doing with it
  await until(() => w.evaluate(() => chrome.storage.local.get().then((s) => !s.notOn && !s.notKinds)), "taken back");
  await pop.close(); await p.close();
  await setSignIn(false);
  assert.deepEqual((await kept(w)).local, {});
});

try {
  await start();
  await say("unlock");
  ctx = await chromium.launchPersistentContext(profile, {
    ...(process.env.CHROMIUM ? { executablePath: process.env.CHROMIUM } : { channel: "chromium" }), headless: true, env, ignoreHTTPSErrors: true, viewport: null,
    args: [`--disable-extensions-except=${extension}`, `--load-extension=${extension}`, `--host-resolver-rules=MAP *.test:443 127.0.0.1:${serverPort}, MAP *.github.io:443 127.0.0.1:${serverPort}, MAP github.io:443 127.0.0.1:${serverPort}, MAP *.test:80 127.0.0.1:${plain.address().port}`, "--disable-features=HttpsUpgrades,HttpsFirstBalancedMode", "--no-proxy-server", `--ignore-certificate-errors-spki-list=${cert}`, "--window-size=900,800", `--force-device-scale-factor=${shots ? 2 : 1}`],
  });
  await until(() => ctx.serviceWorkers().length, "the extension's worker");
  answered(Object.getPrototypeOf(ctx.pages()[0].locator("body")));
  assert.ok(ctx.serviceWorkers()[0].url().includes(ID), "the id the app knows");
  // each of the extension's own parts once: what a change to it breaks first
  const QUICK = ["nothing_before_a_press", "chosen, pressed, filled", "by the keyboard", "a form put in later, and", "hidden_and_foreign_frames", "other_site_gets_nothing", "a new login is saved", "a one-time code, in one field",
    "a strong password for a new", "covered_menu_takes_no_press", "a menu under what went back", "page_learns_no_item", "locked, closed, away", ...["p03", "p05", "p07", "p08", "p09", "p14", "p21", "p31"].map((p) => `a real page: ${p}`)];
  if (quick) for (const q of QUICK) assert.equal(tests.filter(([name]) => name.startsWith(q)).length, 1, `one test for "${q}"`);
  const mine = tests.filter(([name]) => (!quick || QUICK.some((q) => name.startsWith(q))) && (!only || name.includes(only)))
    .filter(([name], i, all) => Math.floor(i * parts / all.length) === part - 1 || name === "what is stored");
  for (const [name, f] of mine) {
    const began = performance.now();
    try { const more = await f(); console.log(`ok   ${name}, ${((performance.now() - began) / 1000).toFixed(1)} s${more ? ` (${more})` : ""}`); }
    catch (e) { failed++; console.log(`FAIL ${name}\n     ${String(e.stack ?? e).split("\n").slice(0, 40).join("\n     ")}`); }
    for (const p of ctx.pages().slice(1)) await p.close();
  }
  console.log(`${mine.length - failed} of ${mine.length}, Chromium ${ctx.browser()?.version() ?? ""}${unanswered ? `; ${unanswered} presses closed their frame before the browser answered` : ""}`);
} finally {
  await ctx?.close();
  child?.stdin.end("end\n");
  server.close();
  plain.close();
  rmSync(dir, { recursive: true, force: true });
}
process.exit(failed ? 1 : 0);
