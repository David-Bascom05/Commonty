// The one Translate of every app (app/web/kit/translate.js) in a real window:
// a mail, a file, a page's lines and Settings, on a desktop and on a phone. The
// translation stands in the original's place, the original comes back as it
// was, nothing is saved, and a device that can't shows nothing of it.
//   node translate.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs); nothing is asked of any
// network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

const TEXT = "Hoi Ann,\n\nWe komen vrijdagavond rond acht uur aan, als de trein tenminste niet weer te\nlaat is. Zullen we samen eten?\n\n- brood\n- kaas\n\nGroetjes,\nBob";
const SHOP = "Uw bestelling is onderwegDoos1De bezorger komt dinsdag.";
const ENTRY = { from: "bob", fromAddress: "bob@commonty.org", to: "ann", date: "", received: 1798800000, size: 900, member: true, label: "", read: true, spam: false, labels: [], canReply: true, sent: false, spoofed: false, attachments: 0, conversation: [] };
const MAILS = [{ ...ENTRY, id: "m1", subject: "Vrijdag", start: "Hoi Ann" }, { ...ENTRY, id: "m2", from: "Shop", fromAddress: "shop@store.example", member: false, label: "verified", subject: "Uw bestelling", start: "Onderweg" }];
const opened = (entry, text, html) => ({ entry, text, html, links: [], unsubscribe: null, parts: html ? [] : [{ text }], emoji: [], attachments: [], token: "t", blocked: 0, pictures: 0, conversation: [], people: { to: ["ann"], cc: [], bcc: [] } });
const OPENED = { m1: opened(MAILS[0], TEXT, null), m2: opened(MAILS[1], SHOP, "<!doctype html><head><style>h1{color:red}</style></head><body><h1>Uw bestelling is <b>onderweg</b></h1><table><tr><td>Doos</td><td>1</td></tr></table><p>De bezorger komt dinsdag.</p><img src=x onerror=\"parent.__ran = 1\"><script>window.a = 1</script></body>") };
const TONGUES = [["ar", "العربية", "Arabic"], ["de", "Deutsch", "German"], ["en", "English", "English"], ["es", "Español", "Spanish"], ["nl", "Nederlands", "Dutch"], ["zh", "中文", "Chinese"]];

// an app whose engine answers a line at each look; __mode says what goes wrong
const APP = `(() => {
  const MAILS = ${JSON.stringify(MAILS)}, OPENED = ${JSON.stringify(OPENED)}, TONGUES = ${JSON.stringify(TONGUES)}, all = new Map();
  const settings = { reads: "en", idleMinutes: 15, autostart: true, background: true };
  window.__asked = []; window.__mode ??= ""; window.__can ??= true;
  let id = 0, got = 0;
  const seen = (a, at) => ({ id: a.id, from: a.from ?? "nl", to: a.to ?? settings.reads, same: false, at, lines: a.out.slice(at), working: a.working, error: a.error ?? null, files: a.files ? { ...a.files } : null });
  const step = (a) => {
    if (window.__mode === "files" && got < 1013058656) { got += window.__held ? 0 : 200e6; a.files = { size: 1013058656, here: Math.min(got, 1013058656), ready: false, downloading: true, metered: Boolean(window.__metered), waits: null }; return; }
    a.files = null;
    if (window.__mode === "breaks") { a.error = "The translator stopped."; a.working = false; return; }
    if (window.__hangs) return;
    const next = a.out.findIndex((l, i) => !l && a.lines[i]);
    if (next < 0) { a.working = false; return; }
    a.out[next] = window.__mode === "markup" ? "<img src=x onerror='window.__ran = 1'><b>" + a.lines[next] + "</b>" : "EN " + a.lines[next];
    a.working = a.out.some((l, i) => !l && a.lines[i]);
  };
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "commonty.org", account: { username: "ann", ways: [] }, apps: ["mail", "files", "pages"], settings: { ...settings }, signIn: [], version: "1" }),
    set_setting: (_, args) => { settings[args.name] = args.value; return { ...settings }; },
    mail: (a) => (a.do === "list" ? { entries: MAILS, folders: [], labels: [], addresses: [], counts: {}, total: 2 } : a.do === "open" ? OPENED[a.id] : a.do === "aliases" ? { aliases: [] } : ["drafts", "people", "rules", "outside", "sendWaiting"].includes(a.do) ? [] : null),
    translation: (a) => {
      if (a.do === "able") return { can: window.__can, to: settings.reads, tongues: TONGUES, files: {} };
      if (a.do === "ask") { const n = { ...a, id: ++id, out: a.lines.map(() => ""), working: true }; all.set(n.id, n); if (window.__mode === "files") step(n); return seen(n, 0); }
      if (a.do === "more") { const n = all.get(a.id); if (!n) throw "not asked"; step(n); return seen(n, a.at); }
      if (a.do === "mobile") { window.__held = window.__metered = false; return null; }
      all.delete(a.id);
      return null;
    },
  };
  window.__TAURI__ = { event: { listen: () => Promise.resolve(() => {}) }, core: { convertFileSrc: () => "x://localhost/", invoke: (name, args) => {
    window.__asked.push(name + "." + (args?.action?.do ?? args?.name ?? ""));
    if (name === "translation" && args.action.do === "ask") window.__last = args.action;
    try { const r = answers[name]?.(args?.action ?? {}, args); return r === undefined ? new Promise(() => {}) : Promise.resolve(structuredClone(r)); } catch (e) { return Promise.reject(e); }
  } } };
})();`;

