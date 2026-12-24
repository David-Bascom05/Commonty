// Goes through the mock as a person would and checks what happens; `--pictures`
// also writes pictures/. Run: node walk.mjs [--pictures] [address]
// Needs Playwright, which is not part of this repository
import { createRequire } from "node:module";
import { mkdirSync } from "node:fs";
import { fileURLToPath } from "node:url";
const { chromium } = createRequire(import.meta.url)("playwright");
const here = new URL(".", import.meta.url), pics = process.argv.includes("--pictures"), base = process.argv.slice(2).find((a) => /^\w+:/.test(a)) ?? new URL("index.html", here).href;
const out = fileURLToPath(new URL("pictures/", here));
if (pics) mkdirSync(out, { recursive: true });
const browser = await chromium.launch();
const errors = [], failed = []; let passed = 0;
const pause = (p, t = 120) => p.waitForTimeout(t);
async function open(where, { phone = false, dark = false, scale = 1 } = {}) {
  const c = await browser.newContext({ viewport: phone ? { width: 390, height: 844 } : { width: 1360, height: 900 }, hasTouch: phone, isMobile: phone, deviceScaleFactor: scale });
  const p = await c.newPage(); p.setDefaultTimeout(5000);
  p.on("pageerror", (e) => errors.push(e.stack));
  p.on("console", (m) => m.type() === "error" && errors.push(m.text()));
  await p.goto(`${base}?${dark ? "dark" : "light"}#${where}`); await pause(p, 350);
  p.press = (k) => p.keyboard.press(k); p.type = async (t) => { await p.keyboard.type(t); await pause(p, 60); };
  p.lines = () => p.evaluate(() => main.ed.blocks.map((b) => `${"  ".repeat(b.lv ?? 0)}${b.type}:${plain(b.text)}`));
  p.pull = async (from, to, { drop = true, at = [.5, .5], end = [.5, .5] } = {}) => { const a = await p.locator(from).first().boundingBox(), b = await p.locator(to).first().boundingBox(); await p.mouse.move(a.x + a.width * at[0], a.y + a.height * at[1]); await p.mouse.down(); await p.mouse.move(a.x + a.width * at[0] + 6, a.y + a.height * at[1] + 6, { steps: 3 }); await p.mouse.move(b.x + b.width * end[0], b.y + b.height * end[1], { steps: 12 }); await pause(p); if (drop) { await p.mouse.up(); await pause(p); } };
  return p;
}
// five at a time, but the measuring by itself
const queue = [], check = (...a) => { queue.push(() => run(...a)); }, shot = (...a) => { queue.push(() => picture(...a)); };
async function drain(n) { await Promise.all(Array.from({ length: n }, async () => { while (queue.length) await queue.shift()(); })); }
async function run(name, where, opts, f) {
  const p = await open(where, opts);
  const is = (a, b) => { const x = JSON.stringify(a), y = JSON.stringify(b); if (x !== y) throw new Error(`${x}\n      not ${y}`); };
  try { await f(p, is, (t, m) => { if (!t) throw new Error(m ?? "not so"); }); passed++; console.log(`ok    ${name}`); } catch (e) { failed.push(name); console.log(`FAIL  ${name}\n      ${e.message.split("\n").slice(0, 3).join("\n")}`); }
  await p.context().close();
}
const picture = async (name, where, opts, f) => { const p = await open(where, { scale: opts?.phone ? 2 : 1.5, ...opts }); await f?.(p); await pause(p, 250); await p.screenshot({ path: `${out}${name}.jpg`, type: "jpeg", quality: 76 }); await p.context().close(); };
const line = (p, i = 0) => p.locator(".pane .blocks .txt").nth(i);

