// The editor every app can put into an element (app/web/shared/editor/text.js),
// in a real window under a real keyboard: Markdown in and out, the "/" menu, the
// keys it leaves alone, the reading form, a phone's width, and the lock.
//   node editor.mjs <app/web> <chromium> [folder for pictures]
// The app's own page with made-up answers (corner.mjs); nothing is asked of any
// network.
import { mkdir, writeFile } from "node:fs/promises";
import { join } from "node:path";
import { browser, page, serve } from "./corner.mjs";

// a small orange square
const CAT = "iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAIAAABLbSncAAAAEUlEQVR42mN4kKCAFTEMLQkAksZYAaMB5tAAAAAASUVORK5CYII=";
const APP = `const CAT = "${CAT}"; window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => (name === "emoji" ? Promise.resolve(args.action.do === "list" ? { emoji: [{ id: "c1", name: "party_cat", by: "ann" }] } : { pictures: { c1: CAT } }) : name === "status"
  ? Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["pages"], settings: {} }) : new Promise(() => {})) } };`;

const [web, chromium, pictures] = process.argv.slice(2);
const failed = [];
const hold = (ok, what) => { if (!ok) { failed.push(what); console.error(`NOT SO: ${what}`); } };
const same = (a, b, what) => hold(JSON.stringify(a) === JSON.stringify(b), `${what}\n  is     ${JSON.stringify(a)}\n  not    ${JSON.stringify(b)}`);
const site = await serve(web), b = await browser(chromium);
const CODES = { Enter: 13, Escape: 27, Tab: 9, Backspace: 8, ArrowDown: 40, ArrowUp: 38, ArrowLeft: 37, Home: 36, End: 35, a: 65, b: 66, z: 90 };

async function open(size) {
  const p = await page(b, { ...size, script: APP });
  await p.open(site.url);
  await p.until("document.querySelector('.home-page .app')", "Home");
  // the text, in an element with keys and a field of its own
  await p.run(`window.__ready = (async () => {
    const { textEditor, textView } = await import("/shared/editor/text.js");
    const box = document.createElement("div"), other = document.createElement("input");
    box.id = "around";
    Object.assign(box.style, { position: "fixed", inset: "0", zIndex: 50, background: "var(--paper)", padding: "24px", overflow: "auto" });
    document.body.append(box);
    window.__t = { keys: [], changes: [], left: [], opened: [], view: textView };
    box.addEventListener("keydown", (e) => { __t.keys.push((e.ctrlKey ? "Ctrl+" : "") + e.key); if (e.ctrlKey && e.key === "Enter") e.preventDefault(); });
    window.__put = (o) => { __t.keys = []; __t.changes = []; __t.left = []; __t.e = textEditor({ onchange: (v) => __t.changes.push(v), onleave: (v) => __t.left.push(v), open: (u) => __t.opened.push(u), fail: (e) => { __t.wrong = String(e); }, ...o }); box.replaceChildren(__t.e.el, other); return true; };
  })()`);
  const mod = async (key, m, shift) => { const k = { key, code: key.length === 1 ? `Key${key.toUpperCase()}` : key, windowsVirtualKeyCode: CODES[key], modifiers: m + (shift ? 8 : 0) };
    await p.send("Input.dispatchKeyEvent", { type: "rawKeyDown", ...k }); await p.send("Input.dispatchKeyEvent", { type: "keyUp", ...k }); };
  return { ...p,
    type: async (t) => { for (const c of t) await p.send("Input.insertText", { text: c }); },
    press: (key, m = 0, shift = false) => (m || shift ? mod(key, m, shift) : p.key(key, CODES[key], key === "Enter" ? "\r" : undefined)),
    put: (o) => p.run(`__put(${o})`), value: () => p.run("__t.e.value"),
    picture: async (name) => { if (pictures) { await p.rest(); await mkdir(pictures, { recursive: true }); await writeFile(join(pictures, `${name}.png`), await p.shot()); } } };
}

const p = await open({ width: 900, height: 700, scale: pictures ? 2 : 1 });

