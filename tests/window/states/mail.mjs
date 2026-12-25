// Mail in a real window (tests/window/look.mjs): the list, a message, writing
// and the addresses.
//   node states/mail.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const one = (id, more) => ({ id, received: now - 3600 * Number(id), from: "", fromAddress: "somebody.with.a.long.address@mail.example.com", to: "ann", subject: "About the boiler", read: true, spam: false, sent: false, member: false, spoofed: false, labels: [], attachments: 0, label: "outside", canReply: false, ...more });
  const all = [one("1", { member: true, from: "bob", read: false, canReply: true }), one("2", { from: "Your bank with a rather long display name", spoofed: true, label: "unverified", attachments: 2, labels: ["a-label-with-a-long-name", "house"], subject: "A subject that goes on for longer than the list is wide, and then some more of it" }), one("30", { subject: "" })];
  const files = ["plan.pdf", "a-file-with-a-very-long-name-that-has-no-space-in-it-at-all-and-goes-on-for-ever.tar.gz"].map((name, index) => ({ name, index, size: 1.2e6, ext: name.split(".").pop(), mime: "application/octet-stream" }));
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "example.com", apps: ["mail"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    mail: (a) => ({ list: { entries: some(all), unread: full() ? 1234 : 0, addresses: some(["shopping.ab2c", "a-long-name-for-one-address.x7yz"]), protectionWarning: full() ? "3 messages could not be opened on this device" : null },
      takeIn: { changed: false }, aliases: some([{ name: "shopping.ab2c", on: true }, { name: "a-long-name-for-one-address.x7yz", on: false }]),
      open: a.do === "open" && { entry: all.find((e) => e.id === a.id), html: null, links: ["https://example.com/a/long/way/to/somewhere?with=a&lot=of&words=in-it-that-never-end-and-never-break"], parts: [{ text: "Hello Ann, " }, { link: 0 }, { text: " and more.\\n\\nBob" }],
        attachments: a.id === "2" ? files : [], blocked: a.id === "2" ? 2 : 0, note: null, noReply: "Mail from outside cannot be answered" } })[a.do],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "mail") {
      if (window.__mode === "refused") return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
await look({
  app: APP,
  views: [
    ["list", "mail", {}, "", { full: [["About the boiler", true]], empty: [["Inbox is empty", true]], refused: [["Inbox is empty", false], [why, true], ["Try again", true]], waiting: [["Inbox is empty", false]] }],
    ["message", "mail", { open: "2" }],
    ["compose", "compose", { to: "bob", subject: "Re: About the boiler" }],
    ["addresses", "addresses", {}, "", { full: [["shopping.ab2c@example.com", true]], refused: [[why, true]] }],
  ],
  also: async (p, mode) => {
    const wait = "new Promise((r) => setTimeout(r, 200))", items = () => p.run("document.querySelector('.items').innerText");
    const pick = (name) => p.run(`[...document.querySelectorAll(".folder, .phone-tabs button")].find((b) => b.checkVisibility() && b.textContent.trim().startsWith("${name}")).click(); ${wait}`);
    const found = [];
    if (mode === "refused") {
      await p.run(`import("./app.js").then((m) => { m.go("mail"); return ${wait}; })`);
      await p.run(`window.__mode = "full"; document.querySelector(".items c-empty c-button button")?.click(); ${wait}`);
      if (!(await items()).includes("About the boiler")) found.push("Try again did not show the messages");
    }
    if (mode === "full") {
      // a list that stands stays when it cannot be read again; another folder never shows it as its own
      await p.run(`import("./app.js").then((m) => { m.go("mail"); return ${wait}; })`);
      await p.run(`window.__mode = "refused"; window.dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["mail"] } })); ${wait}`);
      if (!(await items()).includes("About the boiler")) found.push("the list that stood is gone");
      await pick("Sent");
      const sent = await items();
      if (sent.includes("About the boiler") || !sent.includes(why)) found.push("Sent, refused, shows " + JSON.stringify(sent.slice(0, 60)));
    }
    return found;
  },
});
