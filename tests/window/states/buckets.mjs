// Buckets in a real window (tests/window/look.mjs).
//   node states/buckets.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const key = (id, name, bucket, n) => ({ id, name, bucket, ends: now + 9e6, last_used: null, actions: ["get", "list", "put", "delete", "x", "y"].slice(0, n) });
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["files"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    buckets: (a) => ({ waiting: { waiting: [] }, list: { address: "http://127.0.0.1:41999", waiting: some([{ id: "1", key: "Backups", what: "Delete 12 files in my-backups" }]),
      buckets: some(["my-backups", "a-bucket-with-a-name-as-long-as-a-bucket-s-name-may-ever-be-63c"]), keys: some([key("K", "Backups", "my-backups", 6), key("L", "A program with a long name on this computer", "my-backups", 3)]),
      public: full() ? { "my-backups": { host: "files.with-a-long-name.example.org", listing: true, setup: { bucket: "my-backups", key: "ab12".repeat(16) } } } : {} } })[a.do],
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "buckets") {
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
    ["buckets", "buckets", {}, "", { full: [["my-backups", true]], empty: [["Make bucket", true]], refused: [[why, true], ["Try again", true], ["Files", true]], waiting: [["Files", true]] }],
  ],
  // Try again asks again
  also: async (p, mode) => {
    if (mode !== "refused") return [];
    await p.run("window.__mode = 'full'; document.querySelector('c-empty c-button button')?.click(); new Promise((r) => setTimeout(r, 200))");
    return (await p.run("document.querySelector('#view').innerText")).includes("my-backups") ? [] : ["Try again did not show the buckets"];
  },
});