// what is there stays letter for letter, looked at and pressed
const OLD = "*  a\n*  __b__\n\n\nTwo  spaces\\!\r\n\n- [ ] one\n- [x] two\n";
await p.put(`{ value: ${JSON.stringify(OLD)} }`);
await p.run("__t.e.focus()");
await p.press("ArrowUp");
same([await p.value(), await p.run("__t.changes")], [OLD, []], "a text that was only looked at is as it was");
await p.press("End");
await p.type("!");
same(await p.run("__t.changes.at(-1)"), OLD.replace("] one", "] one!"), "one line written in: the others are as they were");

// the bar over chosen words, also behind a press whose release was never told
const bar = "Boolean(document.querySelector('.editor-bar'))";
await p.run("import('/shared/editor/bar.js').then(() => new Promise((r) => setTimeout(r, 0)))"); // it is read behind the first text
for (const [how, after] of [["a key", () => p.press("ArrowUp")], ["a move with no button down", () => p.send("Input.dispatchMouseEvent", { type: "mouseMoved", x: 300, y: 300, buttons: 0 })]]) {
  await p.put("{ value: 'some words' }");
  await p.run("__t.e.focus()");
  await p.run("document.body.dispatchEvent(new PointerEvent('pointerdown', { bubbles: true, buttons: 1 }))");
  await after();
  await p.run("(() => { const t = document.querySelector('#around .txt'); t.focus(); getSelection().selectAllChildren(t); })()");
  await p.until(bar, `the bar over chosen words, after a lost release and ${how}`);
  await p.run("getSelection().collapseToEnd()");
  await p.until(`!${bar}`, "the bar gone with the choice");
}

// typed, with Markdown's own signs
await p.put("{ hint: 'Write a comment' }");
await p.run("__t.e.focus()");
await p.type("## Plan");
await p.press("Enter");
await p.type("- milk and **much** more");
await p.press("Enter");
await p.press("Tab");
await p.type("oats");
await p.press("Enter"); await p.press("Enter"); await p.press("Enter");
await p.type("done");
same(await p.value(), "## Plan\n\n- milk and **much** more\n  - oats\n\ndone", "a text as it is typed");
same(await p.run("__t.changes.at(-1) === __t.e.value"), true, "each change is told");
await p.press("z", 2); await p.press("z", 2);
hold(!(await p.value()).includes("done"), "undo takes back what was typed");
await p.press("z", 2, true); await p.press("z", 2, true);
same(await p.value(), "## Plan\n\n- milk and **much** more\n  - oats\n\ndone", "and gives it again");
await p.picture("written");

// "/": what makes sense in a text, and a table made and written in
await p.press("Enter");
await p.type("/");
const offered = await p.run("[...document.querySelectorAll('.slash button > span')].map((x) => x.textContent)");
for (const no of ["Database", "Page", "Link to a page", "Callout", "Toggle", "Contents", "Colour", "Comment", "Photo from Photos", "File from this device"]) hold(!offered.includes(no), `"${no}" is not offered in a text`);
for (const yes of ["Heading 1", "Checkbox", "Bulleted list", "Quote", "Code", "Divider", "Table", "Web link", "Emoji", "Today's date"]) hold(offered.includes(yes), `"${yes}" is offered`);
await p.picture("menu");
await p.type("table");
await p.press("Enter");
await p.type("a|b"); await p.press("Tab"); await p.type("c");
hold((await p.value()).endsWith("done\n\n| a\\|b | c |  |\n| --- | --- | --- |\n|  |  |  |\n|  |  |  |"), `a table is Markdown's (${JSON.stringify(await p.value())})`);
await p.picture("table");

// a checklist typed as Markdown has it, and an address that is a link by itself
await p.put("{}");
await p.run("__t.e.focus()");
await p.type("- [ ] see https://example.org/a_b, then `https://x.org`");
same(await p.value(), "- [ ] see https://example.org/a_b, then `https://x.org`", "a checklist and an address");
same(await p.run("[document.querySelectorAll('.blk.todo').length, [...document.querySelectorAll('.etext a')].map((a) => a.textContent)]"), [1, ["https://example.org/a_b"]], "the box and the link are there");
await p.run("document.querySelector('.etext a').click()");
same(await p.run("__t.opened.pop()"), "https://example.org/a_b", "and it opens");