// ---- writing ----
check("Markdown while typing", "empty", {}, async (p, is) => {
  await line(p).click();
  for (const t of ["# One", "- a", "", "1. b", "", "[] c", "", "\" d", "**bold** and `code`"]) { await p.type(t); await p.press("Enter"); }
  is((await p.lines()).slice(0, 7), ["h1:One", "bullet:a", "number:b", "todo:c", "quote:d", "text:bold and code", "text:"]);
  is(await p.evaluate(() => main.ed.blocks[5].text.map((r) => [r.t, Boolean(r.b), Boolean(r.c)])), [["bold", true, false], [" and ", false, false], ["code", false, true]]);
});
check('"/" by other words, and the hint only on the line with the cursor', "empty", {}, async (p, is) => {
  await line(p).click(); await p.type("/checkbox"); await p.press("Enter"); await p.type("milk"); is(await p.lines(), ["todo:milk"]);
  await p.press("Enter"); await p.press("Enter"); await p.press("Enter"); await p.press("Enter");
  is(await p.evaluate(() => $$(".blocks .txt").filter((t) => getComputedStyle(t, "::before").content.includes("commands")).length), 1);
});
check('"/" offers every kind, each makes itself', "empty", {}, async (p, is, ok) => {
  const kinds = await p.evaluate(() => KINDS.filter((k) => !k.head && !k.type.startsWith("@")).map((k) => k.type));
  ok(kinds.length > 28);
  for (const k of kinds.filter((k) => !["page", "linked", "image", "video", "audio", "file", "pdf", "bookmark"].includes(k))) {
    await p.evaluate(async (k) => { main.ed.edit((l) => l.splice(0, l.length, block("text"))); main.ed.focus(main.ed.blocks[0].id); await main.ed.make2(k, main.ed.blocks[0].id); }, k); await pause(p, 60);
    const t = await p.evaluate(() => main.ed.blocks[0].type); is(t, k.startsWith("db-") ? "db" : k.startsWith("cols") ? "text" : k);
    ok(!(await p.locator(".blocks").innerText()).includes("null"), k); await p.press("Escape");
  }
});
check("/page makes a sub-page as a line in its parent", "meals", {}, async (p, is) => {
  await line(p, 5).click(); await p.press("End"); await p.press("Enter"); await p.press("Enter"); await p.type("/page"); await p.press("Enter"); await pause(p); await p.type("Recipes");
  is(await p.locator(".crumbs").innerText().then((t) => t.replace(/\s+/g, " ")), "🥘 What we eat this week / Recipes");
  await p.locator(".crumb").first().click(); await pause(p); is(await p.locator(".pline .pname").innerText(), "Recipes");
});
check('"@" for people, days and pages; "[[" for pages', "empty", {}, async (p, is) => {
  await line(p).click(); await p.type("With @mara"); await p.press("Enter"); await p.type("on @tomo"); await p.press("Enter"); await p.type("see [[Easter"); await p.press("Enter");
  is((await p.lines())[0].trim(), "text:With @Mara on @Tomorrow see Easter by the sea");
  await p.locator(".at-page").click(); await pause(p); is(await p.locator(".title").innerText(), "Easter by the sea"); is(await p.locator(".links").innerText(), "1 page links here");
});
check("the handle: turn into, colour, duplicate, delete, and undo", "meals", {}, async (p, is) => {
  const menu = async (t) => { await p.mouse.move(700, 700); await p.locator(".blk").first().hover(); await pause(p); await p.locator(".grip2 .hold").click(); await p.type(t); await p.press("Enter"); await pause(p); };
  await menu("duplicate"); is((await p.lines()).slice(0, 2), ["bullet:Monday: lentil soup", "bullet:Monday: lentil soup"]);
  await menu("delete"); is((await p.lines())[1], "bullet:Tuesday: pasta with the last tomatoes");
  await menu("turn"); await p.locator(".mi", { hasText: "Heading 2" }).click(); is((await p.lines())[0], "h2:Monday: lentil soup");
  await menu("colour"); await p.locator(".mi", { hasText: "Red" }).last().click(); is(await p.evaluate(() => main.ed.blocks[0].bg), "red");
  for (let i = 0; i < 4; i++) await p.press("Control+z"); await pause(p);
  is((await p.lines()).slice(0, 2), ["bullet:Monday: lentil soup", "bullet:Tuesday: pasta with the last tomatoes"]);
});
check("a block dragged under another, and beside one: columns", "meals", {}, async (p, is) => {
  await p.locator(".blk").nth(2).hover(); await pause(p); await p.pull(".grip2 .hold", ".blk >> nth=0", { end: [.5, .2] }); is((await p.lines())[0], "bullet:Wednesday: whatever Lena wants");
  await p.locator(".blk").nth(1).hover(); await pause(p); await p.pull(".grip2 .hold", ".blk >> nth=0", { end: [.985, .5] }); is(await p.locator(".cols > .colm").count(), 2);
  await p.locator(".colm").nth(1).locator(".blk").hover(); await pause(p); await p.pull(".grip2 .hold", ".blk.k-divider", { end: [.5, .1] }); is(await p.locator(".cols").count(), 0);
});
check("the bar over selected text", "meals", {}, async (p, is) => {
  await line(p).click(); await p.press("Home"); await p.press("Shift+End"); await pause(p, 200); await p.locator('.tbar [aria-label^="Italic"]').click(); await pause(p, 200); await p.locator('.tbar [aria-label="Colour"]').click(); await p.locator(".mi", { hasText: "Blue" }).first().click();
  is(await p.evaluate(() => main.ed.blocks[0].text.map((r) => [r.i, r.fg])), [[true, "blue"]]);
});
check("Tab puts a line inside a toggle, and folding hides it", "empty", {}, async (p, is) => {
  await line(p).click(); await p.type("> top"); await p.press("Enter"); await p.type("in it"); is(await p.lines(), ["toggle:top", "  text:in it"]);
  await p.locator(".blocks .twist").click(); is(await p.locator(".blocks .blk").count(), 1); await p.press("Control+a");
});
check("blocks chosen by keys, moved and taken out", "meals", {}, async (p, is) => {
  await line(p).click(); await p.press("Escape"); await p.press("Shift+ArrowDown"); await p.press("Control+Shift+ArrowDown"); is((await p.lines())[0], "bullet:Wednesday: whatever Lena wants");
  await p.press("Delete"); is((await p.lines()).slice(0, 2), ["bullet:Wednesday: whatever Lena wants", "divider:"]);
});
check("a picture resized; a file, a video, a sound", "trip", {}, async (p, is, ok) => {
  for (const k of ["video", "audio", "bookmark", "toc", "code"]) await p.evaluate((k) => main.ed.goto(main.ed.blocks.find((b) => b.type === k).id), k).then(() => pause(p));
  await p.evaluate(() => main.ed.goto(main.ed.blocks.find((b) => b.type === "video").id)); await pause(p, 200);
  await p.locator(".k-video .media").hover(); const b = await p.locator(".k-video .sizer.r").boundingBox(); await p.mouse.move(b.x + 8, b.y + 80); await p.mouse.down(); await p.mouse.move(b.x - 250, b.y + 80, { steps: 8 }); await p.mouse.up(); await pause(p);
  ok(await p.evaluate(() => { const w = main.ed.blocks.find((b) => b.type === "video").w; return w > 55 && w < 75; }));
});
check("a photo from the device, chosen at the line", "empty", {}, async (p, is) => {
  await line(p).click(); await p.type("/photo"); await p.press("Enter"); await pause(p); await p.locator(".mpick input[type=file]").setInputFiles({ name: "a.png", mimeType: "image/png", buffer: Buffer.from("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==", "base64") }); await pause(p);
  is(await p.evaluate(() => [main.ed.blocks[0].type, main.ed.blocks[0].name]), ["image", "a.png"]);
});
check("the emoji picker finds and puts", "house", {}, async (p, is) => { await p.locator(".pic").click(); await p.type("rocket"); await p.press("Enter"); await pause(p); is(await p.locator(".pic").innerText(), "🚀"); });
check("a plain table by keys", "quotes", {}, async (p, is) => { await p.locator(".stc").last().click(); await p.press("Tab"); await pause(p); await p.type("New one"); is(await p.evaluate(() => { const r = main.ed.blocks[0].rows; return [r.length, plain(r[4][0])]; }), [5, "New one"]); });
check("pasted Markdown becomes blocks", "empty", {}, async (p, is) => { await line(p).click(); await p.evaluate(() => { const d = new DataTransfer(); d.setData("text/plain", "## Head\n\n- one\n  - two\n- [x] three"); document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); }); await pause(p); is(await p.lines(), ["h2:Head", "bullet:one", "  bullet:two", "todo:three"]); });

