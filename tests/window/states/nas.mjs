// NASes in a real window (tests/window/look.mjs): Settings' list, one with
// its folders, what is in a folder, and adding one to the end.
//   node states/nas.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const KEY = "ab".repeat(32);
const LONG = "Holiday films from the summer in the mountains with everyone who came along and the dog.2160p.mkv";
const APP = `(() => {
  const all = [
    { key: "${KEY}", name: "Attic", code: "abab abab abab abab", folders: ["films", "taxes and everything else that is on paper since 1998"], open: ["films"], up: true, version: "0.1.0", asking: false },
    { key: "${"cd".repeat(32)}", name: "The one in the summer house by the lake", code: "cdcd cdcd cdcd cdcd", folders: [], open: [], up: false, version: null, asking: false },
  ];
  window.__did = [];
  const text = "services:\\n  commonty:\\n    image: commonty-nas:1\\n    environment:\\n      COMMONTY_JOIN: \\"" + "x".repeat(2400) + "\\"\\n";
  const page = (after) => after ? { entries: [{ name: "z.txt", dir: false, size: 0, changed: 1790000000 }], more: false, last: "z.txt" }
    : { entries: [{ name: "1998", dir: true, size: 0, changed: 1 }, { name: ${JSON.stringify(LONG)}, dir: false, size: 61234567890, changed: 1790000000 }], more: true, last: "b" };
  const nas = (a) => {
    if (a.do !== "all" && a.do !== "waiting") window.__did.push(a);
    if (a.do === "all") return { all: window.__mode === "empty" ? [] : all, saving: [], kinds: [["synology", "1026:100"], ["qnap", "1000:100"]].map(([kind, user]) => ({ kind, user })) };
    if (a.do === "begin") { if (!a.name) throw "A name has 1 to 40 letters"; return { text }; }
    if (a.do === "waiting") return { key: "${KEY}", code: "abab abab abab abab", folders: ["films"] };
    if (a.do === "allow") return { key: a.key };
    if (a.do === "set") { const n = all.find((x) => x.key === a.key); if (a.folder) n.open = a.on ? [...n.open, a.folder] : n.open.filter((f) => f !== a.folder); if (a.name) n.name = a.name; return { ok: true }; }
    if (a.do === "list") return window.__mode === "empty" ? { entries: [], more: false, last: "" } : page(a.after);
    return { ok: true };
  };
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", mailDomain: "commonty.org", signIn: [], apps: ["mail"], settings: {}, account: { username: "ann", ways: [{ kind: "device", name: "Laptop", thisDevice: true }], removals: [] } }),
    nas, my_boxes: () => [], control: () => [], apps: () => ({ apps: {}, running: {} }), org: () => [],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "nas" && window.__mode === "refused") return Promise.reject("The NAS does not answer");
    if (name === "nas" && window.__mode === "waiting") return new Promise(() => {});
    try { return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null)); } catch (e) { return Promise.reject(e); }
  } } };
})();`;

await look({
  app: APP,
  views: [
    ["hardware", "settings", { tab: "hardware" }, "", { full: [["Attic", true], ["Away", true]], empty: [["No NAS yet", true]], refused: [["The NAS does not answer", true]] }],
    ["one", "nas", { key: KEY }, "", { full: [["films", true], ["abab abab", true]], empty: [["was taken away", true]], refused: [["does not answer", true]], waiting: [["Loading…", true]] }],
    ["folder", "nas", { key: KEY, folder: "films" }, "", { full: [["1998", true], ["More", true]], empty: [["Nothing in it", true]], refused: [["does not answer", true]] }],
    ["add", "nasAdd", {}, "", { full: [["Runs as", true]], refused: [["Runs as", true]] }],
  ],
  also: async (p, mode) => {
    if (mode !== "full") return [];
    const found = [];
    const did = () => p.run("JSON.stringify(window.__did.splice(0))");
    const screen = (name, params) => p.run(`import("./app.js").then((m) => { m.go("${name}", ${JSON.stringify(params)}); })`);
    const press = (words) => p.run(`(() => { const b = [...document.querySelectorAll("#view button")].find((x) => x.checkVisibility() && x.textContent.trim() === ${JSON.stringify(words)}); if (!b) throw new Error("no button " + ${JSON.stringify(words)}); b.click(); })()`);
    // a folder opened, and one closed
    await screen("nas", { key: KEY });
    const switches = "[...document.querySelectorAll('#view [role=switch]')]";
    await p.until(switches + ".length === 2", "two folders");
    await did();
    await p.run(switches + "[1].click()");
    await p.until(switches + ".every((s) => s.ariaChecked === 'true')", "both open");
    if (!(await did()).includes('"on":true')) found.push("opening a folder was not asked for");
    // the rest of a long folder, once
    await screen("nas", { key: KEY, folder: "films" });
    await p.until("document.querySelectorAll('.nas c-row').length === 3", "the first page");
    await press("Show");
    await p.until("document.querySelector('.nas').innerText.includes('z.txt') && document.querySelectorAll('.nas c-row').length === 3", "the rest in its place");
    // a file saved
    await did();
    await press("Save");
    await p.until("window.__did.some((d) => d.do === 'save')", "a save asked for");
    // one added: what is missing said, then the text, the code, let in
    await screen("nasAdd", {});
    await p.until("document.querySelector('.nas input')", "the form");
    await press("Make the text");
    await p.until("document.querySelector('.nas').innerText.includes('1 to 40 letters')", "what is missing").catch(() => found.push("a missing name is not said"));
    await p.run("(() => { const f = document.querySelectorAll('.nas c-field'); f[0].value = 'Attic'; f[1].value = '/volume1/films'; })()");
    await did();
    await press("Make the text");
    await p.until("document.querySelector('.nas c-codebox code')?.textContent.startsWith('services:')", "the text");
    if (!(await did()).includes('"user":"1026:100","paths":["/volume1/films"]')) found.push("asked with something else than was typed");
    await p.until("document.querySelector('.nas .nas-code')?.textContent === 'abab abab abab abab'", "its code");
    await press("Allow");
    await p.until("[...document.querySelectorAll('.nas h2')].some((h) => h.textContent.startsWith('Folders open'))", "its page");
    if (!(await did()).includes('"do":"allow","key":"' + "${KEY}".slice(0, 0))) found.push("not let in");
    return found;
  },
});