// in a window that scrolls, the commands are all inside it
await p.run("(() => { const s = document.getElementById('around').style; s.inset = 'auto'; s.top = '200px'; s.height = '240px'; s.boxSizing = 'border-box'; })()");
for (const before of ["", "a\nb\nc\nd"]) {
  await p.put(`{ small: true, value: ${JSON.stringify(before.replaceAll("\n", "\n\n"))} }`);
  await p.run("__t.e.focus()");
  if (before) await p.press("Enter");
  await p.type("/");
  hold(await p.run("(() => { const m = document.querySelector('.slash').getBoundingClientRect(), a = document.getElementById('around').getBoundingClientRect(); return m.top >= a.top - 1 && m.bottom <= a.bottom + 1; })()"), `the commands are cut off behind ${JSON.stringify(before)}`);
}
await p.run("(() => { const s = document.getElementById('around').style; s.inset = '0'; s.height = ''; })()");

// the keys it has no use for reach what is around it; those it has do not
await p.put("{ small: true, value: 'words' }");
await p.run("__t.e.focus()");
await p.press("Enter", 2); await p.press("Escape");
same(await p.run("__t.keys"), ["Ctrl+Enter", "Escape"], "Ctrl+Enter and Esc go on");
await p.run("__t.keys = []");
await p.press("Enter"); await p.type("/hea"); await p.press("Escape");
same(await p.run("[__t.keys, document.querySelector('.slash')]"), [[], null], "Enter, and Esc that shuts the menu, do not");
same(await p.value(), "words\n\n/hea", "Ctrl+Enter wrote nothing");
await p.run("__t.keys = []");
await p.press("Tab");
same(await p.run("[__t.keys, document.activeElement.tagName]"), [["Tab"], "INPUT"], "Tab in no list goes on to what is next");
await p.until("__t.left.length === 1", "it says when it is left");
same(await p.run("__t.left"), ["words\n\n/hea"], "with the text");

// the lock leaves nothing of it, not in what undo has either
await p.run("__t.changes = []; window.dispatchEvent(new CustomEvent('commonty-locked'))");
await p.run("__t.e.focus()");
await p.press("z", 2);
same(await p.run("[__t.e.value, __t.e.el.textContent, __t.left.length]"), ["", "", 1], "emptied at the lock");

// files go through the host
await p.put("{ value: 'x', attach: async (only) => [{ name: 'a [cat].png', url: 'files/1', image: true }, { name: 'plan.pdf', url: 'https://x.org/2' }] }");
await p.run("__t.e.focus()");
await p.press("Enter");
await p.type("/file"); await p.press("Enter");
await p.until("__t.e.value.includes('plan')", "the files are in");
same(await p.value(), "x\n\n![a  cat .png](files/1)\n\n[plan.pdf](https://x.org/2)", "files from the host");
await p.picture("files");

// the person's own emoji: found by its name, its picture given to the host once,
// small in the line, and read by somebody who has none
await p.put(`{ value: '', image: (url) => (url === 'files/cat' ? 'data:image/png;base64,${CAT}' : null), attach: async (only, files) => { (window.__given ??= []).push([only, files.length, files[0].name, files[0].type, files[0].size > 50]); return [{ name: files[0].name, url: 'files/cat', image: true }]; } }`);
await p.run("__t.e.focus()");
await p.type("Good :party");
await p.until("document.querySelector('.slash, [role=listbox]')?.textContent.includes('party_cat')", "the own emoji is offered");
await p.press("Enter");
await p.until("__t.e.value.includes('party_cat')", "the own emoji is in");
await p.type(" day :party");
await p.until("document.querySelector('.slash, [role=listbox]')?.textContent.includes('party_cat')", "it is offered again");
await p.press("Enter");
await p.until("__t.e.value.split('party_cat').length === 3", "a second one is in");
same([await p.value(), await p.run("__given")], ["Good ![:party_cat:](files/cat) day ![:party_cat:](files/cat)", [["image", 1, "party_cat.png", "image/png", true]]], "own emoji as Markdown");
await p.until("document.querySelectorAll('#around .pemo.seen').length === 2", "both are drawn");
hold(await p.run("[...document.querySelectorAll('#around .pemo')].every((e) => e.offsetHeight < 30)"), "an emoji is as high as its line");
await p.picture("emoji");
await p.run("(() => { const v = __t.view(__t.e.value, { image: () => 'data:image/png;base64,' + CAT_ }); v.id = 'read'; document.getElementById('around').append(v); })()".replace("CAT_", JSON.stringify(CAT)));
await p.until("document.querySelectorAll('#read .ownemoji').length === 2", "the reading form draws them");
hold(await p.run("document.querySelector('#read p').textContent === 'Good  day ' && [...document.querySelectorAll('#read .ownemoji')].every((e) => e.offsetHeight < 30 && e.offsetHeight > 10)"), "small there too");
// where no file can go in, only letters are offered
await p.put("{ value: '' }");
await p.run("__t.e.focus()");
await p.type(":party");
await p.until("document.querySelector('.slash, [role=listbox]')", "letters are offered");
hold(!await p.run("document.querySelector('.slash, [role=listbox]').textContent.includes('party_cat')"), "none of the own without a place for its picture");