// ---- databases ----
const cell = (p, r, c) => p.locator(`.tr[data-r="${r}"] > [data-c="${c}"]`);
check('"+" adds a column at once; its kind in a small menu; an option made by typing', "jobs", {}, async (p, is) => {
  await p.locator('.thead [aria-label="Add a column"]').click(); await pause(p, 250); await p.type("Priority"); await p.locator(".mi", { hasText: /^Select$/ }).click(); await pause(p, 200);
  const id = await p.evaluate(() => main.view.cols.at(-1).id); is(await p.evaluate(() => { const c = main.view.cols.at(-1); return [c.name, c.type]; }), ["Priority", "select"]);
  await cell(p, "j-2", id).click(); await pause(p); await p.type("High"); await p.press("Enter"); await pause(p); is(await cell(p, "j-2", id).innerText(), "High");
});
check("typing in cells, Enter down, Tab along, arrows", "jobs", {}, async (p, is) => {
  await cell(p, "j-1", "name").click(); await pause(p); await p.press("Control+a"); await p.type("First"); await p.press("Enter"); await pause(p); is(await p.evaluate(() => main.view.act), { r: "j-2", c: "name" });
  for (let i = 0; i < 5; i++) await p.press("ArrowRight"); await p.type("99"); await p.press("Enter"); await pause(p);
  is([await cell(p, "j-1", "name").locator(".tt").innerText(), await cell(p, "j-2", "cost").innerText()], ["First", "€99"]);
  await p.press("Control+z"); await pause(p); is(await cell(p, "j-2", "cost").innerText(), "€4,280");
});
check("the header's menu: sort, filter, hide", "jobs", {}, async (p, is) => {
  const menu = async (t) => { await p.locator('.thead [data-c="cost"] button').click(); await p.locator(".mi", { hasText: t }).click(); await pause(p, 200); };
  await menu("High to low"); is(await p.locator(".tr[data-r] .tt").first().innerText(), "Order the cupboards");
  await menu("Filter"); await p.locator(".rhead .tbtn").click(); await p.locator(".mi", { hasText: ">" }).click(); await pause(p, 200); await p.locator(".pop input").fill("600"); await pause(p, 250); is(await p.locator(".tr[data-r]").count(), 3); await p.press("Escape");
  await menu("Hide"); is(await p.locator('.thead [data-c="cost"]').count(), 0);
});
check("new rows, and a row opened at the side", "jobs", {}, async (p, is) => {
  await p.locator(".tadd").click(); await pause(p); await p.type("Clean up"); await p.press("Enter"); await pause(p); await p.type("And rest"); await p.press("Escape"); await pause(p);
  is(await p.evaluate(() => main.view.rows.slice(16).map((r) => find(r).title)), ["Clean up", ""]);
  await cell(p, "j-3", "name").hover(); await cell(p, "j-3", "name").locator(".openr").click(); await pause(p, 200); is(await p.locator(".peek .title").innerText(), "Tile the back wall");
  await p.locator('.peek .pval[data-col="status"]').click(); await p.locator(".mi", { hasText: "Done" }).click(); await pause(p); is(await cell(p, "j-3", "status").innerText(), "Done"); await p.press("Escape"); is(await p.locator(".peek").count(), 0);
});
check("a template fills a new row", "jobs", {}, async (p, is) => { await p.locator(".nd").click(); await p.locator(".mi", { hasText: "Work by a trade" }).click(); await pause(p, 250); is(await p.evaluate(() => [peek.page.cells.tags, peek.page.blocks.map((b) => b.type)]), [["t2"], ["h3", "table", "h3", "todo", "todo", "todo"]]); });
check("a card moves on the board and changes its status", "jobs", {}, async (p, is) => { await p.locator(".vtab", { hasText: "By status" }).click(); await pause(p); await p.pull('.vcard[data-r="j-9"]', '.lane[data-k="s3"] .vcard'); is(await p.evaluate(() => find("j-9").cells.status), "s3"); await p.press("Control+z"); await pause(p); is(await p.evaluate(() => find("j-9").cells.status), "s1"); });
check("a day moves in the calendar, and stretches", "jobs", {}, async (p, is) => {
  await p.locator(".vtab", { hasText: "Calendar" }).click(); await pause(p); await p.pull('.calev[data-r="j-8"]', '.calday[data-d="2026-12-31"]', { end: [.5, .8] }); is(await p.evaluate(() => find("j-8").cells.when), { a: "2026-12-31" });
  await p.pull('.calev[data-r="j-10"] .edge', '.calday[data-d="2026-12-13"]', { end: [.5, .8] }); is(await p.evaluate(() => find("j-10").cells.when.a), "2026-12-12");
});
check("a bar moves in the timeline, by mouse and by keys", "jobs", {}, async (p, is) => { await p.locator(".vtab", { hasText: "Timeline" }).click(); await pause(p, 300); const b = await p.locator('.tlbar[data-r="j-3"]').boundingBox(); await p.mouse.move(b.x + 40, b.y + 10); await p.mouse.down(); await p.mouse.move(b.x + 80, b.y + 10, { steps: 6 }); await p.mouse.up(); await pause(p); is(await p.evaluate(() => find("j-3").cells.when), { a: "2026-12-23", b: "2026-12-31" }); await p.locator('.tlbar[data-r="j-3"]').focus(); await p.press("Alt+ArrowLeft"); await pause(p); is(await p.evaluate(() => find("j-3").cells.when.a), "2026-12-22"); });
check("a relation both ways, and a roll up that follows", "rooms", {}, async (p, is) => { is(await cell(p, "r-st", "spent").innerText(), "€185"); await cell(p, "r-st", "jobs").click(); await pause(p); await p.type("Coat"); await p.press("Enter"); await p.press("Escape"); await pause(p); is(await cell(p, "r-st", "spent").innerText(), "€209"); is(await p.evaluate(() => find("j-16").cells.room), ["r-ha", "r-st"]); });
check("a formula helps, answers and says what is wrong", "jobs", {}, async (p, is) => { await cell(p, "j-5", "vat").click(); await pause(p); await p.press("Control+a"); await p.type("Cos"); await p.press("Enter"); await p.type(" * 2"); is(await p.locator(".fres b").innerText(), "€900"); await p.press("Control+a"); await p.type('prop("Kost")'); is(await p.locator(".fres b").innerText(), 'There is no column "Kost"'); });
check("each view keeps its own filter; totals below", "jobs", {}, async (p, is) => { await p.locator(".vtab", { hasText: "Still to pay" }).click(); await pause(p); is([await p.locator(".fch.on").count(), await p.locator(".tf.on b").first().innerText()], [3, "€2,580"]); await p.locator(".vtab", { hasText: "All jobs" }).click(); await pause(p); is(await p.locator(".fch.on").count(), 0); });
check("a linked view inside a page", "empty", {}, async (p, is) => { await line(p).click(); await p.type("/linked"); await p.press("Enter"); await p.type("Rooms"); await p.press("Enter"); await pause(p, 300); is(await p.locator(".dbv.inl .tr[data-r]").count(), 5); is(await p.evaluate(() => dbs.get("rooms").views.filter((v) => !v.away).length), 2); });
check("cells copied and pasted as from a sheet", "jobs", {}, async (p, is) => { await cell(p, "j-1", "cost").click(); await p.press("Escape"); await p.evaluate(() => { const d = new DataTransfer(); d.setData("text/plain", "1\tBuy\n2\tTrade"); main.view.parts.tb.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); }); await pause(p); is(await p.evaluate(() => ["j-1", "j-2"].map((r) => [find(r).cells.cost, find(r).cells.tags])), [[1, ["t1"]], [2, ["t2"]]]); });

