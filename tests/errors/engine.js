// A made-up app under the real page (errors-test.js): signed in and
// unlocked, and every command but a few fails with a text that names
// something of the person's, MARK
"use strict";

const MARK = "Zanzibar4821";
window.engine = {
  MARK, asked: [], answers: {}, status: {
    setUp: true, unlocked: true, needsPin: true, keyStore: "the TPM", version: "0.14.0", signIn: ["recovery", "securityKey", "approve"],
    settings: { background: true, autostart: true, idleMinutes: 15, cacheMb: 200, space: "", apps: {}, homeOrder: { keys: [], at: 0 }, crashReports: true, passwords: true },
    account: { username: MARK, ways: [], reminder: false, admin: true, removals: [], vouched: true, deviceChangesLeft: 9 }, username: MARK, mailDomain: "commonty.org", organisations: true, developer: true,
    apps: ["mail", "files", "photos", "movies", "git", "games", "passwords", "pages", "computers"], uploads: { waiting: 0, error: null }, notOnBoxes: [], canScan: false,
  },
};
window.__TAURI__ = {
  core: {
    convertFileSrc: () => "/none/",
    async invoke(name, args) {
      engine.asked.push(name);
      if (name === "status") return structuredClone(engine.status);
      if (name === "activity" || name === "lock") return null;
      // as app/tauri/src/explain.rs answers
      if (name === "explain") return { app: { version: "0.14.0", commit: "abc1234", system: "NixOS 26.05" }, ...(/could not open|did not answer/.test(args.text) ? { plain: args.text.replaceAll(MARK, "…"), where: "app/device/src/files.rs:12", causes: ["no box answered (app/device/src/net.rs:3)"] } : {}) };
      // what the test has an app answer after all: `files list`
      const said = engine.answers[`${name} ${args?.action?.do}`];
      if (said) return structuredClone(said);
      await args?.action?.when;
      (engine.asked ??= []).push({ name, args });
      // nobody answered: as core/accounts/client/src/away.rs marks it
      throw engine.away ? `the box of ${MARK} did not answer\u2063\u2060\u2063` : `could not open ${MARK}`;
    },
  },
  event: { listen: async () => () => {} },
};
