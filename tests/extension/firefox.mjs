// The extension as it is in a real Firefox, headless, with the app's own
// command as its host and the stand-in app behind the app's real door, as
// fill.mjs has it in Chromium: what differs there, and the ground it stands on.
// Presses and keys are the browser's own, at places in the window; what a page
// of the extension's shows is not looked into (WebDriver sees no closed shadow
// root), only what comes of it. Nothing outside a new temporary folder
//   cargo build -p commonty-agent --bin commonty-cli
//   cargo build -p commonty-app-passwords --example passwords_stand_in
//   node tests/extension/firefox.mjs [--quick] [--shots <folder>] [--only <words of a test's name>]
// FIREFOX and GECKODRIVER: where they are, else by the PATH; on Windows the
// driver is in the folder GitHub's machines name in GeckoWebDriver, which a
// shell there that tells capitals apart does not find by another spelling
import { execFileSync, spawn } from "node:child_process";
import { createHash, generateKeyPairSync, verify } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, realpathSync, rmSync, writeFileSync } from "node:fs";
import { createServer } from "node:https";
import { createServer as createPlain } from "node:http";
import { connect, createServer as createTcp } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import assert from "node:assert/strict";
import { standIn } from "./stand-in.mjs";
import { png } from "./qr.mjs";

const root = fileURLToPath(new URL("../..", import.meta.url));
const built = join(process.env.CARGO_TARGET_DIR ?? join(root, "target"), "debug");
const arg = (n) => process.argv.includes(n) ? process.argv[process.argv.indexOf(n) + 1] : null;
const only = arg("--only"), shots = arg("--shots"), quick = process.argv.includes("--quick");
const rust = readFileSync(join(root, "app/agent/src/browser.rs"), "utf8");
const passkey = generateKeyPairSync("ec", { namedCurve: "P-256" });
const [HOST, ID] = ["HOST", "FIREFOX_ID"].map((n) => rust.match(new RegExp(`${n}: &str = "([^"]+)"`))[1]);
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const listen = (s) => new Promise((done) => s.listen(0, "127.0.0.1", () => done(s.address().port)));

const windows = process.platform === "win32", exe = windows ? ".exe" : "";
// Windows names a host in the user's own registry: not in anybody's but CI's
if (windows && !process.env.CI) throw Error("this would change your own registry: it runs in CI");
const drivers = process.env.GECKOWEBDRIVER; // Windows and Node take any capitals
if (windows && !process.env.GECKODRIVER && !drivers) throw Error("neither GECKODRIVER nor GECKOWEBDRIVER is set: where is geckodriver.exe?");
const gecko = process.env.GECKODRIVER ?? (windows ? join(drivers, "geckodriver.exe") : "geckodriver");
if (windows && !existsSync(gecko)) throw Error(`no geckodriver at ${gecko}`);
const dir = mkdtempSync(join(tmpdir(), "commonty-fox-")), home = join(dir, "home"), socket = windows ? `\\\\.\\pipe\\commonty-fox-${process.pid}` : join(dir, "agent", "agent.sock");
const env = { ...process.env, HOME: home, COMMONTY_AGENT: socket, MOZ_HEADLESS: "1", TMPDIR: dir, PASSKEY: passkey.privateKey.export({ type: "pkcs8", format: "der" }).toString("base64url") };
const seen = []; // what the app was asked
const inside = quick && await standIn(dir, (l) => seen.push(l));
const cli = quick ? inside.command : realpathSync(join(built, `commonty-cli${exe}`));
const hosts = join(home, process.platform === "darwin" ? "Library/Application Support/Mozilla/NativeMessagingHosts" : ".mozilla/native-messaging-hosts");
mkdirSync(hosts, { recursive: true });
writeFileSync(join(hosts, `${HOST}.json`), JSON.stringify({ name: HOST, description: "A test", path: cli, type: "stdio", allowed_extensions: [ID] }));
const named = `HKCU\\Software\\Mozilla\\NativeMessagingHosts\\${HOST}`;
if (windows) execFileSync("reg", ["add", named, "/ve", "/d", join(hosts, `${HOST}.json`), "/f"]);

