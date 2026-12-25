// Mail in a real window (tests/window/look.mjs): the list, a message, writing
// and the addresses.
//   node states/mail.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const one = (id, more) => ({ id, received: now - 3600 * Number(id), from: "", fromAddress: "somebody.with.a.long.address@mail.example.com", to: "ann", subject: "About the boiler", read: true, spam: false, sent: false, member: false, spoofed: false, labels: [], attachments: 0, label: "outside", canReply: false, ...more });
  const all = [one("1", { member: true, from: "bob", read: false, canReply: true }), one("2", { from: "Your bank with a rather long display name", spoofed: true, label: "unverified", attachments: 2, labels: ["a-label-with-a-long-name", "house"], subject: "A subject that goes on for longer than the list is wide, and then some more of it" }), one("3", { sent: true, from: "ann", to: "bob", subject: "What Ann wrote" }), one("30", { subject: "" })];
  const files = ["plan.pdf", "a-file-with-a-very-long-name-that-has-no-space-in-it-at-all-and-goes-on-for-ever.tar.gz"].map((name, index) => ({ name, index, size: 1.2e6, ext: name.split(".").pop(), mime: "application/octet-stream" }));
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "example.com", apps: ["mail"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    mail: (a) => ({ list: { entries: some(all), unread: full() ? 1234 : 0, addresses: some(["shopping.ab2c", "a-long-name-for-one-address.x7yz"]), protectionWarning: full() ? "3 messages could not be opened on this device" : null },
      takeIn: { changed: false }, drafts: some([{ id: "d1", to: "bob", subject: "Half a letter", at: now - 60, files: 1, versions: 2, maybeSent: true }, { problem: "a draft cannot be read now" }]), aliases: some([{ name: "shopping.ab2c", on: true }, { name: "a-long-name-for-one-address.x7yz", on: false }]),
      open: a.do === "open" && { entry: all.find((e) => e.id === a.id), html: null, links: ["https://example.com/a/long/way/to/somewhere?with=a&lot=of&words=in-it-that-never-end-and-never-break"], parts: [{ text: "Hello Ann, " }, { link: 0 }, { text: " and more.\\n\\nBob" }],
        attachments: a.id === "2" ? files : [], blocked: a.id === "2" ? 2 : 0, note: null, noReply: "Mail from outside cannot be answered" } })[a.do],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "mail") {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer").finally(() => { if (args.action.do === "list") window.__asked = (window.__asked ?? 0) + 1; });
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const PRESS = (name) => `[...document.querySelectorAll(".folder, .phone-tabs button")].find((b) => b.checkVisibility() && b.textContent.trim().startsWith("${name}")).click()`;
await look({
  app: APP,
  views: [
    ["list", "mail", {}, "", { full: [["About the boiler", true]], empty: [["Inbox is empty", true]], refused: [["Inbox is empty", false], [why, true], ["Try again", true]], waiting: [["Inbox is empty", false]] }],
    ["message", "mail", { open: "2" }],
    ["compose", "compose", { to: "bob", subject: "Re: About the boiler" }],
    ["addresses", "addresses", {}, "", { full: [["shopping.ab2c@example.com", true]], refused: [[why, true]] }],
    ["drafts", "mail", {}, PRESS("Drafts"), { full: [["Half a letter", true], ["a draft cannot be read now", true]], empty: [["No drafts", true]], refused: [["No drafts", false], [why, true], ["Try again", true]], waiting: [["No drafts", false]] }],
  ],
  also: async (p, mode, width) => {
    // what must come is waited for, up to 10 s: a slow machine shows it later
    const items = () => p.run("document.querySelector('.items')?.innerText ?? ''"), found = [];
    const until = async (is) => { let said = await items(); for (let i = 0; i < 100 && !is(said); i++) { await p.run("new Promise((r) => setTimeout(r, 100))"); said = await items(); } return is(said) ? null : said; };
    const expect = async (is, words) => { const said = await until(is); if (said !== null) found.push(`${words}: ${JSON.stringify(said.slice(0, 60))}`); return said === null; };
    const press = (name) => p.run(PRESS(name));
    const mail = async () => { await p.run(`import("./app.js").then((m) => { m.go("mail"); })`); await press("Inbox"); };
    const list = (said) => said.includes("About the boiler");
    if (mode === "refused") {
      await mail();
      if (await expect((said) => said.includes("Try again"), "a refused list has no Try again")) {
        await p.run(`window.__mode = "full"; document.querySelector(".items c-empty c-button button")?.click()`);
        await expect(list, "Try again did not show the messages");
      }
    }
    if (mode === "full") {
      const see = async (is, words) => { for (let i = 0; i < 50; i++) { if (await p.run(is)) return; await p.run("new Promise((r) => setTimeout(r, 100))"); } found.push(words); };
      const pause = () => p.run("new Promise((r) => setTimeout(r, 300))");
      const row = (id) => p.run(`document.querySelector('.msg[data-id="${id}"]').click()`);
      const shows = (subject, id) => `document.querySelector(".reader h2")?.textContent.startsWith(${JSON.stringify(subject)}) && document.querySelector(".msg.on")?.dataset.id === "${id}"`;
      await mail();
      if (!await expect(list, "the list is not there")) return found;
      await row("3");
      await see(shows("What Ann wrote", "3"), "a sent message does not open");
      if (await p.run(`[...document.querySelectorAll(".cmdbar .cmd, .phone-acts button")].some((b) => b.textContent.trim() === "Spam" && !b.disabled)`)) found.push("Spam is offered for a message the person sent");
      await mail();
      await row("2");
      await see(shows("A subject that", "2"), "the message does not open");
      await p.run(`document.querySelector('.tags button[aria-label="Remove label house"]')?.click()`);
      await see(`[...document.querySelectorAll(".tags > *")].map((t) => t.textContent.trim()).join() === "a-label-with-a-long-name"`, "a label does not come off");
      // a phone has no folder pane and no command bar: all they offer is there
      if (width < 720) {
        await mail();
        const items = () => p.run(`[...document.querySelectorAll(".c-menu button")].map((b) => b.textContent.trim()).join("|")`);
        const choose = (name) => p.run(`[...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.trim() === "${name}")?.click()`);
        const opens = async (button) => { await p.run(`document.querySelector("${button} c-iconbutton button")?.click()`); await see(`document.querySelector(".c-menu")`, `${button} opens no menu`); return items(); };
        const offers = await opens(".phone-tabs");
        for (const w of ["Unread", "From members", "shopping.ab2c@example.com", "Manage addresses"]) if (!offers.includes(w)) found.push(`a phone does not offer ${w}`);
        await choose("shopping.ab2c@example.com");
        await see(`(() => { const h = document.querySelector(".list-head h1"); return h.checkVisibility() && h.textContent === "shopping.ab2c@example.com"; })()`, "the address picked on a phone is not named");
        await press("Inbox");
        await see(`!document.querySelector(".list-head h1").checkVisibility()`, "the inbox pressed does not come back from an address");
        await row("2");
        await see(shows("A subject that", "2"), "the message does not open");
        const acts = await opens(".phone-acts");
        for (const w of ["Mark unread", "Label", "Spam"]) if (!acts.includes(w)) found.push(`a phone does not offer ${w}`);
        await choose("Label");
        await see(`document.activeElement?.closest(".label-field")?.checkVisibility()`, "a phone has no field for a label");
      }
      // a list that stands stays when it cannot be read again; another folder never shows it as its own
      await mail();
      if (!await expect(list, "the list is not there")) return found;
      await p.run(`window.__asked = 0; window.__mode = "refused"; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } }))`);
      await p.until("window.__asked > 0", "the list read again").catch(() => found.push("a change does not read the list again"));
      await p.run("new Promise((r) => setTimeout(r, 200))");
      if (!list(await items())) found.push("the list that stood is gone");
      // Drafts asks for the inbox's list beside its own: neither stands for the other
      await press("Drafts");
      await expect((d) => d.includes("Half a letter"), "Drafts, read before and refused now, shows");
      await p.run("new Promise((r) => setTimeout(r, 200))");
      await press("Inbox");
      await expect((said) => said.includes(why) && !said.includes("Half a letter"), "the inbox after Drafts, refused, shows");
      await press("Sent");
      await expect((said) => !list(said) && said.includes(why), "Sent, refused, shows");
    }
    return found;
  },
});
