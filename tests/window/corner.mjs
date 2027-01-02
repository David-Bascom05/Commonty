// Monty's corner in a real window (docs/design/monty.md, Tucking and
// peeking): tucked, not one pixel of him is left; the strip at the edge
// brings him back by mouse, keyboard and touch, after a restart too, and
// never opens the panel; he never moves, and what stands in his corner makes
// room, with one shove.
//   node corner.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers; nothing is asked of any network.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { mkdtemp, readFile, writeFile, mkdir } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { inflateSync } from "node:zlib";

const TYPES = { ".html": "text/html", ".js": "text/javascript", ".mjs": "text/javascript", ".css": "text/css", ".svg": "image/svg+xml", ".woff2": "font/woff2" };

// the app as the page knows it: unlocked, a few apps, an empty corner; what
// was asked of Monty is kept in window.__asked
const APP = `
  window.__asked = [];
  window.__face = { face: null, hat: null };
  window.__TAURI__ = { core: { convertFileSrc: () => "photo://localhost/", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["mail", "files", "photos", "movies"], settings: {} });
    if (name === "monty") {
      window.__asked.push(args.action.do);
      if (args.action.do === "shown") return Promise.resolve({ kept: { day: 9, wait: 900 } });
      if (args.action.do === "face") window.__told = args.action;
      if (args.action.do === "face") return Promise.resolve({ ...window.__face, tucked: false });
      if (args.action.do === "send") return Promise.resolve({ events: [{ t: "no-model" }] });
      return Promise.resolve({});
    }
    return new Promise(() => {});
  } } };`;

export async function serve(web, script = "") {
  const server = createServer(async (req, res) => {
    const path = normalize(decodeURIComponent(new URL(req.url, "http://x").pathname)).replace(/^\/+/, "") || "index.html";
    try {
      const bytes = await readFile(join(web, path));
      res.writeHead(200, { "content-type": TYPES[extname(path)] ?? "application/octet-stream", "content-security-policy": `default-src 'self'; script-src 'self' ${script}; img-src 'self' data:; media-src blob:; object-src 'none'` });
      res.end(bytes);
    } catch { res.writeHead(404); res.end(); }
  });
  await new Promise((done) => server.listen(0, "127.0.0.1", done));
  return { url: `http://127.0.0.1:${server.address().port}/`, close: () => server.close() };
}

// the longest one command to the browser may take, a page's own awaited work included
const ANSWER = 90000;

// a headless browser on its DevTools pipe, with a profile of its own
export async function browser(chromium) {
  const profile = await mkdtemp(join(tmpdir(), "corner-"));
  const child = spawn(chromium, ["--headless=new", "--no-sandbox", "--disable-gpu", "--disable-dev-shm-usage", "--mute-audio", "--no-first-run",
    // a mouse, where the machine running this has none
    "--blink-settings=primaryHoverType=2,availableHoverTypes=2,primaryPointerType=4,availablePointerTypes=4",
    "--disable-background-networking", "--disable-component-update", "--disable-sync", "--host-resolver-rules=MAP * ~NOTFOUND, EXCLUDE 127.0.0.1",
    `--user-data-dir=${profile}`, "--remote-debugging-pipe", "about:blank"], { stdio: ["ignore", "ignore", "pipe", "pipe", "pipe"] });
  // Chromium's own last words, said with any error it causes
  let said = [];
  child.stderr.setEncoding("utf8").on("data", (d) => { said = [...said, ...d.split("\n").filter(Boolean)].slice(-12); });
  const words = () => (said.length ? `; it said:\n  ${said.join("\n  ")}` : "");
  const waiting = new Map();
  let id = 0, rest = "", ended = null;
  // a browser that crashed or stopped answering is an error at once, never a wait
  const end = (why) => { ended ??= why; for (const w of waiting.values()) w.fail(new Error(`${w.method}: ${why}`)); waiting.clear(); };
  child.once("exit", (code, signal) => setTimeout(() => end(`Chromium ended (${signal ?? `exit ${code}`})${words()}`), 50));
  child.once("error", (e) => end(`Chromium did not start: ${e.message}`));
  child.stdio[3].on("error", (e) => setTimeout(() => end(`Chromium's pipe: ${e.message}${words()}`), 300));
  child.stdio[4].setEncoding("utf8").on("data", (d) => {
    const parts = (rest + d).split("\0");
    rest = parts.pop();
    for (const p of parts) {
      const m = JSON.parse(p);
      const w = waiting.get(m.id);
      if (!w) continue;
      waiting.delete(m.id);
      if (m.error) w.fail(new Error(`${w.method}: ${m.error.message}`)); else w.done(m.result);
    }
  });
  const send = (method, params = {}, sessionId) => new Promise((done, fail) => {
    if (ended) return fail(new Error(`${method}: ${ended}`));
    const n = ++id, timer = setTimeout(() => { waiting.delete(n); fail(new Error(`${method}: no answer from Chromium in ${ANSWER / 1000} s${words()}`)); }, ANSWER);
    waiting.set(n, { method, done: (r) => { clearTimeout(timer); done(r); }, fail: (e) => { clearTimeout(timer); fail(e); } });
    child.stdio[3].write(`${JSON.stringify({ id: n, method, params, sessionId })}\0`);
  });
  return { send, close: async () => { if (ended) return; const over = new Promise((done) => child.once("exit", done)); send("Browser.close").catch(() => {}); await over; } };
}

