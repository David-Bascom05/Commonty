// Computers in a real window, over made-up answers: the list, one computer
// and the form for a new one, filled, empty, refused and not answered yet, at
// a desktop's, a small laptop's and a phone's size. A page that has nothing
// to show says why, and nothing is cut off or lies over anything else.
//   node states/computers.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), GB = 2 ** 30;
  const one = (id, name, state, more) => ({ id, name, state, os: "nixos", cores: 2, memory: 4, system: 16, home: 32, box: "cellar", address: "fd7a:115c:a1e0:ab12:4843:cd96:6258:b240", ours: true, ...more });
  const all = [one("a", "dev", "running"), one("b", "a-computer-with-a-name-of-forty-letters1", "failed", { ours: false, box: "a-box-with-a-longer-name", failed: "its box has no room for 4 GB more" }),
    one("c", "build", "stopped", { cores: 0.25, notLarger: "its box, a-box-with-a-longer-name, has 40 GB of disk free" }), one("d", "old", "trash")];
  const images = [{ id: "nixos", name: "NixOS", base: "nixos" }, { id: "ubuntu", name: "Ubuntu", base: "ubuntu" }];
  const room = { nixos: { any: { cores: 8, memory: 24, box: "cellar" }, mine: null }, ubuntu: { any: { cores: 1, memory: 2, box: "attic" }, mine: null } };
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["computers"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    computers: (a) => ({ known: null, list: { computers: window.__mode === "full" ? all : [], room: window.__mode === "full" ? room : {}, images: window.__mode === "full" ? images : images.slice(0, 1) },
      now: { running: true, grown: true, since: now - 7200, cpu: 0.4, memory: { used: 3 * GB, total: 4 * GB }, system: { used: 5 * GB, total: 16 * GB }, home: { used: 30 * GB, total: 32 * GB },
        events: [{ what: "failed", why: "its box has no room for 4 GB more", at: now - 90 }, { what: "started", at: now - 7200 }] },
      reach: window.__mode === "full" ? { ports: [{ port: 3000, name: "node", here: 3000 }, { port: 5432, name: null, here: null }, { port: 8080, name: "a-program-with-a-very-long-name-of-forty-1", here: 49152 }] } : new Promise(() => {}),
      saves: window.__mode === "full" ? { saves: Array.from({ length: 40 }, (_, n) => ({ at: now - 3000 - n * 86400, save: String(n).padStart(16, "0") })), doing: "save", step: { what: "saving", done: 3, of: 8 }, bytes: 18 * GB, error: null }
        : { saves: [], doing: null, step: {}, error: "your storage has no room for its save: it takes 12.4 GB" },
      apps: window.__mode === "full" ? { apps: [["postgres", "PostgreSQL", "running", { user: "postgres", password: true }], ["uptime-kuma", "Uptime Kuma", "failed", { web: true, why: "it did not start: mkdir: cannot create directory /var/lib/a-folder-with-a-long-name: Permission denied" }],
        ["a", "An app that is coming", "updating", {}], ["b", "An app switched off", "stopped", { web: true }], ["c", "An app of a system that was reset", "gone", {}], ["d", "One with no room", "none", { not: "it needs 4.0 GB of the system's disk, and 1.2 GB are free" }]]
        .map(([id, name, state, more]) => ({ id, name, state, about: "What it is for, in a few words", web: false, port: 5432, user: null, password: false, ...more })) } : { apps: [], not: "Apps are not on NixOS yet" },
      savesKept: { computers: window.__mode === "full" ? [{ id: "a", name: "dev", here: true, at: now - 3000, count: 40, bytes: 18 * GB, os: "nixos", cores: 2, memory: 4 },
        { id: "z", name: "a-computer-with-a-name-of-forty-letters1", here: false, at: now - 9e6, count: 1, bytes: 3 * GB, os: "debian", cores: 1, memory: 2 },
        { id: "y", name: "halfway", here: false, at: null, count: 0, bytes: 2 * GB, os: null, cores: null, memory: null }] : [] } })[a.do],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "computers" && window.__mode === "refused") return args.action.do === "known" ? Promise.resolve(null) : Promise.reject("the controller does not answer");
    if (name === "computers" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const none = "No room right now";
await look({
  app: APP,
  views: [
    ["list", "computers"],
    ["apps", "computerApps", { id: "b", name: "a-computer-with-a-name-of-forty-letters1" }, "", { full: [["Copy address", true], ["Permission denied", true], ["1.2 GB are free", true]], empty: [["not on NixOS yet", true]], refused: [["the controller does not answer", true], ["Try again", true]], waiting: [["Connecting", true]] }],
    ["one", "computer", { id: "a" }, "", { refused: [["the controller does not answer", true], ["Try again", true], ["Computers", true]], waiting: [["Computers", true]] }],
    ["failed", "computer", { id: "b" }],
    ["reach", "computer", { id: "a" }, "setTimeout(() => [...document.querySelectorAll('.cp-connect button')].find((b) => b.textContent === 'Open website or program')?.click(), 300);",
      { full: [["node", true], ["Port 5432", true], ["Another port", true], ["Disconnect", true], ["Connecting", false]] }],
    ["settings", "computersSettings"],
    ["size", "computerSettings", { id: "a", tab: "general" }, "setTimeout(() => document.querySelector('.cp-under')?.scrollIntoView({ block: 'end' }), 300);", { full: [["Its system uses the new space after a restart.", true], ["Restart now", true], ["Larger disk", true], ["not made larger", false]] }],
    ["size not made larger", "computerSettings", { id: "c", tab: "general" }, "setTimeout(() => document.querySelector('.cp-under')?.scrollIntoView({ block: 'end' }), 300);", { full: [["Its disk was not made larger: its box, a-box-with-a-longer-name, has 40 GB of disk free", true], ["Restart now", false]] }],
    ["larger disk", "computerSettings", { id: "a", tab: "general" }, "setTimeout(() => [...document.querySelectorAll('.cp-made button')].find((b) => b.textContent === 'Larger disk')?.click(), 300);", { full: [["It has 48 GB now", true], ["Make larger", true]] }],
    ["backups", "computerSettings", { id: "a", tab: "backups" }, "", { full: [["Saving · 37%", true], ["Go back", true], ["Show all", true], ["40 backups, kept until you delete them", true], ["Delete all", true]] }],
    ["all backups", "computersSettings", { tab: "backups" }, "", { full: [["No longer here", true], ["Of a backup that is not finished", true]], empty: [["No backups yet", true]] }],
    ["one gone", "computersSettings", { tab: "backups", of: "z" }, "", { full: [["New computer", true], ["Go back", false]] }],
    ["new", "computers", {}, "document.querySelector('.cp-new-btn').click();", { full: [["on cellar", true]], empty: [[none, true]], refused: [[none, false], ["the controller does not answer", true]], waiting: [[none, false]] }],
    // another system: only the boxes that hold it count
    ["new ubuntu", "computers", {}, "document.querySelector('.cp-new-btn').click(); setTimeout(() => [...document.querySelectorAll('.cp-image')].find((b) => b.textContent === 'Ubuntu')?.click(), 300);",
      { full: [["up to 1 core · 2 GB on attic", true], ["on cellar", false]], empty: [[none, true]], refused: [["the controller does not answer", true]], waiting: [[none, false]] }],
  ],
  // the form is open before the list has come: what there is room for stands in it once it has
  also: async (p, mode) => {
    if (mode !== "waiting") return [];
    await p.run("window.__mode = 'full'; import('./app.js').then((m) => { m.go('computers'); document.querySelector('.cp-new-btn').click(); })");
    await p.run("new Promise((r) => setTimeout(r, 300))");
    const now = await p.run("[document.querySelector('.cp-limit').textContent, document.querySelector('.cp-pop .c-popup-foot .primary').disabled].join()");
    return now === "up to 8 cores · 24 GB on cellar,false" ? [] : [`the open form was not told what there is room for: ${now}`];
  },
});