// ---- history, sidebar, search, comments ----
check("a version is shown over the page and put back with its look", "house", {}, async (p, is) => { await p.locator(".topbar .hist").click(); await pause(p, 200); is(await p.locator("dialog, .pop").count(), 0); await p.locator(".vlist button").nth(3).click(); await pause(p); await p.locator(".histp .c-btn").click(); await pause(p, 200); is(await p.locator(".sidep").count(), 0); is(await p.evaluate(() => main.ed.blocks[2].text.some((r) => r.b)), true); is((await p.lines())[0], "callout:The kitchen has to be usable by the end of January."); await p.press("Control+z"); await pause(p); is((await p.lines())[0].includes("15 Jan"), true); });
check("deleted at once, undone, and put back from the trash", "meals", {}, async (p, is) => { await p.locator('.topbar [aria-label="More"]').click(); await p.type("trash"); await p.press("Enter"); await pause(p, 200); is(await p.locator("dialog").count(), 0); await p.locator(".toast button").click(); await pause(p); is(await p.evaluate(() => find("meals").trash ?? null), null); await p.locator(".trashb").click(); await p.locator(".tri", { hasText: "Old budget" }).locator(".tbtn").click(); await pause(p); is(await p.evaluate(() => find("old").trash), null); });
check("search over everything", "house", {}, async (p, is) => { await p.press("Control+k"); await p.type("chapel"); await pause(p); is(await p.locator(".psearch .mi").first().innerText().then((t) => t.includes("Walks from the door")), true); await p.press("Enter"); await pause(p); is(await p.locator(".title").innerText(), "Walks from the door"); });
check("a comment on words", "trip", {}, async (p, is) => { await line(p).click(); await p.press("Home"); await p.press("Shift+Control+ArrowRight"); await pause(p, 200); await p.press("Control+Shift+m"); await pause(p); await p.type("Or five?"); await p.press("Enter"); await pause(p); is(await p.locator(".cmm p").innerText(), "Or five?"); is(await p.locator(".blocks [data-cm]").count(), 1); });
check("a page dragged into another in the sidebar", "house", {}, async (p, is) => { await p.pull('.pt[data-id="meals"][data-sec="tree"]', '.pt[data-id="trip"][data-sec="tree"]'); is(await p.evaluate(() => find("meals").parent), "trip"); });
// ---- phone ----
check("a phone: the bar over the keyboard, a sheet of kinds, nothing wider than the screen", "house", { phone: true }, async (p, is) => {
  await p.locator(".k-text .txt").first().tap(); await pause(p); is(await p.locator(".pbar").count(), 1); await p.locator('.pbar [aria-label="Add"]').tap(); await pause(p, 250); is(await p.locator(".pop.sheet").count(), 1); await p.locator(".mi", { hasText: "Divider" }).tap(); await pause(p); is(await p.evaluate(() => main.ed.blocks.some((b) => b.type === "divider")), true);
  for (const w of ["house", "trip", "jobs", "rooms", "books", "diary"]) { await p.evaluate((w) => openPage(w), w); await pause(p, 200); is([w, await p.evaluate(() => document.documentElement.scrollWidth)], [w, 390]); }
});
// ---- speed: a page of 3,000 blocks and a table of 5,000 rows ----
await drain(5);
check("speed", "house", {}, async (p, is, ok) => {
  const t = await p.evaluate(async () => {
    const frame = () => new Promise((r) => requestAnimationFrame(() => setTimeout(r))), out = {};
    const time = async (n, f) => { const a = performance.now(); f(); document.body.offsetHeight; out[n] = Math.round((performance.now() - a) * 10) / 10; await frame(); await frame(); };
    await time("open 3,000 blocks", () => openPage("diary")); out.blocks = main.ed.blocks.length; out["drawn blocks"] = $$(".blocks .blk").length;
    const b = main.ed.blocks[2]; main.ed.focus(b.id, 0); await time("type a letter there", () => document.execCommand("insertText", false, "x")); await time("Enter there", () => document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })));
    main.scroller.scrollTop = 40000; await frame(); await frame(); await frame(); out["seen after a jump"] = main.ed.blockAt(500, 700) !== null;
    await time("open 5,000 rows", () => openPage("box")); out["drawn rows"] = $$(".tr[data-r]").length;
    const v = main.view; await time("sort 5,000 rows", () => { v.setView((x) => { x.sorts = [{ col: "name" }]; }); drawChanged(); }); await time("group 5,000 rows", () => { v.go("bg"); }); await time("change a cell", () => { setCells(v.db, [{ row: v.rows[0], col: "box", v: 3 }]); drawChanged(); });
    main.scroller.scrollTop = 90000; await frame(); await frame(); out["rows after a jump"] = $$(".tr[data-r]").length > 10;
    return out;
  });
  console.log(`      ${JSON.stringify(t)}`);
  ok(t["seen after a jump"] && t["rows after a jump"], "nothing drawn after a jump"); ok(t["drawn blocks"] < 400 && t["drawn rows"] < 80, "draws too much"); ok(t["type a letter there"] < 16 && t["open 3,000 blocks"] < 150 && t["open 5,000 rows"] < 150, "slow");
});