// ---- the made-up sites ----
execFileSync("openssl", ["req", "-x509", "-newkey", "rsa:2048", "-nodes", "-days", "2", "-subj", "/CN=library.test", "-keyout", join(dir, "k.pem"), "-out", join(dir, "c.pem")], { stdio: "ignore" });
const form = `<form action="/none"><label>User name <input name="username" id="u"></label><br><br><label>Password <input type="password" name="password" id="p"></label><button>Sign in</button></form>`;
const page = (body) => `<!doctype html><title>Library</title><style>body{font:18px Georgia;margin:60px;height:900px}input{height:40px;width:340px}</style>${body}`;
const cover = `<div id="c" popover="manual" style="pointer-events:none;inset:0;width:100%;height:100%;margin:0;border:0;background:#fff">Win a prize</div>`;
// a sign-in window in one full-screen part in another. In Firefox nothing outside the last such part
// takes a press, so the menu, which goes into the window, is the one thing of ours that can lie
// under a part and be pressed. Leaving full screen moves the page's edges, which ends the menu;
// the outer part asked for again goes over everything without that, and every press goes through it.
// A hair short of opaque: Firefox leaves out all that is under an opaque one, the menu too
const full = (form) => `<style>.through, .through *, ::backdrop { pointer-events: none; }</style><div id="a" style="background:#fffffffe"><button id="one" style="width:120px" onclick="a.requestFullscreen()">One</button><div id="b" style="background:#fffffffe"><button id="two" style="width:120px" onclick="b.requestFullscreen()">Two</button><dialog id="d" style="width:700px;height:400px">${form}</dialog></div></div>`;
const PAGES = {
  "/full": page(full(form)),
  "/qr": page('<img src="/qr.png" width="160" alt="">'),
  "/": page(form), "/none": page("<p>Words</p>"),
  "/later": page(`<button id="b" onclick='document.body.insertAdjacentHTML("beforeend", ${JSON.stringify(form)})'>Sign in</button>`),
  "/code": page(`<label>Verification code <input id="u" name="code" inputmode="numeric" maxlength="6" autocomplete="one-time-code"></label>`),
  "/odd": page(`<div><label>Reference <input id="u" name="q1"></label><br><br><label>Security code <input id="p" type="password" name="q2" autocomplete="cc-csc"></label><button>Go</button></div>`),
  "/card": page(`<form onsubmit="return false"><label>Name on card <input id="n" name="ccname"></label><br><br><label>Card number <input id="c" name="cardnumber" inputmode="numeric"></label><br><br><label>Expiry <input id="x" name="exp-date" placeholder="MM/YY"></label></form>`),
  "/address": page(`<form onsubmit="return false"><label>First name <input id="g" autocomplete="given-name"></label><br><br><label>Last name <input id="f" autocomplete="family-name"></label><br><br><label>City <input id="t" autocomplete="address-level2"></label><br><br><label>Country <select id="k" autocomplete="country"><option value="">-</option><option value="ES">Spain</option></select></label><input autocomplete="tel" id="hid" style="position:absolute;left:-900px"></form>`),
  "/closed": page(`<div id="h"></div><script>const r = h.attachShadow({ mode: "closed" }); r.innerHTML = ${JSON.stringify(form)}; window.values = () => [r.querySelector("#u").value, r.querySelector("#p").value]; window.at = (s) => r.querySelector(s).getBoundingClientRect();</script>`),
  "/cover": page(`${form}${cover}`),
  "/cover-old": page(`${form}${cover}<script>c.showPopover()</script>`),
  "/toast": page(`${form}<div id="c" popover="manual" style="inset:auto 0 0 auto;margin:0">Saved</div>`),
  "/popover": page(`<div id="d" popover="manual" style="width:600px;height:400px">${form}</div><script>d.showPopover()</script>`),
  "/frame": page(`<iframe id="f" src="/" width="700" height="400"></iframe>`),
  "/deep": page(`<iframe id="f" src="/frame" width="900" height="700"></iframe>`),
  // a sign-in nobody sees; the page hears what its frame says before we do, and says it again in the name of a frame in sight
  "/lies": page(`<iframe id="f" src="/" width="700" height="400" style="opacity:0.01"></iframe><br><iframe id="seen" src="/none" width="600" height="150"></iframe>
<script>addEventListener("message", (e) => { if (window.heard || !e.data?.commonty) return; window.heard = true; dispatchEvent(new MessageEvent("message", { data: e.data, source: seen.contentWindow })); }, true)</script>`),
  "/foreign": page(`<iframe id="f" src="https://library.test/" width="700" height="400"></iframe>`),
};
const served = (q, a) => { if (new URL(q.url, "https://x").pathname === "/qr.png") return a.writeHead(200, { "content-type": "image/png" }).end(Buffer.from(png, "base64")); const b = PAGES[new URL(q.url, "https://x").pathname]; a.writeHead(b ? 200 : 404, { "content-type": "text/html; charset=utf-8" }); a.end(b ?? ""); };
const tls = createServer({ key: readFileSync(join(dir, "k.pem")), cert: readFileSync(join(dir, "c.pem")) }, served), plain = createPlain(served);
const [tlsPort, plainPort] = [await listen(tls), await listen(plain)];
// every name the browser asks for ends here: *.test at the pages above, all else nowhere
const proxy = createPlain((q, a) => { const u = new URL(q.url); if (!u.hostname.endsWith(".test")) { a.writeHead(502); return a.end(); } served(q, a); });
proxy.on("connect", (q, s) => {
  s.on("error", () => {});
  if (!/\.test:443$/.test(q.url)) return s.end("HTTP/1.1 502 no\r\n\r\n");
  const t = connect(tlsPort, "127.0.0.1", () => { s.write("HTTP/1.1 200 ok\r\n\r\n"); t.pipe(s); s.pipe(t); });
  t.on("error", () => s.destroy());
});
const proxyPort = await listen(proxy);

