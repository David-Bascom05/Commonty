// Music's own settings, in a real window (tests/window/look.mjs)
//   node states/music.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const full = () => window.__mode === "full", sound = { on: false, fade: 0, fadeMost: 12, most: 120, hz: [31, 62, 125, 250, 500, 1000, 2000, 4000, 8000, 16000], bands: Array(10).fill(0) };
  const answers = { prefs: () => ({ songs: full() ? 1204 : 0, trash: full() ? 3 : 0, folders: true }), sound: () => sound, subsonic: () => ({ supported: true, on: false }),
    foldersView: () => ({ folders: full() ? [{ name: "Bandcamp", at: "1" }] : [], running: false, last: 0, failed: [] }) };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "status") return Promise.resolve({ setUp: true, unlocked: true, username: "ann", version: "0.14.0", apps: ["music"], settings: {}, uploads: { waiting: 0 }, notOnBoxes: [], account: { username: "ann", vouched: true, ways: [], removals: [] } });
    if (name !== "music") return Promise.resolve(null);
    if (window.__mode === "waiting") return new Promise(() => {});
    // the sound's own file alone does not read
    if (window.__mode === "refused" && args.action.do === "sound") return Promise.reject("the disk does not answer");
    return Promise.resolve(structuredClone(answers[args.action.do]?.() ?? null));
  } } };
})();`;

await look({
  app: APP,
  views: [["settings", "musicSettings", {}, "", {
    full: [["1204 songs, 3 in Trash", true], ["Bandcamp", true], ["Fade one song into the next", true], ["could not be read", false]],
    empty: [["0 songs", true]],
    refused: [["The sound settings of this device could not be read: the disk does not answer", true], ["Make a small copy of each song", true], ["Look-ups", true], ["0 songs", true], ["Subsonic apps", true], ["Fade one song into the next", false]],
  }]],
});