const [web, chromium, pictures] = process.argv.slice(2);
const bad = [];
let held = 0;
const hold = (ok, what, got) => { if (ok) { held++; return; } bad.push(what); console.error(`NOT SO: ${what}${got === undefined ? "" : `: ${JSON.stringify(got)}`}`); };
const site = await serve(web), b = await browser(chromium);
const DESKTOP = { width: 1280, height: 800 }, PHONE = { width: 390, height: 844, coarse: true };
const shot = async (p, name) => { if (pictures) { await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), await p.shot()); } };

async function app(size, script = "") {
  const p = await page(b, { ...size, still: true, script: `${script};${APP}` });
  await p.open(site.url);
  await p.until("import('/app.js').then(() => document.querySelector('.home-page'))", "Home");
  return p;
}
const go = (p, screen, more = {}) => p.run(`import("/app.js").then((m) => { m.go(${JSON.stringify(screen)}, ${JSON.stringify(more)}); })`);
const quiet = "!document.querySelector('.c-tr-bar .c-spin')";
const mail = async (p, id) => {
  await go(p, "mail");
  await p.until("document.querySelector('.mail .msg')", "the list");
  await p.run(`document.querySelectorAll('.mail .msg')[${id === "m1" ? 0 : 1}].click()`);
  await p.until("document.querySelector('.reader-in .text-body, .reader-in .html-body')", "the message");
};
// the menu a message has at this size: beside the sender, or a phone's one
const menu = async (p) => {
  await p.run("[...document.querySelectorAll('.phone-acts c-iconbutton button, .sender .about button')].find((x) => x.checkVisibility()).click()");
  await p.until("document.querySelector('.c-menu')", "the menu");
  return p.run("[...document.querySelectorAll('.c-menu button')].map((x) => x.textContent.trim())");
};
const pick = (p, label) => p.run(`[...document.querySelectorAll('.c-menu button')].find((x) => x.textContent.trim() === ${JSON.stringify(label)}).click()`);
const press = (p, label) => p.run(`[...document.querySelectorAll('.c-tr-bar button')].find((x) => x.textContent.trim() === ${JSON.stringify(label)}).click()`);
const translated = async (p) => { await menu(p); await pick(p, "Translate"); };
const nothingPast = (p) => p.run("document.documentElement.scrollWidth <= innerWidth && [...document.querySelectorAll('.c-tr-bar *')].every((e) => e.getBoundingClientRect().right <= innerWidth + 1)");