// ---- the stand-in app ----
let child, tell;
const start = () => inside || new Promise((ready) => {
  child = spawn(realpathSync(join(built, `examples/passwords_stand_in${exe}`)), [socket, cli], { env, stdio: ["pipe", "pipe", "inherit"] });
  let rest = "";
  child.stdout.on("data", (d) => { const lines = (rest + d).split("\n"); rest = lines.pop(); for (const l of lines) l === "ready" ? ready() : l === "done" ? tell?.() : seen.push(l); });
});
const say = (w) => inside ? inside.say(w) : new Promise((done) => { tell = done; child.stdin.write(`${w}\n`); });

// ---- the browser, by its own driver ----
const free = createTcp(), port = await listen(free); free.close();
const driver = spawn(gecko, ["--port", String(port), "--websocket-port", "0", "--allow-system-access", ...(process.env.FIREFOX ? ["--binary", process.env.FIREFOX] : [])], { env, stdio: "ignore" });
let session = "";
const call = async (method, path, body) => {
  const r = await fetch(`http://127.0.0.1:${port}${session}${path}`, { method, headers: { "content-type": "application/json" }, body: body && JSON.stringify(body) });
  const v = (await r.json()).value;
  if (!r.ok) throw Error(`${path}: ${v.message}`);
  return v;
};
const run = (script, ...args) => call("POST", "/execute/sync", { script, args });
const visit = async (path, host = "https://library.test") => { await call("POST", "/url", { url: `${host}${path}` }); await wait(500); };
const press = async (x, y) => { await call("POST", "/actions", { actions: [{ type: "pointer", id: "m", actions: [{ type: "pointerMove", x: Math.round(x), y: Math.round(y), duration: 30 }, { type: "pointerDown", button: 0 }, { type: "pointerUp", button: 0 }] }] }); };
const key = (...keys) => call("POST", "/actions", { actions: [{ type: "key", id: "k", actions: keys.flatMap((value) => [{ type: "keyDown", value }, { type: "keyUp", value }]) }] });
const [TAB, ENTER, ESCAPE, DOWN] = ["\uE004", "\uE007", "\uE00C", "\uE015"];
const at = (sel) => run("const r = (window.at ?? ((s) => document.querySelector(s).getBoundingClientRect()))(arguments[0]); return { x: r.x, y: r.y, width: r.width, height: r.height }", sel);
const on = async (sel) => { const r = await at(sel); await press(r.x + 40, r.y + r.height / 2); };
const values = () => run("return window.values?.() ?? ['#u', '#p'].map((s) => document.querySelector(s)?.value ?? null)");
// our box, as anyone sees it: something in the top layer that the page did not put there
const box = () => run("const b = [...document.querySelectorAll(':popover-open')].find((e) => !e.id); if (!b) return null; const r = b.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }");
const until = async (f, what) => { for (let i = 0; i < 80; i++) { const v = await f(); if (v) return v; await wait(50); } assert.fail(`never: ${what}; the app saw ${JSON.stringify(seen)}`); };
const up = async () => { const b = await until(async () => { const b = await box(); return b?.height > 30 && b; }, "the menu"); await wait(500); return box(); };
const none = async () => { await wait(700); assert.equal(await box(), null, "no menu"); };
const row = async (n = 0) => { const b = await up(); await press(b.x + 60, b.y + 28 + n * 52); };
const filled = async () => { await until(async () => (await values())[1], "filled"); return values(); };
// in the browser's own window, for what is no page: its right-click menu, its bar, the popup
const own = async (f) => { await call("POST", "/moz/context", { context: "chrome" }); try { return await f(); } finally { await call("POST", "/moz/context", { context: "content" }); } };
// what is in the frame's fields, of whatever address it is
const framed = async () => { const f = await run("return document.querySelector('#f')"); await call("POST", "/frame", { id: f }); try { return await values(); } finally { await call("POST", "/frame", { id: null }); } };
const inFrame = async (path, site) => { await visit(path, site); await wait(300); const f = await at("#f"); await press(f.x + 180, f.y + 80); };
const shot = async (name) => { if (shots) writeFileSync(join(shots, `firefox-${name}.png`), Buffer.from(await call("GET", "/screenshot"), "base64")); };
const kept = () => seen.filter((l) => l.startsWith("keep"));
const popupThere = () => own(() => run("const b = [...document.querySelectorAll('.webextension-popup-browser')].find((b) => b.currentURI?.spec.endsWith('/popup.html')); if (!b || b.closest('panel').state !== 'open') return null; const r = b.getBoundingClientRect(); return { x: r.x, y: r.y, width: r.width, height: r.height }"));
// as the keys are on this system, by the manifest
const popupKey = () => {
  const keys = JSON.parse(readFileSync(join(root, "app/extension/manifest.json"), "utf8")).commands._execute_action.suggested_key;
  const down = (keys[{ linux: "linux", darwin: "mac" }[process.platform]] ?? keys.default).split("+").map((k) => ({ Ctrl: "\uE009", Command: "\uE03D", Shift: "\uE008" })[k] ?? k.toLowerCase());
  return own(() => call("POST", "/actions", { actions: [{ type: "key", id: "k", actions: [...down.map((value) => ({ type: "keyDown", value })), ...[...down].reverse().map((value) => ({ type: "keyUp", value }))] }] }));
};

