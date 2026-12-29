// Passwords' pages by the page rules: filled, empty, refused and not answered yet (tests/window/look.mjs).
//   node states/passwords-pages.mjs <app/web> <chromium> [folder for pictures]
// Every entry is made up.
import { look } from "../look.mjs";

const APP = `(() => {
  const full = () => window.__mode === "full", iso = (days) => new Date(Date.now() - days * 864e5).toISOString();
  const entry = (id, type, name, more) => ({ id, type, name, editable: true, favorite: false, folderId: null, notes: null, revisionDate: iso(3), deletedDate: null, ...more });
  const long = "a-name-with-no-space-in-it-at-all-that-goes-on-for-ever-and-ever@a-long-host-name.example";
  const items = [
    entry("a", 1, "Bank", { folderId: "f", notes: "Two lines\\nof notes", login: { username: long, password: "made-up-1", totp: "JBSWY3DPEHPK3PXP", uris: [{ uri: "https://bank.example/" + long }] } }),
    entry("b", 1, "The shop with a rather long name that does not fit in the list", { login: { username: "ana", password: "made-up-2", totp: null, uris: [] } }),
    entry("c", 3, "Card", { card: { cardholderName: "Ana Example", brand: "Visa", number: "4111111111111111", expMonth: "4", expYear: "2031", code: "123" } }),
    entry("d", 2, "Note", { notes: "made up", secureNote: { type: 0 } }),
    entry("e", 4, "Me", { identity: { firstName: "Ana", lastName: "Example", email: long, city: "Town" } }),
    entry("g", 1, "Old login", { deletedDate: iso(5), login: { username: "old", password: "made-up-3", totp: null, uris: [] } }),
  ];
  const answers = {
    status: () => ({ on: true, open: true, setUp: false, supported: true, signedIn: [], minutes: 10, icons: true }),
    items: () => ({ items: full() ? items : [], folders: full() ? [{ id: "f", name: "Money" }] : [], shared: [], revision: 1 }),
    sends: () => ({ available: true, sends: full() ? [{ id: "s", type: 0, name: "For Bo", text: "made up", link: "https://links.example/#" + long, deletionDate: iso(-5), accessCount: 1, maxAccessCount: 3 }] : [] }),
    emergency: () => ({ available: false }), draftRead: () => ({ drafts: [] }),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", account: { name: "ann" }, apps: ["passwords"], settings: {} });
    if (name !== "passwords") return Promise.resolve(null);
    if (window.__mode === "refused") return Promise.reject("the disk does not answer");
    if (window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[args.action.do]?.(args.action) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const section = (name) => `[...document.querySelectorAll(".pw-side [role=tab]")].find((x) => x.textContent.startsWith(${JSON.stringify(name)}))?.click()`;
const button = (name) => `[...document.querySelectorAll(".pw c-button button, .pw button")].find((x) => x.checkVisibility() && x.textContent.trim() === ${JSON.stringify(name)})?.click()`;
const later = (...steps) => steps.reduceRight((next, s) => `${s}; setTimeout(() => { ${next} }, 120);`, "");
const refused = [[why, true], ["Try again", true], ["start here", false]];
const waiting = [["start here", false], ["No ", false]];
const says = (full, empty) => ({ full: full.map((w) => [w, true]), empty: empty.map((w) => [w, true]), refused, waiting });
await look({
  app: APP,
  views: [
    ["all", "passwords", {}, section("All"), says(["Logins", "Cards"], ["Your passwords start here", "Add a login", "Import"])],
    ["cards", "passwords", {}, section("Cards"), says(["Card"], ["No cards yet", "Add a card"])],
    ["notes", "passwords", {}, section("Notes"), says(["Note"], ["No notes yet", "Add a note"])],
    ["identities", "passwords", {}, section("Identities"), says(["Me"], ["No identities yet"])],
    ["links", "passwords", {}, section("Shared links"), says(["For Bo"], ["No shared links yet"])],
    ["trash", "passwords", {}, section("Trash"), { full: [["Old login", true]], refused, waiting }],
    ["edit", "passwords", {}, later(section("All"), `document.querySelector("#pw-list c-listitem")?.click()`, button("Edit")), { full: [["Save", true], ["Cancel", true]], refused, waiting }],
    ["settings", "passwordsSettings", {}, "", { full: [["Turn off on this device", true]], empty: [["Import and export", true]], refused: [["Passwords settings", true], [why, true], ["Try again", true]], waiting: [["Passwords settings", true]] }],
    ["import", "passwordsSettings", { page: "import" }, "", { full: [["Show what would be added", true]] }],
    ["apps", "passwordsSettings", { page: "apps" }, ""],
  ],
  // on a phone the list comes first; an entry pressed takes its place, and Back brings the list again
  also: async (p, mode, width) => {
    if (mode !== "full" || width > 900) return [];
    const list = `document.querySelector("#pw-list c-listitem")?.checkVisibility()`, entry = `document.querySelector(".pw-it h1")?.textContent`;
    await p.run(`import("./app.js").then((m) => { m.go("passwords"); })`);
    // the form opened above is still there, as it should be
    await p.until(`document.querySelector(".pw-name-input")`, "the form");
    await p.run(`[...document.querySelectorAll(".pw c-button")].find((x) => x.textContent.trim() === "Cancel").click()`);
    await p.until(list, "the list");
    await p.run(`[...document.querySelectorAll("#pw-list c-listitem")].find((x) => x.textContent.includes("Card")).click()`);
    await p.until(`${entry} === "Card" && !(${list})`, "the entry");
    // its whole name can be read, however long
    for (const name of ["Passport", "The shop with a rather long name that does not fit in the list"]) {
      const cut = await p.run(`(() => { const h = document.querySelector(".pw-it h1"), was = h.textContent; h.textContent = ${JSON.stringify(name)}; const cut = h.scrollWidth > h.clientWidth || h.scrollHeight > h.clientHeight + 1; h.textContent = was; return cut; })()`);
      if (cut) throw new Error(`cut short on a phone: ${name}`);
    }
    await p.run(`[...document.querySelectorAll(".pw c-button")].find((x) => x.textContent.trim() === "Back").click()`);
    await p.run("new Promise((r) => setTimeout(r, 300))");
    return (await p.run(list)) ? [] : ["Back does not lead to the list"];
  },
});