// pasted Markdown is what it says
await p.put("{ value: '' }");
await p.run("__t.e.focus()");
const paste = (t) => p.run(`(() => { const d = new DataTransfer(); d.setData("text/plain", ${JSON.stringify(t)}); document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); })()`);
await paste("- a\n- b\n\n`c`");
same(await p.value(), "- a\n- b\n\n`c`", "lines pasted");
await p.type(" and "); await paste("**bold** [x](https://x.org)");
same(await p.value(), "- a\n- b\n\n`c` and **bold** [x](https://x.org)", "words pasted");

// a long one: a letter typed is there at once
await p.put(`{ value: ${JSON.stringify(Array.from({ length: 400 }, (_, i) => `- [ ] item ${i} with **some** words`).join("\n"))} }`);
await p.run("__t.e.focus()");
const took = await p.run(`(async () => { const t = document.activeElement, all = []; for (let i = 0; i < 20; i++) { const a = performance.now(); document.execCommand("insertText", false, "x"); await null; await null; all.push(performance.now() - a); } return all.sort((a, b) => a - b)[10]; })()`);
console.log(`a letter in a text of 400 lines: ${took.toFixed(1)} ms`);
hold(took < 50, `a letter in a text of 400 lines is quick (${took} ms)`);

// as it reads: a mark ticked changes that mark alone; a link opens by the host
await p.run(`(() => { const v = __t.view(${JSON.stringify(OLD + "\n[x](https://x.org/a) and [no](javascript:alert(1))")}, { open: (u) => __t.opened.push(u), tick: (t) => { __t.ticked = t; } }); document.getElementById("around").replaceChildren(v); v.querySelector("li.task input").click(); v.querySelector("a").click(); })()`);
same(await p.run("[__t.ticked, __t.opened, document.querySelectorAll('.eview a').length]"), [`${OLD.replace("[ ] one", "[x] one")}\n[x](https://x.org/a) and [no](javascript:alert(1))`, ["https://x.org/a"], 1], "a mark ticked and a link pressed");
await p.picture("read");
same(await p.run("__t.wrong ?? null"), null, "nothing went wrong");
await p.close();

// a comment at a phone's width
const f = await open({ width: 360, height: 640, coarse: true, scale: pictures ? 2 : 1 });
await f.put("{ small: true, hint: 'Write a comment', label: 'Comment' }");
same(await f.run("getComputedStyle(document.querySelector('.etext .txt'), '::before').content"), '"Write a comment"', "an empty one says what it is for");
await f.run("__t.e.focus()");
await f.type("A long comment that goes on for more than one line of a phone, with averyveryverylongwordthatfitsnowhereatall");
await f.press("Enter");
await f.type("/");
same(await f.run("[document.getElementById('around').scrollWidth <= innerWidth, (() => { const r = document.querySelector('.slash').getBoundingClientRect(); return r.left >= 0 && r.right <= innerWidth; })()]"), [true, true], "a phone shows all of it");
hold(await f.run("Math.min(...[...document.querySelectorAll('.slash button')].map((x) => x.getBoundingClientRect().height)) >= 44"), "its commands are large enough for a finger");
await f.picture("phone");
await f.close();

await b.close();
site.close();
if (failed.length) process.exit(1);
console.log("the text editor: all so");