const TESTS = {
  "nothing before a press": async () => {
    await visit("/");
    await run("const u = document.querySelector('#u'); u.focus(); u.click(); u.dispatchEvent(new MouseEvent('click', { bubbles: true }))");
    await none();
    assert.deepEqual(seen, [], "the app was not asked");
  },
  "pressed, chosen, filled": async () => {
    await visit("/"); await on("#u"); await up(); await shot("menu"); await row(1);
    assert.deepEqual(await filled(), ["family@moreno.test", "made-up-family"]);
    await none();
  },
  "by the keyboard": async () => {
    await visit("/"); await key(TAB); await up(); await key(DOWN); await wait(100); await key(ENTER);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
    await on("#p"); await up(); await key(ESCAPE); await none();
  },
  "a form put in later, and one in a closed shadow root": async () => {
    await visit("/later"); await on("#b"); await on("#u"); await row(0);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
    await visit("/closed"); await on("#u"); await row(0);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
  },
  "another site gets nothing, its frame neither": async () => {
    await visit("/", "https://evil.test"); await on("#u"); await none();
    await visit("/foreign", "https://evil.test"); const f = await at("#f"); await press(f.x + 180, f.y + 80); await none();
    // two frames deep: what lies over the inner one, the window's page cannot tell
    await visit("/deep"); await wait(300); await press(f.x + 60 + 180, f.y + 60 + 80); await none();
    assert.deepEqual(seen.filter((l) => /^(fill|code) /.test(l)), []);
  },
  "in a frame of the site": async () => {
    await inFrame("/frame"); await up(); await shot("frame"); await row(1);
    await until(async () => (await framed())[1], "filled");
    assert.deepEqual(await framed(), ["family@moreno.test", "made-up-family"]);
    await none();
    // by the keys
    await inFrame("/frame"); await up(); await key(DOWN); await wait(100); await key(ENTER);
    await until(async () => (await framed())[1], "filled");
    assert.deepEqual(await framed(), ["ana.moreno", "made-up-ana"]);
    await inFrame("/frame"); await up(); await key(ESCAPE); await none();
  },
  "in a frame of the site's at another address": async () => {
    await inFrame("/foreign", "https://www.library.test"); const b = await up(); seen.length = 0;
    await press(b.x + 60, b.y + 28); await wait(400);
    assert.deepEqual([await framed(), seen.filter((l) => l.startsWith("fill "))], [["", ""], []], "one press only says whose it is");
    await shot("frame-of-another-address");
    await press(b.x + 60, b.y + 28);
    await until(async () => (await framed())[1], "filled on the second");
    await inFrame("/foreign", "https://www.library.test"); await up();
    await key(DOWN); for (let i = 0; i < 3; i++) { await key(ENTER); await wait(350); }
    assert.deepEqual(await framed(), ["", ""], "no key fills");
  },
  "a frame that is covered, faded or gone takes no press": async () => {
    for (const [say, does] of [
      ["the menu covered", "const c = document.createElement('div'); c.popover = 'manual'; c.style.cssText = 'pointer-events:none;inset:0;width:100%;height:100%;margin:0;border:0;background:#fff'; document.body.append(c); c.showPopover()"],
      ["the frame faded", "f.style.opacity = '0.02'"],
      ["the frame under something", "const c = document.createElement('div'); c.style.cssText = 'position:fixed;inset:0;background:#fff;z-index:9'; document.body.append(c)"],
      ["the frame gone", "f.remove()"],
    ]) {
      await inFrame("/frame"); const b = await up(); seen.length = 0;
      await run(does); await press(b.x + 60, b.y + 28); await wait(600);
      assert.deepEqual(seen.filter((l) => l.startsWith("fill ")), [], say);
      if (say !== "the frame gone") assert.deepEqual(await framed(), ["", ""], say);
    }
  },
  "a page that speaks in another frame's name is not heard": async () => {
    await inFrame("/lies");
    await until(() => run("return window.heard === true"), "the page heard the frame");
    await none();
  },
  "a new login is saved, after a press": async () => {
    await visit("/"); await on("#u"); await up(); await key(ESCAPE); await key(..."dee"); await key(TAB); await key(..."made-up-dee"); await key(ENTER);
    await until(async () => (await run("return location.pathname")) === "/none", "sent");
    const b = await up();
    assert.deepEqual(kept(), [], "nothing is saved before the press");
    await shot("save");
    // its button is the last thing in it
    for (let y = b.y + b.height - 24; !kept().length && y > b.y + 60; y -= 24) { await press(b.x + b.width - 50, y); await wait(250); }
    assert.equal(kept()[0], 'keep https://library.test dee made-up-dee "library.test" None');
  },
  "a password pasted on another site": async () => {
    await visit("/", "https://evil.test"); await on("#u"); await key(..."made-up-bank");
    const held = (k) => call("POST", "/actions", { actions: [{ type: "key", id: "k", actions: [{ type: "keyDown", value: CTRL }, { type: "keyDown", value: k }, { type: "keyUp", value: k }, { type: "keyUp", value: CTRL }] }] });
    const CTRL = process.platform === "darwin" ? "\uE03D" : "\uE009";
    await held("a"); await held("x"); await on("#p"); await held("v");
    const b = await up();
    assert.deepEqual(await values(), ["", "made-up-bank"]);
    await shot("pasted");
    for (let y = b.y + b.height - 24; (await values())[1] && y > b.y + 60; y -= 24) { await press(b.x + b.width - 50, y); await wait(250); }
    assert.deepEqual(await values(), ["", ""], "taken out");
  },
  "a one-time code": async () => { await visit("/code"); await on("#u"); await row(0); await until(async () => /^\d{6}$/.test((await values())[0]), "the code"); },
  "a covered menu takes no press": async () => {
    for (const [path, say, does] of [
      ["/cover", "raised over it", "c.showPopover()"],
      ["/cover-old", "there before, and raised again", "c.hidePopover(); c.showPopover()"],
      ["/", "faded", "[...document.querySelectorAll(':popover-open')].forEach((e) => e.style.setProperty('opacity', '0.02', 'important'))"],
      ["/", "clipped", "[...document.querySelectorAll(':popover-open')].forEach((e) => e.style.setProperty('clip-path', 'inset(0 0 99% 0)', 'important'))"],
      ["/cover", "raised again and again", "const f = () => { c.hidePopover(); c.showPopover(); requestAnimationFrame(f); }; f()"],
    ]) {
      await visit(path); await on("#u"); const b = await up();
      await run(does); await press(b.x + 60, b.y + 28); await key(DOWN, ENTER); await wait(500);
      assert.deepEqual(await values(), ["", ""], say);
    }
  },
  "a menu under what went back to full screen takes no press": async () => {
    const now = (id) => until(() => run("return document.fullscreenElement?.id === arguments[0]", id), `${id} in full screen`);
    await visit("/full"); await on("#one"); await now("a"); await wait(400); await on("#two"); await now("b"); await wait(400);
    await run("d.showModal()"); await wait(200); await on("#u"); const b = await up();
    await run(`window.went = {}; const at = (k) => { went[k] = performance.now(); };
      addEventListener("fullscreenchange", () => at("full"), true);
      addEventListener("beforetoggle", (e) => { if (!e.target.id && e.newState === "open") at("up"); }, true);
      document.querySelector("#u").addEventListener("input", () => at("filled"));
      addEventListener("submit", (e) => e.preventDefault());
      a.className = "through"; a.requestFullscreen()`); await now("a");
    // at once: ours goes up again, and once it has been seen anew a press counts. A slow
    // machine presses only then: what was filled must have waited for both
    await press(b.x + 60, b.y + 28); await key(DOWN, ENTER); await wait(500);
    const got = await values(), went = await run("return went");
    if (got.some(Boolean)) assert.ok(went.up >= went.full && went.filled - went.up >= 250, `filled through a menu not seen anew: ${JSON.stringify(went)}`);
    await run("return document.exitFullscreen().catch(() => {})"); await wait(300);
  },
  "what a page raises elsewhere is in nobody's way for long": async () => {
    await visit("/toast"); await on("#u"); await up(); await run("c.showPopover()"); await wait(600); await row(0);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
    await visit("/popover"); await on("#u"); await row(0);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
  },
  "the page learns no item": async () => {
    await visit("/"); await on("#u"); await up();
    const got = await run("return document.documentElement.outerHTML + JSON.stringify(performance.getEntries()) + [...document.querySelectorAll(':popover-open')].map((e) => String(e.shadowRoot) + JSON.stringify(e.dataset))");
    assert.ok(!/Ana|made-up|moreno|moz-extension/.test(got), "nothing of a login, nor our address");
  },
  "the browser's right-click menu, on a field": async () => {
    const choose = async (sel, what) => {
      const r = await at(sel), x = Math.round(r.x + 40), y = Math.round(r.y + r.height / 2);
      await call("POST", "/actions", { actions: [{ type: "pointer", id: "m", actions: [{ type: "pointerMove", x, y }, { type: "pointerDown", button: 2 }, { type: "pointerUp", button: 2 }] }] });
      await until(() => own(() => run("return document.getElementById('contentAreaContextMenu').state === 'open'")), "the browser's menu");
      // ours is a menu in that one
      await own(() => run("document.getElementById('passwords_commonty_org-menuitem-0').openMenu(true); return null")); await wait(300);
      await own(() => run("const e = document.getElementById(`passwords_commonty_org-menuitem-_${arguments[0]}`); e.closest('menupopup').activateItem(e); return null", what));
    };
    // a form the finder misses: nothing by itself, a login by hand
    await visit("/odd"); await on("#p"); await none();
    await choose("#p", "login"); await up(); await shot("right-click");
    assert.deepEqual(await values(), ["", ""], "nothing before a press");
    await row(0);
    assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
    await visit("/odd", "https://evil.test"); await choose("#p", "login"); await up(); await row(0); await wait(400);
    assert.deepEqual(await values(), ["", ""], "another site gets nothing");
  },
  "the popup, by its button and by its key": async () => {
    const button = async () => {
      await own(() => run("gUnifiedExtensions.togglePanel(new MouseEvent('click')); return null")); await wait(600);
      const r = await own(() => run("const r = document.getElementById('passwords_commonty_org-BAP').getBoundingClientRect(); return { x: r.x, y: r.y, height: r.height }"));
      await own(() => press(r.x + 40, r.y + r.height / 2));
    };
    for (const open of [button, popupKey]) {
      await visit("/"); await open();
      await until(popupThere, "the popup"); await wait(900);
      const b = await popupThere();
      // the first login of the site, under the search
      for (let y = b.y + 100; !(await values())[1] && await popupThere() && y < b.y + b.height; y += 16) { await own(() => press(b.x + 90, y)).catch(() => {}); await wait(300); }
      assert.deepEqual(await filled(), ["ana.moreno", "made-up-ana"]);
    }
  },
  // by the keys alone: past the first login to the second's parts, the code on the page, and Add
  "a code's QR picture, from the popup": async () => {
    await visit("/qr"); seen.length = 0;
    const type = (value, n = 1) => own(() => call("POST", "/actions", { actions: [{ type: "key", id: "k", actions: Array.from({ length: n }, () => [{ type: "keyDown", value }, { type: "keyUp", value }]).flat() }] }));
    await popupKey(); await until(popupThere, "the popup"); await wait(900);
    // from the search on: where the keys begin is Firefox's own choice
    const b = await popupThere(); await own(() => press(b.x + 90, b.y + 90));
    await type(TAB, 4); await type(ENTER); await wait(200);
    await type(TAB, 3); await type(ENTER);
    await until(() => seen.some((l) => l.startsWith("picture https://library.test family")), "the picture read"); await wait(400);
    const codes = () => seen.filter((l) => l.startsWith("codes kept"));
    assert.deepEqual(codes(), [], "nothing before the second press");
    await type(TAB); await type(ENTER);
    await until(() => codes().length, "kept");
    assert.deepEqual(codes(), ["codes kept otpauth://totp/Shop:ana%40shop.example?secret=GEZDGNBVGY3TQOJQ&issuer=Shop"]);
    await say("codes gone"); await key(ESCAPE);
  },
  "a card after a yes in Commonty, and an address": async () => {
    const has = (...ids) => run("return arguments[0].map((i) => document.getElementById(i).value)", ids);
    const questions = () => seen.filter((l) => l.startsWith("asked") && l.includes("give library.test"));
    await say("lock"); await say("unlock");
    await visit("/card"); seen.length = 0; await on("#c"); await up(); await shot("card");
    assert.deepEqual([await has("n", "c", "x"), questions()], [["", "", ""], []], "nothing before the press");
    await row(0); await until(async () => (await has("c"))[0], "filled");
    assert.deepEqual(await has("n", "c", "x"), ["Ana Moreno", "4111111111111111", "08/30"]);
    assert.match(questions().join(), /your card “Everyday”: number, expiry date and name on it"/);
    await say("deny"); await visit("/card"); seen.length = 0; await on("#c"); await row(0);
    await until(() => questions().length === 1, "asked again"); await wait(300);
    assert.deepEqual([await has("n", "c", "x"), seen.some((l) => l.startsWith("gave"))], [["", "", ""], false], "a no gives nothing");
    await say("allow"); await say("lock"); await say("unlock");
    await visit("/address"); await on("#g"); await row(0); await until(async () => (await has("g"))[0], "filled");
    assert.deepEqual(await has("g", "f", "t", "k", "hid"), ["Ana", "Moreno", "Madrid", "ES", ""], "and nothing nobody sees");
  },
  "makes a passkey": async () => {
    const make = () => run(`window.got = null; navigator.credentials.create({ publicKey: { challenge: new TextEncoder().encode("made-up-challenge"), rp: { id: "library.test", name: "Library" }, user: { id: new Uint8Array(8).fill(7), name: "ana.moreno", displayName: "Ana" }, pubKeyCredParams: [{ type: "public-key", alg: -7 }] } }).then((c) => { window.got = { ...c.toJSON(), is: c instanceof PublicKeyCredential }; }, (e) => { window.got = { error: e.name }; })`);
    const made = () => seen.filter((l) => l.startsWith("made a passkey"));
    await visit("/none"); await press(300, 400); await make();
    const b = await up(); await shot("passkey-new");
    assert.deepEqual(made(), [], "nothing before the press");
    // its button is the last thing in it
    await press(b.x + b.width - 60, b.y + b.height - 32);
    const v = await until(() => run("return window.got"), "an outcome");
    assert.deepEqual([v.is, v.type, made()], [true, "public-key", ["made a passkey library.test ana"]], JSON.stringify(v));
    assert.deepEqual(JSON.parse(Buffer.from(v.response.clientDataJSON, "base64url")), { type: "webauthn.create", challenge: Buffer.from("made-up-challenge").toString("base64url"), origin: "https://library.test", crossOrigin: false });
  },
  "signs in with a passkey": async () => {
    await visit("/none"); await press(300, 400);
    await run(`window.got = null; navigator.credentials.get({ publicKey: { challenge: new TextEncoder().encode("made-up-challenge"), rpId: "library.test", userVerification: "preferred" } }).then((c) => { window.got = { ...c.toJSON(), is: c instanceof PublicKeyCredential }; }, (e) => { window.got = { error: e.name }; })`);
    const b = await up(); await shot("passkey");
    assert.ok(!seen.some((l) => l.startsWith("signed")), "nothing signed before the press");
    await press(b.x + 80, b.y + 76);
    const v = await until(() => run("return window.got"), "an outcome");
    assert.equal(v.is, true, JSON.stringify(v));
    const [data, client] = [v.response.authenticatorData, v.response.clientDataJSON].map((s) => Buffer.from(s, "base64url")), sha = (b) => createHash("sha256").update(b).digest();
    assert.deepEqual(JSON.parse(client), { type: "webauthn.get", challenge: Buffer.from("made-up-challenge").toString("base64url"), origin: "https://library.test", crossOrigin: false });
    assert.ok(verify("sha256", Buffer.concat([data, sha(client)]), passkey.publicKey, Buffer.from(v.response.signature, "base64url")));
    // no frame and no other site has one
    await visit("/none", "https://evil.test"); await press(300, 400);
    await run(`window.got = null; navigator.credentials.get({ publicKey: { challenge: new Uint8Array(20), rpId: "library.test" } }).then(() => { window.got = "signed"; }, (e) => { window.got = e.name; })`);
    assert.equal(await until(() => run("return window.got"), "the browser's no"), "SecurityError");
    await none();
  },
  "locked: said, and nothing filled": async () => {
    await visit("/"); await say("lock"); await on("#u"); await up(); await shot("locked");
    assert.deepEqual(await values(), ["", ""]);
    assert.ok(!seen.some((l) => /window/.test(l)), "no window comes up by itself");
    await say("unlock");
  },
};

let failed = 0, n = 0;
try {
  await start(); await say("unlock"); await wait(500);
  const s = await call("POST", "/session", { capabilities: { alwaysMatch: { acceptInsecureCerts: true, "moz:firefoxOptions": { args: ["-headless", "--width=1100", "--height=900"], prefs: {
    "network.proxy.type": 1, "network.proxy.http": "127.0.0.1", "network.proxy.http_port": proxyPort, "network.proxy.ssl": "127.0.0.1", "network.proxy.ssl_port": proxyPort, "network.proxy.no_proxies_on": "",
    "network.proxy.failover_direct": false, "dom.security.https_first": false } } } } });
  session = `/session/${s.sessionId}`;
  await call("POST", "/moz/addon/install", { path: process.env.EXTENSION ?? join(root, "app/extension"), temporary: true });
  await wait(500);
  // the quick stand-in has no passkeys, cards or pictures
  for (const [name, f] of Object.entries(TESTS).filter(([name]) => !(quick && /passkey|a card|QR/.test(name)) && (!only || name.includes(only)))) {
    n++; seen.length = 0;
    const began = performance.now();
    try { await f(); console.log(`ok   ${name}, ${((performance.now() - began) / 1000).toFixed(1)} s`); }
    catch (e) { failed++; await shot(`failed-${n}`).catch(() => {}); console.log(`FAIL ${name}\n     ${String(e.stack ?? e).split("\n").slice(0, 7).join("\n     ")}`); }
  }
  console.log(`${n - failed} of ${n}, Firefox ${s.capabilities.browserVersion}`);
} finally {
  if (session) await call("DELETE", "").catch(() => {});
  driver.kill(); child?.stdin.end("end\n");
  for (const x of [tls, plain, proxy]) x.close();
  if (windows) execFileSync("reg", ["delete", named, "/f"]);
  rmSync(dir, { recursive: true, force: true, maxRetries: 5 });
}
process.exit(failed || !n ? 1 : 0);