await drain(1);
if (pics) {
  const to = (y) => (p) => p.evaluate((y) => { main.scroller.scrollTop = y; }, y), tab = (t) => async (p) => { await p.locator(".vtab", { hasText: t }).click(); await pause(p, 300); }, more = (...f) => async (p) => { for (const x of f) await x(p); };
  const slash = async (p) => { await line(p).click(); await p.type("Things to sort out"); await p.press("Enter"); await p.type("/"); };
  const handle = async (p) => { await to(430)(p); await pause(p, 200); await p.locator(".k-text .txt").first().hover(); await pause(p); await p.locator(".grip2 .hold").click(); await p.press("ArrowDown"); await p.press("ArrowRight"); };
  shot("01-page", "house"); shot("02-page-dark", "house", { dark: true }, to(430)); shot("03-slash", "empty", {}, slash); shot("04-handle", "house", {}, handle);
  shot("05-selected-text", "house", {}, async (p) => { await to(430)(p); await pause(p, 250); await p.evaluate(() => { const b = main.ed.blocks[2]; main.ed.focus(b.id, 34, 65); }); });
  shot("06-columns-by-dragging", "meals", {}, async (p) => { await p.locator(".blk").nth(1).hover(); await pause(p); await p.pull(".grip2 .hold", ".blk >> nth=0", { end: [.985, .5], drop: false }); });
  shot("07-toggles-file", "house", {}, async (p) => { await p.evaluate(() => main.ed.goto(main.ed.blocks.find((b) => plain(b.text) === "Good to know").id)); }); shot("08-code-video-dark", "trip", { dark: true }, to(760));
  shot("09-picture-at-the-line", "empty", {}, async (p) => { await line(p).click(); await p.type("/photo"); await p.press("Enter"); await p.locator(".tabs2 button", { hasText: "Photos" }).click(); });
  shot("10-table", "jobs"); shot("11-new-column", "jobs", {}, async (p) => { await p.locator('.thead [aria-label="Add a column"]').click(); await pause(p, 250); await p.type("Priority"); });
  shot("12-option-by-typing", "jobs", {}, async (p) => { await cell(p, "j-3", "tags").click(); await pause(p); await p.type("Noisy"); }); shot("13-formula", "jobs", {}, async (p) => { await cell(p, "j-5", "vat").click(); await pause(p); await p.press("End"); await p.type(" + da"); });
  shot("14-row-at-the-side", "jobs", {}, async (p) => { await cell(p, "j-3", "name").hover(); await cell(p, "j-3", "name").locator(".openr").click(); });
  shot("15-board", "jobs", {}, tab("By status")); shot("16-calendar", "jobs", {}, tab("Calendar")); shot("17-timeline-dark", "jobs", { dark: true }, tab("Timeline")); shot("18-gallery", "books"); shot("19-filters", "jobs", {}, more(tab("Still to pay"), (p) => p.locator('.vtools [aria-label="Filter"]').click()));
  shot("20-roll-ups", "rooms"); shot("21-five-thousand-rows", "box", {}, more(tab("By kind"), to(30000)));
  shot("22-history", "house", {}, (p) => p.locator(".topbar .hist").click()); shot("23-comments", "house", {}, more(to(430), (p) => p.locator(".topbar .cmt").click())); shot("24-search", "house", {}, async (p) => { await p.press("Control+k"); await p.type("tile"); }); shot("25-trash", "house", {}, (p) => p.locator(".trashb").click()); shot("26-corner-menu", "house", {}, (p) => p.locator('.topbar [aria-label="More"]').click());
  const ph = { phone: true }, dk = { phone: true, dark: true };
  shot("p1-page", "house", ph); shot("p2-writing", "house", ph, (p) => p.locator(".k-text .txt").first().tap()); shot("p3-kinds-dark", "house", dk, async (p) => { await p.locator(".k-text .txt").first().tap(); await pause(p); await p.locator('.pbar [aria-label="Add"]').tap(); }); shot("p4-sidebar", "house", ph, (p) => p.locator(".tomenu").tap()); shot("p5-table-dark", "jobs", dk); shot("p6-board", "jobs", ph, tab("By status")); shot("p7-calendar", "jobs", ph, tab("Calendar")); shot("p8-timeline", "jobs", ph, tab("Timeline")); shot("p9-row-dark", "j-3", dk); shot("p10-history", "house", ph, async (p) => { await p.locator('.topbar [aria-label="More"]').tap(); await p.locator(".mi", { hasText: "History" }).tap(); await pause(p, 200); await p.locator(".vlist button").nth(2).tap(); });
  await drain(4);
}
await browser.close();
if (errors.length) console.log(`\nErrors in the page:\n${[...new Set(errors)].slice(0, 5).join("\n")}`);
console.log(`\n${passed} passed, ${failed.length} failed`);
process.exit(failed.length || errors.length ? 1 : 0);