// A page's script (page's `script`) that lets a test wait until the page has
// settled (p.settled, or window.__settled() in the page): nothing changed or
// moving in two of the screen's pictures in a row, no timer left that is due
// within 300 ms, and the same again after a request of its own has come back
// from the server, with no script come meanwhile: one the page asked for late
// is there by then. (Not Monty's timers: after every change he looks for a free
// place in his corner, which is no part of a screen.) A page that never settles
// is an error, said with why
export const SETTLES = `{
  const due = new Map(), set = window.setTimeout, clear = window.clearTimeout, ask = window.fetch.bind(window);
  window.setTimeout = (f, ms = 0, ...a) => { const n = set(() => { due.delete(n); if (typeof f === "function") f(...a); }, ms); if (ms <= 300 && !new Error().stack.includes("/monty/")) due.set(n, f); return n; };
  window.clearTimeout = (n) => { due.delete(n); clear(n); };
  let changes = 0;
  new MutationObserver((l) => { changes += l.length; }).observe(document, { subtree: true, childList: true, attributes: true, characterData: true });
  performance.setResourceTimingBufferSize(100000);
  const moving = () => document.getAnimations().filter((a) => a.playState === "running" && a.effect.getComputedTiming().endTime !== Infinity);
  const come = () => performance.getEntriesByType("resource").filter((r) => !r.name.endsWith("?settled")).length;
  window.__settled = async () => {
    const from = performance.now();
    const quiet = async () => {
      for (let still = 0, was = -1; still < 2;) {
        await new Promise(requestAnimationFrame);
        still = !due.size && changes === was && !moving().length ? still + 1 : 0;
        was = changes;
        if (performance.now() - from > 10000) throw new Error("the page does not settle: " + [...due.values(), ...moving().map((a) => a.animationName ?? a.transitionProperty), changes + " changes"].join("; ").slice(0, 600));
      }
      return changes + " " + come();
    };
    for (let one = await quiet(), two; ; one = two) {
      await ask("/index.html?settled", { cache: "no-store" }).then((r) => r.text());
      two = await quiet();
      if (one === two) return;
    }
  };
}`;

