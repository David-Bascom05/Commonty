// Translate in a real window (tests/window/look.mjs): the files to download, a
// talk between two, listening only, and its settings.
//   node states/translate.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const LONG = "And then the third one is the house by the lake, where the grandparents have lived for thirty-one years and where the boiler man comes on the first Monday of March.";
const APP = `(() => {
  const full = window.__mode === "full";
  let choices = { yours: "en", listenOnly: false, textSize: 1, speak: false, mobileData: false, speaker: false }, running = false, talk = 1;
  const line = (n, side, heard, said) => ({ line: n, side, heard, hearing: "", said, draft: "" });
  const lines = [line(0, "theirs", "你好，请问附近有没有地铁站？", "Hello, is there a subway station nearby?"), line(1, "yours", ${JSON.stringify(LONG)}, "第三个是湖边的房子，祖父母在那里住了三十一年，修锅炉的人三月的第一个星期一来。"), line(2, "theirs", "谢谢。", "Thank you.")];
  const state = () => ({ choices, running, talk, rev: 3, lines: running ? lines : [], error: null, behind: false, lost: 0,
    models: { published: true, listed: true, adding: false, size: 1182286609, here: full ? 1182286609 : 0, ready: full, downloading: false, problem: null, enoughMemory: true },
    voice: { can: true, missing: choices.speak ? ["zh"] : [], behind: false, earbuds: false } });
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["mail", "translate"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    translate: (a) => { if (a.do === "start") running = true; if (a.do === "stop") running = false; if (a.do === "set") choices = { ...choices, ...a }; return state(); },
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "translate" && window.__mode === "refused") return Promise.reject("the disk does not answer");
    if (name === "translate" && window.__mode === "waiting") return new Promise(() => {});
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;
const press = (words) => `[...document.querySelectorAll(".tr-screen button")].find((b) => b.textContent.trim() === "${words}")?.click();`;

await look({
  app: APP,
  views: [
    ["open", "translate", {}, "", { full: [["Start", true]], refused: [["could not be read", true]], waiting: [["Loading", true]], empty: [["Download", true], ["to download", true]] }],
    ["talk", "translate", {}, press("Start"), { full: [["Stop", true], ["subway station", true]] }],
    ["settings", "translateSettings", {}, "", { full: [["Translation files", true], ["Delete", true]], empty: [["Not downloaded", true]] }],
  ],
});