try {
  for (const [name, size] of [["desktop", DESKTOP], ["phone", PHONE]]) {
    // a mail of plain text
    let p = await app(size);
    await mail(p, "m1");
    const before = await p.run("document.querySelector('.text-body').outerHTML");
    const first = await p.run("window.__asked.length");
    await translated(p);
    await p.until(`document.querySelector('.c-tr .text-body')?.textContent.startsWith('EN Hoi Ann,') && ${quiet}`, "the mail translated");
    const said = await p.run("document.querySelector('.c-tr .text-body').innerText");
    hold(said.includes("EN We komen vrijdagavond rond acht uur aan, als de trein tenminste niet weer te laat is. Zullen we samen eten?\n"), `${name}: a broken line is one again`, said);
    hold(said.includes("EN - brood\nEN - kaas"), `${name}: a list keeps its lines`, said);
    hold(!await p.run("document.querySelector('.text-body.c-tr-off').checkVisibility()"), `${name}: it stands in the original's place`);
    hold(await nothingPast(p), `${name}: nothing past the window`);
    const bar = await p.run("(() => { const c = document.querySelector('.c-tr-bar').cloneNode(true); c.querySelectorAll('c-select').forEach((s) => s.remove()); return [...c.children].map((e) => e.textContent.trim()).filter(Boolean).join(); })()");
    hold(bar === "to,Show original", `${name}: few words in its bar`, bar);
    await shot(p, `mail-${name}`);
    await press(p, "Show original");
    hold(await p.run("!document.querySelector('.c-tr') && document.querySelector('.text-body').checkVisibility()"), `${name}: the original is one press away`);
    hold(await p.run("document.querySelector('.text-body').outerHTML.replace(' class=\"text-body\"', '')") === before.replace(' class="text-body"', ""), `${name}: and is as it was`);
    const calls = await p.run(`window.__asked.slice(${first})`);
    hold(calls.every((c) => c.startsWith("translation.") || c === "mail.rules") && calls.at(-1) === "translation.stop", `${name}: nothing is saved, and its words go`, calls);

    // one in a frame: its text, in the frame's place
    await mail(p, "m2");
    await translated(p);
    await p.until(`document.querySelector('.c-tr-text')?.textContent.startsWith('EN Uw bestelling is onderweg\\n') && ${quiet}`, "the drawn mail translated");
    hold(await p.run("window.__last.lines.filter(Boolean).join('|')") === "Uw bestelling is onderweg|Doos|1|De bezorger komt dinsdag.", `${name}: a drawn mail is read a block at a time`, await p.run("window.__last.lines"));
    hold(await p.run("window.__ran === undefined"), `${name}: and nothing in it runs`);
    await shot(p, `mail-drawn-${name}`);
    hold((await menu(p)).includes("Show original"), `${name}: the menu says it is on`);
    await pick(p, "Show original");
    await p.until("!document.querySelector('.c-tr') && document.querySelector('.html-body iframe')?.checkVisibility()", "the frame again");
    await p.drawn("De bezorger komt dinsdag.");

    // the person's own language, said once
    await go(p, "settings", { tab: "device" });
    await p.until("[...document.querySelectorAll('c-select select')].find((x) => x.ariaLabel === 'Translate into')", "the setting");
    await shot(p, `settings-${name}`);
    await p.run("(() => { const s = [...document.querySelectorAll('c-select select')].find((x) => x.ariaLabel === 'Translate into'); s.value = 'de'; s.dispatchEvent(new Event('change', { bubbles: true })); })()");
    await p.until("window.__asked.includes('set_setting.reads')", "the language kept");
    await mail(p, "m1");
    await translated(p);
    await p.until(`${quiet} && [...document.querySelectorAll('.c-tr-bar select')].at(-1)?.value === 'de'`, "the next one in it");
    hold(await p.run("window.__last.to === undefined"), `${name}: the app says which language, not the screen`);

    // what it took for its language, corrected
    await p.run("(() => { const s = document.querySelector('.c-tr-bar select'); s.value = 'ar'; s.dispatchEvent(new Event('change', { bubbles: true })); })()");
    await p.until("window.__last.from === 'ar'", "asked from it");
    await p.until(quiet);
    // left while it is made: no more is asked for
    await p.run("window.__hangs = true");
    await press(p, "Show original");
    await translated(p);
    await go(p, "files");
    await p.until("window.__asked.at(-1) === 'translation.stop' || window.__asked.slice(-4).includes('translation.stop')", "stopped with its screen");
    await p.close();

    // the files come at the first press
    p = await app(size, "window.__mode = 'files'; window.__held = window.__metered = true");
    await mail(p, "m1");
    await translated(p);
    await p.until("document.querySelector('.c-tr-bar c-meter')", "how far the files are");
    hold(await p.run("document.querySelector('.c-tr-bar').textContent.includes('1.0 GB')"), `${name}: their size is said`);
    hold(await nothingPast(p), `${name}: nothing past the window while they come`);
    await shot(p, `files-${name}`);
    await press(p, "Use mobile data");
    await p.until(`document.querySelector('.c-tr .text-body')?.textContent.startsWith('EN Hoi Ann,') && ${quiet}`, "translated once they are here");
    await p.close();

    // it goes wrong
    p = await app(size, "window.__mode = 'breaks'");
    await mail(p, "m1");
    await translated(p);
    await p.until("document.querySelector('.c-tr-bar [role=alert]')?.textContent === 'The translator stopped.'", "why it stopped");
    await shot(p, `wrong-${name}`);
    await p.run("window.__mode = ''");
    await press(p, "Try again");
    await p.until(`document.querySelector('.c-tr .text-body')?.textContent.startsWith('EN Hoi Ann,') && ${quiet}`, "translated after all");
    await p.close();

    // a file open: the same, from its bar
    p = await app(size);
    await p.run(`window.__came = Promise.all([import('/shared/file/file.js'), import('/kit/translate.js')]).then(([{ fileViewer }, { translating }]) => {
      const v = fileViewer({ back: () => {}, words: translating(window.__TAURI__.core.invoke) }), at = document.getElementById("view");
      at.replaceChildren(v.node);
      window.__v = v;
      const files = { "Plan.md": "# Het huis\\n\\nDe **sleutel** ligt onder de mat.\\n\\n| Dag | Wie |\\n|---|---|\\n| Maandag | Anna |\\n\\n\`\`\`\\nlaat = true\\n\`\`\`", "brief.txt": "Beste Anna,\\n\\nTot vrijdag.", "a.js": "let a = 1;" };
      window.__show = (name) => v.show({ name, text: async () => files[name] });
      window.__show("Plan.md");
    })`);
    await p.until("document.querySelector('.fv-bar [aria-label=Translate]')?.checkVisibility()", "Translate in the bar");
    await p.run("document.querySelector('.fv-bar [aria-label=Translate]').click()");
    await p.until(`document.querySelector('.c-tr .fv-page')?.textContent.includes('EN Maandag') && ${quiet}`, "the file translated");
    hold(await p.run("document.querySelector('.c-tr h1')?.textContent === 'EN Het huis' && document.querySelectorAll('.c-tr td').length === 2"), `${name}: a heading and a table stay so`);
    hold(await p.run("document.querySelector('.c-tr').innerText.includes('laat = true') && !document.querySelector('.c-tr').innerText.includes('EN laat')"), `${name}: code is not words`);
    await shot(p, `file-${name}`);
    await p.run("window.__show('brief.txt')");
    await p.until("document.querySelector('.fv-page.plain') && !document.querySelector('.c-tr') && document.querySelector('.fv-bar [aria-label=Translate]')?.checkVisibility()", "the next file as it is");
    await p.run("window.__show('a.js')");
    await p.until("document.querySelector('c-code') && !document.querySelector('.fv-bar [aria-label=Translate]')?.checkVisibility()", "no Translate for code");
    await p.close();
  }

  // the words are data: what the model writes is text and nothing else
  let p = await app(DESKTOP, "window.__mode = 'markup'");
  await mail(p, "m1");
  await translated(p);
  await p.until(`document.querySelector('.c-tr .text-body')?.textContent.startsWith('<img src=x') && ${quiet}`, "markup as words");
  hold(await p.run("!document.querySelector('.c-tr img, .c-tr .text-body b') && window.__ran === undefined"), "no mark-up in a translation is drawn or runs");
  await p.close();

  // only what is selected
  p = await app(DESKTOP);
  await p.run(`import("/kit/translate.js").then(({ translating }) => {
    const t = translating(window.__TAURI__.core.invoke), at = document.getElementById("view");
    at.innerHTML = "<div id=n><p>Een.</p><p id=two>Twee.</p><p>Drie.</p></div><div id=l></div>";
    window.__t = t;
    getSelection().selectAllChildren(document.getElementById("two"));
    t.node(document.getElementById("n"));
  })`);
  await p.until("document.querySelector('.c-tr #n, .c-tr .c-tr-shown')?.innerText.includes('EN Twee.')", "the selected translated");
  hold(await p.run("window.__last.lines.join() === 'Twee.'"), "nothing else was asked for", await p.run("window.__last.lines"));
  // a list of lines, one translation each, as a picture's text
  await p.run("(() => { const r = window.__t.lines(['Uitgang', '', 'Spoor 2'], { draw: (out, done) => { window.__out = out.slice(); window.__whole = done; }, onclose: () => { window.__shut = true; } }); document.getElementById('l').append(r.bar); })()");
  await p.until("window.__whole", "all of them");
  hold(JSON.stringify(await p.run("window.__out")) === JSON.stringify(["EN Uitgang", "", "EN Spoor 2"]), "a line in, a line out", await p.run("window.__out"));
  await p.run("[...document.querySelectorAll('#l button')].find((x) => x.textContent.trim() === 'Show original').click()");
  hold(await p.run("window.__shut && !document.querySelector('#l .c-tr-bar')"), "the original again");
  await p.close();

  // a device that can't shows nothing of it
  p = await app(DESKTOP, "window.__can = false");
  await mail(p, "m1");
  hold(!(await menu(p)).includes("Translate"), "no Translate in a mail's menu");
  await go(p, "settings", { tab: "device" });
  await p.until("document.querySelector('.settings c-toggle')", "This device");
  await p.rest();
  hold(!await p.run("document.querySelector('.settings').innerText.includes('Translate into')"), "no language to set");
  await p.close();
} finally {
  await b.close();
  site.close();
}
if (bad.length) { console.error(`${bad.length} not so`); process.exit(1); }
console.log(`Translate: ${held} held`);