export async function page(b, { width = 1000, height = 700, scale = 1, coarse = false, dark = false, still = false, script = "" } = {}) {
  // in a window of its own: of a window's tabs only the one in front is drawn at full speed
  const { targetId } = await b.send("Target.createTarget", { url: "about:blank", newWindow: true });
  const { sessionId } = await b.send("Target.attachToTarget", { targetId, flatten: true });
  const send = (method, params) => b.send(method, params, sessionId);
  await send("Page.enable");
  await send("Emulation.setFocusEmulationEnabled", { enabled: true });
  await send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: scale, mobile: coarse });
  if (coarse) await send("Emulation.setTouchEmulationEnabled", { enabled: true, maxTouchPoints: 1 });
  await send("Emulation.setEmulatedMedia", { features: [{ name: "prefers-color-scheme", value: dark ? "dark" : "light" },
    { name: "prefers-reduced-motion", value: still ? "reduce" : "no-preference" }] });
  if (script) await send("Page.addScriptToEvaluateOnNewDocument", { source: script });
  const run = async (expression) => {
    let r = await send("Runtime.evaluate", { expression });
    const id = r.result.objectId;
    // the answer is held by name while it is waited for: a promise nothing in
    // the page holds may be collected before it
    if (id && !r.exceptionDetails) {
      r = await send("Runtime.callFunctionOn", { objectId: id, functionDeclaration: "function () { return this; }", awaitPromise: true, returnByValue: true })
        .catch((e) => { throw new Error(`${expression.slice(0, 300)}: ${e.message}`); });
      send("Runtime.releaseObject", { objectId: id }).catch(() => {});
    }
    if (r.exceptionDetails) throw new Error(`${expression}: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
    return r.result.value;
  };
  const until = async (expression, what = expression) => {
    for (const end = Date.now() + 20000; Date.now() < end; await new Promise((r) => setTimeout(r, 25))) {
      if (await run(expression).catch(() => false)) return;
    }
    throw new Error(`never: ${what}`);
  };
  const mouse = (type, x, y) => send("Input.dispatchMouseEvent", { type, x, y, button: type === "mouseMoved" ? "none" : "left", clickCount: type === "mouseMoved" ? 0 : 1 });
  return {
    send, run, until,
    open: async (url) => { await send("Page.navigate", { url }); await until("document.readyState === 'complete'"); },
    move: (x, y) => mouse("mouseMoved", x, y),
    click: async (x, y) => { await mouse("mouseMoved", x, y); await mouse("mousePressed", x, y); await mouse("mouseReleased", x, y); },
    tap: async (x, y) => { await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: [{ x, y }] }); await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }); },
    // a finger from one place to another in `ms`; `hold`: it stays there until
    // lift(); `on`: the one that stayed goes on
    finger: async (from, to, { ms = 200, hold = false, on = false } = {}) => {
      const at = ([x, y]) => [{ x: Math.round(x), y: Math.round(y) }], steps = Math.max(3, Math.round(ms / 16)), t0 = Date.now();
      if (!on) await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(from) });
      for (let i = 1; i <= steps; i++) {
        await new Promise((r) => setTimeout(r, Math.max(0, t0 + (ms * i) / steps - Date.now())));
        await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: at([0, 1].map((k) => from[k] + ((to[k] - from[k]) * i) / steps)) });
      }
      if (!hold) await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    },
    // two fingers either side of a place, from `a` pixels apart to `b`
    pinch: async ([x, y], a, b) => {
      const at = (d) => [-1, 1].map((k) => ({ x: Math.round(x + (k * d) / 2), y, id: k + 1 }));
      await send("Input.dispatchTouchEvent", { type: "touchStart", touchPoints: at(a) });
      for (let i = 1; i <= 12; i++) { await new Promise((r) => setTimeout(r, 16)); await send("Input.dispatchTouchEvent", { type: "touchMove", touchPoints: at(a + ((b - a) * i) / 12) }); }
      await send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] });
    },
    lift: () => send("Input.dispatchTouchEvent", { type: "touchEnd", touchPoints: [] }),
    key: async (key, code, text) => {
      const k = { key, code: key === " " ? "Space" : key, windowsVirtualKeyCode: code };
      await send("Input.dispatchKeyEvent", { type: "keyDown", text, ...k }); await send("Input.dispatchKeyEvent", { type: "keyUp", ...k });
    },
    // nothing moving any more, and the corner looked at again (the promise kept
    // by the page: one it does not hold may be collected before the answer)
    rest: () => run(`window.__rested = (async () => { const wait = (ms) => new Promise((r) => setTimeout(r, ms)); await wait(400);
      // what a new size changes is placed over the next frames, and on a busy machine those take longer
      for (let i = 0; i < 3; i++) await new Promise(requestAnimationFrame);
      while (document.getAnimations().some((a) => a.playState === "running" && a.effect.getComputedTiming().endTime !== Infinity)) await wait(30); })()`),
    settled: () => run("window.__settled()"),
    // the page's sandboxed frame has been drawn twice with `words` in it: it is
    // a process of its own, and may be ready after the page is
    drawn: async (words) => {
      for (const end = Date.now() + 10000; Date.now() < end; await new Promise((r) => setTimeout(r, 25))) {
        for (const f of (await b.send("Target.getTargets", { filter: [{ type: "iframe" }] })).targetInfos.filter((x) => x.parentId === targetId)) {
          const there = await (async () => {
            const { sessionId } = await b.send("Target.attachToTarget", { targetId: f.targetId, flatten: true });
            const r = await b.send("Runtime.evaluate", { expression: `new Promise((r) => requestAnimationFrame(() => requestAnimationFrame(() => r(document.body.innerText.includes(${JSON.stringify(words)})))))`, awaitPromise: true, returnByValue: true }, sessionId);
            await b.send("Target.detachFromTarget", { sessionId });
            return r.result.value;
          })().catch(() => false); // a frame that went away meanwhile
          if (there) return;
        }
      }
      throw new Error(`never drawn: a frame with ${words}`);
    },
    shot: async (clip) => Buffer.from((await send("Page.captureScreenshot", { format: "png", ...(clip ? { clip: { scale: 1, ...clip } } : {}) })).data, "base64"),
    resize: (w, h) => send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: scale, mobile: coarse }),
    close: () => b.send("Target.closeTarget", { targetId }),
  };
}

// a PNG's pixels (8 bits, RGB or RGBA, as Chromium writes them)
export function pixels(png) {
  const idat = [];
  let width, height, step;
  for (let at = 8; at < png.length;) {
    const n = png.readUInt32BE(at), kind = png.toString("latin1", at + 4, at + 8), data = png.subarray(at + 8, at + 8 + n);
    if (kind === "IHDR") { width = data.readUInt32BE(0); height = data.readUInt32BE(4); step = data[9] === 6 ? 4 : 3; }
    if (kind === "IDAT") idat.push(data);
    at += n + 12;
  }
  const raw = inflateSync(Buffer.concat(idat)), line = width * step, out = Buffer.alloc(line * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (line + 1)];
    for (let i = 0; i < line; i++) {
      const a = i >= step ? out[y * line + i - step] : 0, b = y ? out[(y - 1) * line + i] : 0, c = i >= step && y ? out[(y - 1) * line + i - step] : 0;
      const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
      const guess = [0, a, b, (a + b) >> 1, pa <= pb && pa <= pc ? a : pb <= pc ? b : c][filter];
      out[y * line + i] = raw[y * (line + 1) + 1 + i] + guess;
    }
  }
  return { width, height, step, out };
}

// how many pixels two pictures differ in
export function differ(one, two) {
  const a = pixels(one), b = pixels(two);
  if (a.width !== b.width || a.height !== b.height || a.step !== b.step) throw new Error("pictures of two sizes");
  let n = 0;
  for (let i = 0; i < a.out.length; i += a.step) if (a.out.compare(b.out, i, i + a.step, i, i + a.step)) n++;
  return n;
}

const failed = [];
let held = 0;
function hold(ok, what) {
  if (ok) held++;
  else { failed.push(what); console.error(`NOT SO: ${what}`); }
}

async function main(web, chromium, pictures) {
  const site = await serve(web);
  const b = await browser(chromium);
  const keep = async (name, png) => { if (pictures) { await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), png); } return png; };
  const up = "document.querySelector('#monty .m-btn') && !document.querySelector('#header').hidden";
  const panelOpen = "!document.querySelector('#monty .m-panel').hidden";
  const isTucked = "document.querySelector('#monty').classList.contains('m-tucked')";
  const box = (p, sel) => p.run(`(() => { const r = document.querySelector(${JSON.stringify(sel)}).getBoundingClientRect(); return { left: r.left, top: r.top, right: r.right, bottom: r.bottom }; })()`);
  // the page with him in it against the same page without: what of him shows
  const shown = async (p, name) => {
    const withHim = await keep(name, await p.shot());
    await p.run("document.querySelector('#monty').style.display = 'none'");
    const without = await p.shot();
    await p.run("document.querySelector('#monty').style.display = ''");
    return differ(withHim, without);
  };
  try {
    for (const scale of [1, 2]) {
      const p = await page(b, { scale, script: APP });
      await p.open(site.url);
      await p.until(up);
      await p.rest();
      hold(await shown(p, `out-${scale}x`) > 1500 * scale * scale, `he is there to begin with, at ${scale}x`);
      const strip = await box(p, "#monty .m-arrow");
      const at = [strip.right - 5, (strip.top + strip.bottom) / 2];

      // away with the mouse; faintly marked at first, then nothing at all
      await p.click(...at);
      await p.move(400, 300);
      hold(await p.run(isTucked), "the strip tucks him");
      await p.rest();
      const faint = await shown(p, `tucked-first-${scale}x`);
      hold(faint > 20 && faint < 400 * scale * scale, `just tucked, only the arrow shows (${faint} pixels at ${scale}x)`);
      await new Promise((r) => setTimeout(r, 6500));
      await p.rest();
      const left = await shown(p, `tucked-${scale}x`);
      hold(left === 0, `tucked, not one pixel of him shows (${left} at ${scale}x)`);

      // the pointer at the edge, at his height, finds the way back
      await p.move(...at);
      await p.rest();
      const arrow = await shown(p, `tucked-hover-${scale}x`);
      hold(arrow > 20 && arrow < 400 * scale * scale, `the arrow shows under the pointer (${arrow} pixels at ${scale}x)`);
      await p.click(...at);
      await p.rest();
      hold(!(await p.run(isTucked)) && !(await p.run(panelOpen)), "a press on the strip brings him back and opens nothing");
      await p.move(400, 300);
      await p.rest();
      hold(await shown(p, `back-${scale}x`) > 1500 * scale * scale, "and there he is");
      await p.close();
    }

    // the keyboard alone, over a restart
    let p = await page(b, { script: APP });
    await p.open(site.url);
    await p.until(up);
    await p.run("document.querySelector('#monty .m-arrow').focus()");
    await p.key("Enter", 13, "\r");
    hold(await p.run(isTucked), "Enter on the strip tucks him");
    await p.rest();
    hold(await p.run("document.querySelector('#monty .m-btn').tabIndex === -1 && getComputedStyle(document.querySelector('#monty .m-btn')).visibility === 'hidden'"), "his button is out of the keyboard's way");
    await p.close();
    p = await page(b, { script: APP });
    await p.open(site.url);
    await p.until(up);
    await p.rest();
    hold(await p.run(isTucked), "still tucked after a restart");
    const arrowAt = "Number(getComputedStyle(document.querySelector('#monty .m-arrow-i')).opacity)";
    hold(await p.run(`${arrowAt} === 0.5`), "at a start the arrow shows faintly");
    await new Promise((r) => setTimeout(r, 2500));
    hold(await p.run(`${arrowAt} === 0`), "and after two seconds no more");
    await p.move(960, 200);
    await p.rest();
    hold(await p.run(`${arrowAt} === 0.5`), "the pointer near the edge, at any height, shows it again");
    await p.move(400, 300);
    await p.rest();
    hold(await p.run(`${arrowAt} === 0`), "and away from it, not");
    await p.until("window.__asked.includes('tuck')", "the shell hears it, for his peeks").then(() => held++, (e) => hold(false, e.message));
    await p.run("document.activeElement.blur()");
    let reached = false;
    for (let i = 0; i < 40 && !reached; i++) {
      await p.key("Tab", 9);
      reached = await p.run("document.activeElement.classList.contains('m-arrow')");
      if (await p.run("document.activeElement.classList.contains('m-btn')")) { hold(false, "Tab reaches the button he is not in"); break; }
    }
    hold(reached, "Tab reaches the strip");
    hold(await p.run("document.activeElement.ariaLabel === 'Show Monty'"), "it says what it does");
    await p.rest();
    hold(await p.run("Number(getComputedStyle(document.querySelector('#monty .m-arrow-i')).opacity) === 1"), "its arrow shows with the keyboard on it");
    await p.key(" ", 32, " ");
    await p.rest();
    hold(!(await p.run(isTucked)) && !(await p.run(panelOpen)), "Space brings him back and opens nothing");

    // his hat, on its days: on the still button, through a look, off with neither
    const HAT = "(() => { const b = document.querySelector('#monty .m-btn'), h = getComputedStyle(b.querySelector('.m-hat')); return b.dataset.hat === 'santa' && Number(h.opacity) === 1 && h.backgroundImage.includes('santa.svg'); })()";
    const q = await page(b, { script: `${APP}
      window.__face = { face: null, hat: 'santa', kept: { day: 9, wait: 700 } };
      window.setInterval = ((real) => (f, ms) => { if (ms === 5000 || ms === 60000) { window.__tick = f; return 0; } return real(f, ms); })(window.setInterval);` });
    await q.open(site.url);
    await q.until(up);
    await q.rest();
    hold(await q.run(HAT), "he wears his hat at rest");
    await keep("hat-rest", await q.shot());
    await q.move(300, 300);
    await q.run("document.hasFocus = () => true; window.__face = { ...window.__face, face: { t: 'eyes', look: 'happy', ms: 2500 } }; window.__asked = []; document.querySelector('input[type=search]')?.focus(); window.__tick()");
    await q.rest();
    hold(await q.run(HAT) && await q.run("document.querySelector('#monty').classList.contains('m-look')"), "and as he looks up");
    await keep("hat-look", await q.shot());
    hold(await q.run("__told.visible && !__told.other_app_front && !__told.form_focus && __told.idle_s < 5 && __told.kept.wait === 700"), "a field that only has the focus does not hold him back, and what was kept is told");
    await new Promise((r) => setTimeout(r, 3200));
    hold(await q.run(HAT) && !(await q.run("document.querySelector('#monty').classList.contains('m-look')")), "and afterwards");
    hold(await q.run("__asked.filter((a) => a === 'shown').length === 1 && JSON.parse(localStorage.getItem('monty-face')).wait === 900"), "a look he had is told once, and what is kept follows");
    await q.run("window.__asked = []; document.hasFocus = () => false; window.__tick(); document.hasFocus = () => true");
    hold(await q.run("__asked.length === 0"), "nothing is asked while another window is in front");
    // something over him: not a look, and none told
    await q.run("(() => { const d = document.createElement('div'); d.className = 'c-veil'; d.style.cssText = 'position:fixed;inset:0;z-index:50'; document.body.append(d); })(); window.__tick()");
    await q.rest();
    hold(await q.run("__told.modal && !__asked.includes('shown') && !document.querySelector('#monty').classList.contains('m-look')"), "under a dialog he does not look up, and it is not counted");
    await q.run("document.querySelector('body > .c-veil').remove(); window.__asked = []; window.dispatchEvent(new Event('focus'))");
    await q.rest();
    hold(await q.run("__asked.includes('shown') && document.querySelector('#monty').classList.contains('m-look')"), "a look that was due comes as soon as the member is back");
    // every hat over every face, asked again and again as the app does
    const plain = "!document.querySelector('#monty .m-btn').dataset.face";
    await q.until(plain);
    for (const hat of ["santa", "witch", "party"]) for (const [face, look] of [["eyes", "look"], ["eyes", "wink"], ["eyes", "surprised"], ["eyes", "happy"], ["sleepy", "sleepy"]]) {
      await q.run(`window.__face = { hat: '${hat}', face: { t: '${face}', look: '${look}', ms: 700 }, kept: {} }; window.__tick()`);
      await q.until("document.querySelector('#monty').classList.contains('m-look')");
      await new Promise((r) => setTimeout(r, 400));
      const on = `(() => { const b = document.querySelector('#monty .m-btn'), h = getComputedStyle(b.querySelector('.m-hat')); return b.dataset.hat === '${hat}' && h.opacity === '1' && h.backgroundImage.includes('${hat}.svg'); })()`;
      const during = await q.run(`${on} && document.querySelector('#monty .m-btn').dataset.face === '${look}'`);
      await keep(`hat-${hat}-${look}`, await q.shot());
      await q.until(plain);
      hold(during && await q.run(on), `the ${hat} hat stays on over ${look}`);
    }
    await q.close();

    // his peek: he shows, he goes, and a press on him opens nothing either
    await p.run("document.querySelector('#monty .m-arrow').click(); window.__m = document.querySelector('#monty'); 0");
    await p.rest();
    await p.run("__m.classList.add('m-peek')");
    await new Promise((r) => setTimeout(r, 1500));
    hold(await shown(p, "peek") > 800, "he shows when he peeks");
    await p.run("__m.querySelector('.m-arrow').focus()");
    hold(await p.run(`${arrowAt} === 0`), "no arrow over his face as he peeks");
    // (the look at him began his peek again)
    await new Promise((r) => setTimeout(r, 1500));
    const him = await box(p, "#monty .m-btn");
    const strip = await box(p, "#monty .m-arrow");
    await p.click((Math.max(him.left, 0) + strip.left) / 2, (him.top + him.bottom) / 2);
    hold(!(await p.run(isTucked)) && !(await p.run(panelOpen)), "a press on him as he peeks brings him back and opens nothing");
    await p.run("__m.querySelector('.m-arrow').click()");
    await p.rest();
    await p.run("__m.classList.add('m-peek')");
    await p.until("!__m.classList.contains('m-peek')", "a peek ends by itself").then(() => held++, (e) => hold(false, e.message));

    // tucked by the pointer from an open panel: closed, and no focus ring left
    await p.run("__m.querySelector('.m-arrow').click()");
    await p.rest();
    await p.run("__m.querySelector('.m-btn').click()");
    await p.key("a", 65, "a");
    hold(await p.run(panelOpen), "he opens the panel");
    await p.click(strip.right - 5, (strip.top + strip.bottom) / 2);
    await p.move(400, 300);
    await new Promise((r) => setTimeout(r, 6500));
    await p.rest();
    const ring = await shown(p, "tucked-from-the-panel");
    hold(ring === 0 && !(await p.run(panelOpen)), `tucked from an open panel, nothing shows (${ring} pixels)`);

    // his place is always the same: what stands in his corner makes room, by
    // the app's own rules for it (monty/corner.css), and has it back without him
    await p.close();
    const put = (q, html) => q.run(`(() => { document.querySelector(".try")?.remove(); const e = document.createElement("div"); e.className = "try"; e.innerHTML = ${JSON.stringify(html)};
      for (const x of e.querySelectorAll("[data-css]")) x.style.cssText = x.dataset.css; document.body.append(e); })()`);
    const FAB = `<div class="mail" data-css="position:absolute;inset:60px 0 0 0;background:#fff"><button class="fab" id="it">+</button></div>`;
    const LIST = `<div data-css="position:fixed;inset:60px 0 0 0;display:flex;background:#fff"><div class="items" id="list"><div data-css="height:2000px;flex:none"></div><button id="it" data-css="flex:none;align-self:flex-end;width:90px;height:40px">Save</button></div></div>`;
    // a PDF's page thumbnails, the last one at the grid's end
    const PAGES = `<div data-css="position:fixed;inset:60px 0 0 0;background:#fff"><div class="pdfv"><div class="pdfv-sheet" id="list"><div class="pdfv-grid">${Array.from({ length: 24 }, (_, i) => `<button class="pdfv-small"${i === 23 ? " id='it'" : ""}><span class="pdfv-paper"></span><span>${i + 1}</span></button>`).join("")}</div></div></div></div>`;
    // Photos' albums, a page longer than the window
    const ALBUMS = `<div id="list" data-css="position:fixed;inset:60px 0 0 0;display:flex;flex-direction:column;overflow:auto;background:#fff"><div class="ph-page"><nav class="ph-nav"></nav><main class="ph-main"><section class="ph-section"><div class="ph-albums">${Array.from({ length: 24 }, (_, i) => `<button class="ph-album"${i === 23 ? " id='it'" : ""}><span class="ph-cover"></span><span class="name">Album ${i + 1}</span></button>`).join("")}</div></section></main></div></div>`;
    const place = async (q) => { const r = await box(q, "#monty .m-btn"); return await q.run(`innerWidth - ${r.right} === 20 && innerHeight - ${r.bottom} === 20`); };
    const clear = async (q, what) => {
      await q.rest();
      const [his, it] = [await box(q, "#monty .m-btn"), await box(q, "#it")];
      await keep(what.replaceAll(" ", "-"), await q.shot());
      hold(await place(q) && (it.right <= his.left || it.bottom <= his.top), `he stays, and ${what} is clear of him`);
    };
    const slide = "document.getAnimations().filter((a) => /^corner-(shove|scene)/.test(a.animationName) && !a.effect.pseudoElement)";
    const sparks = "document.querySelectorAll('#monty .m-sparks i').length";
    const opens = (q) => q.run("import('/monty/corner.js').then((m) => m.opens('Mail'))");
    const arrow = (q) => q.run("document.querySelector('#monty .m-arrow').click()");
    // (he comes out as each of these pages opens, whatever was kept before)
    const OUT = `localStorage.removeItem("monty-tucked");\n${APP}`;
    p = await page(b, { width: 390, height: 844, script: OUT });
    await p.open(site.url);
    await p.until(up);
    await new Promise((r) => setTimeout(r, 1700));
    await put(p, FAB);
    hold(await p.run(`${slide}.length === 0`), "what comes later is simply in its place");
    await clear(p, "a button in his corner");
    hold(await p.run("(() => { const a = document.querySelector('#it').getBoundingClientRect(), m = document.querySelector('#monty .m-btn').getBoundingClientRect(); return a.left + a.right === m.left + m.right && m.top - a.bottom === 12; })()"), "it is straight over him");
    // the way to tuck him, and to have him back: at the edge, over nothing and under nothing
    const way = `(() => { const a = document.querySelector("#monty .m-arrow"), r = a.getBoundingClientRect(); return r.right === innerWidth && r.bottom === innerHeight - 20 && [4, 26, 48].every((y) => a.contains(document.elementFromPoint(r.left + 12, r.top + y))) && Number(getComputedStyle(a.firstElementChild).opacity); })()`;
    await p.move(385, 500);
    await p.rest();
    hold(await p.run(way) >= 0.5, "the arrow to tuck him is there beside him as the pointer comes to the edge");
    await arrow(p);
    await p.rest();
    hold(await p.run(way) >= 0.5, "and the one to have him back, over the button's own corner");
    await p.move(100, 300);
    hold(await p.run("innerWidth - document.querySelector('#it').getBoundingClientRect().right === 18"), "tucked, the button has its corner back");
    await opens(p);
    await arrow(p);
    hold(await p.run(`${slide}[0]?.animationName === "corner-scene-up"`), "his wand lifts it as he comes out, the whole scene the first time");
    const seen = await p.run(`(async () => { const m = document.querySelector(".mail"), until = performance.now() + 1100; m.style.overflow = "auto"; m.style.bottom = "0";
      const middle = (s) => { const r = document.querySelector(s).getBoundingClientRect(); return [(r.left + r.right) / 2, (r.top + r.bottom) / 2]; };
      let wide = 0, met = -99;
      while (performance.now() < until) {
        await new Promise(requestAnimationFrame);
        wide = Math.max(wide, m.scrollWidth - m.clientWidth);
        const [a, b] = [middle("#it"), middle("#monty .m-btn")], past = [0, 1].map((i) => Math.max(0, Math.abs(a[i] - b[i]) - 30));
        met = Math.max(met, 26 - Math.hypot(...past));
      }
      m.style.overflow = "";
      return { wide, met: Math.round(met * 10) / 10 }; })()`);
    hold(seen.met < 2, `it rises by itself, he does not push it (${seen.met} px over its edge at most)`);
    hold(seen.wide === 0, `and nothing of it makes the page scroll sideways (${seen.wide} px)`);
    await p.until(`${sparks} === 6`, "sparkles").then(() => held++, (e) => hold(false, e.message));
    await p.rest();
    await new Promise((r) => setTimeout(r, 1200));
    hold(await p.run(`${sparks} === 0 && document.querySelector("#monty").className === ""`), "and nothing of the scene is left after it");
    await p.move(385, 500);
    await p.rest();
    hold(await p.run(way) >= 0.5, "and the arrow is there beside him after it");
    await p.move(100, 300);
    await put(p, FAB);
    await opens(p);
    hold(await p.run(`${slide}.length === 0`), "and once only");
    await arrow(p); await p.rest(); await put(p, ""); await arrow(p); await p.rest();
    await opens(p); await put(p, FAB);
    hold(await p.run(`${slide}[0]?.animationName === "corner-shove-up"`), "or as the first page with something there opens, short from the second time on");
    // pressed as it slides: it waits under the finger, and the press is its own
    await p.run("document.querySelector('#it').onclick = () => { window.__hit = true; }");
    // (held half way, as a finger would find it)
    await p.run(`document.getAnimations().filter((a) => /^corner-/.test(a.animationName)).forEach((a) => { a.pause(); a.currentTime = 60; })`);
    const press = async (x, y, what) => {
      await p.run("window.__hit = false");
      await p.send("Input.dispatchMouseEvent", { type: "mousePressed", x, y, button: "left", clickCount: 1 });
      await p.send("Input.dispatchMouseEvent", { type: "mouseReleased", x, y, button: "left", clickCount: 1 });
      hold(await p.run("window.__hit === true"), what);
    };
    const now = await box(p, "#it");
    await press((now.left + now.right) / 2, now.top + 12, "a press on it on its way is not lost");
    await press(390 - 46, 844 - 84 - 50, "nor one where it is going");
    await p.run("document.getAnimations().forEach((a) => { if (a.playState === 'paused') a.play(); })");
    await p.rest();
    await clear(p, "the button after a press");
    await arrow(p); await p.rest(); await put(p, "<input id='field' data-css='position:fixed;left:10px;top:80px'>"); await arrow(p); await p.rest();
    await p.run("document.querySelector('#field').focus()"); await p.key("a", 65, "a");
    await opens(p); await put(p, FAB);
    hold(await p.run(`${slide}.length === 0`), "nothing moves while the member types");
    await p.close();
    p = await page(b, { width: 390, height: 844, still: true, script: OUT });
    await p.open(site.url);
    await p.until(up);
    await opens(p); await put(p, FAB);
    hold(await p.run(`${slide}.length === 0 && ${sparks} === 0`), "with less motion it is simply in its place");
    await clear(p, "the button with less motion");
    await p.close();
    p = await page(b, { script: OUT });
    await p.open(site.url);
    await p.until(up);
    await put(p, LIST);
    await p.run("(() => { const l = document.querySelector('#list'); l.scrollTop = l.scrollHeight; })()");
    await clear(p, "a button at a list's end");
    // its scroll bar at the page's end: above him while he is out, down to the
    // end once he is tucked away, and the page as wide in both
    const thumb = async (name) => {
      await p.run("(() => { const l = document.querySelector('#list'); l.scrollTop = l.scrollHeight; })()");
      await p.rest(); await p.rest();
      const { width, height, step, out } = pixels(await keep(name, await p.shot()));
      let end = 0;
      for (let y = 60; y < height; y++) if (out[(y * width + width - 6) * step] < 200) end = y + 1;
      return end;
    };
    const wide = "document.querySelector('#list').clientWidth";
    const [out, outWide, his] = [await thumb("bar-he-is-out"), await p.run(wide), await box(p, "#monty .m-btn")];
    hold(out > 200 && out <= his.top, `the scroll bar ends above him (${out}, he begins at ${his.top})`);
    hold(await p.run("(() => { const l = document.querySelector('#list'); return l.scrollTop + l.clientHeight >= l.scrollHeight - 1; })()"), "the last of the page is reached");
    await p.run("document.querySelector('#monty .m-arrow').click(); window.__mid = new Promise((r) => setTimeout(() => r(parseFloat(getComputedStyle(document.querySelector('#list')).getPropertyValue('--c-bar-end'))), 100)); 0");
    const mid = await p.run("window.__mid");
    hold(mid > 0 && mid < 80, `it moves there, and does not jump (${mid}px on the way)`);
    const away = await thumb("bar-he-is-tucked");
    hold(away >= 690, `with him tucked it goes down to the end (${away} of 700)`);
    hold(await p.run(wide) === outWide, "the page is as wide with him and without");
    await p.run("document.querySelector('#monty .m-arrow').click()");
    await p.rest();
    await put(p, PAGES);
    await p.run("(() => { const l = document.querySelector('#list'); l.scrollTop = l.scrollHeight; })()");
    hold(await p.run("document.querySelector('#list').scrollTop > 0"), "the pages scroll");
    await clear(p, "the last page of a PDF");
    for (const [w, h] of [[1000, 700], [800, 600], [480, 800]]) {
      await p.send("Emulation.setDeviceMetricsOverride", { width: w, height: h, deviceScaleFactor: 1, mobile: false });
      await put(p, ALBUMS);
      await p.run("(() => { const l = document.querySelector('#list'); l.scrollTop = l.scrollHeight; })()");
      hold(await p.run("document.querySelector('#list').scrollTop > 0"), "the albums scroll");
      // on a phone Photos goes down to the window's end, and he is in its list
      if (w > 720) await clear(p, `the last album at ${w}x${h}`);
      else hold(await p.run("!document.querySelector('#monty .m-btn').offsetParent && Math.round(document.querySelector('#it').getBoundingClientRect().bottom) <= innerHeight"), `no Monty over the albums at ${w}x${h}, and the last is whole`);
    }
    await p.close();

    // a finger
    p = await page(b, { width: 390, height: 844, scale: 2, coarse: true, script: OUT });
    await p.open(site.url);
    await p.until(up);
    await p.rest();
    for (const want of [true, false]) {
      if (await p.run(isTucked) === want) await p.run("document.querySelector('#monty .m-arrow').click()");
      const s = await box(p, "#monty .m-arrow");
      await p.tap(s.right - 6, (s.top + s.bottom) / 2);
      await p.until(`${isTucked} === ${want}`, `a tap on the strip ${want ? "tucks him" : "brings him back"}`).then(() => held++, (e) => hold(false, e.message));
      await new Promise((r) => setTimeout(r, 6500));
      hold(!(await p.run(panelOpen)), "and opens nothing");
      if (want) {
        const seen = await shown(p, "tucked-touch");
        hold(seen > 20 && seen < 1600, `the arrow stays, faint, on a touch screen (${seen} pixels)`);
      }
    }
    // a short list in Projects fills its box and no more: nothing to scroll
    await put(p, `<div class="pj-main" id="it" data-css="position:fixed;inset:56px 0 0 0;height:auto"><div class="pj-listwrap"><div>One issue</div></div></div>`);
    const over = await p.run("(() => { const e = document.querySelector('#it'); return e.scrollHeight - e.clientHeight; })()");
    hold(over === 0, `a short list in Projects scrolls ${over} px`);
    // a video's bar in Photos, on a phone
    await put(p, `<div class="ph-left" data-css="position:fixed;inset:56px 0 0 0;height:auto;background:#0f1f33"><div data-css="flex:1"></div><div class="ph-controls"><button class="ph-act">p</button><input type="range" class="ph-seek"><span class="ph-time" id="it">0:03 / 0:08</span></div></div>`);
    await clear(p, "the time in a video's bar");
    await p.close();
  } finally {
    await b.close();
    site.close();
  }
  if (failed.length) { console.error(`corner: ${failed.length} not so, ${held} held`); process.exitCode = 1; } else console.log(`corner: all ${held} held`);
}

if (process.argv[1]?.endsWith("corner.mjs")) await main(process.argv[2], process.argv[3], process.argv[4]);
