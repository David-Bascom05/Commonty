// A repository's settings, used as a person would, with a box that answers
// late or not at all (docs/design/git.md, Pages). The verdict is the page's
// text
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";

const settle = (ms = 30) => new Promise((done) => setTimeout(done, ms));
const box = document.getElementById("box");

// a page of the settings over a made-up repository, and what was asked of it
async function page(section, { repo: given = {}, ...answers } = {}) {
  document.querySelectorAll(".c-popup, .c-popup-veil").forEach((e) => e.remove());
  const repo = { owner: "ann", name: "garden", public: false, defaultBranch: "main", description: "Beds", topics: ["garden"], ...given };
  const asked = [], toasts = [];
  const data = new Proxy({}, {
    get: (_, name) => async (...args) => {
      asked.push([name, ...args]);
      if (answers[name]) return answers[name](...args);
      if (name === "repo") return structuredClone(repo);
      if (name === "branches") return [{ name: "main" }, { name: "dry" }];
      if (name === "setPublic") return { public: args[1] };
      if (name === "issues") return { open: 0, closed: 0, verified: true, items: [] };
      return null;
    },
  });
  const host = { web: false, readOnly: false, me: () => "ann", data, go: () => {}, redirect: () => {}, toast: (t) => toasts.push(t), fail: (e) => toasts.push(String(e)) };
  box.replaceChildren(render(to.settings("ann", "garden", section), host));
  await settle(60);
  return { asked: (name) => asked.filter((a) => a[0] === name), toasts };
}

const button = (label, within = document) => [...within.querySelectorAll("button")].find((b) => b.textContent.trim() === label && b.getClientRects().length);
const press = async (label, within) => { const b = button(label, within); if (!b) throw new Error(`no button "${label}"`); b.click(); await settle(); };
const setting = (title) => [...box.querySelectorAll(".setting")].find((s) => s.querySelector("h3")?.textContent === title);
const type = (title, value) => { const i = setting(title).querySelector("input, select"); i.value = value; i.dispatchEvent(new Event("input", { bubbles: true })); i.dispatchEvent(new Event("change", { bubbles: true })); };
const shows = (title) => setting(title).querySelector("input, select").value;
const must = (ok, what) => { if (!ok) throw new Error(what); };
const fails = () => { throw new Error("the box said no"); };

const TESTS = {
  async "making a repository public asks first"() {
    const p = await page("access");
    await press("Make public");
    must(p.asked("setPublic").length === 0, "made public without asking");
    const popup = document.querySelector(".c-popup");
    for (const what of ["ann/garden", "whole history", "releases", "packages", "large files", "build caches", "check results", "CI runs stay private", "hidden while it is public"]) must(popup?.textContent.includes(what), `the question does not say ${what}: ${popup?.textContent}`);
    await press("Cancel", popup);
    must(p.asked("setPublic").length === 0, "made public after Cancel");
    await press("Make public");
    await press("Make public", document.querySelector(".c-popup"));
    must(p.asked("setPublic").length === 1, "not made public after yes");
  },
  async "making it private needs no question and says what stays"() {
    const p = await page("access", { repo: { public: true } });
    await press("Make private");
    must(p.asked("setPublic").length === 1, "not made private");
    must(p.toasts.some((t) => t.includes("already fetched")), `no word on copies already fetched: ${p.toasts}`);
  },
  async "a default branch that was not saved is not shown as chosen"() {
    await page("general", { describe: fails });
    type("Default branch", "dry");
    await settle();
    must(shows("Default branch") === "main", `shows ${shows("Default branch")}`);
    must(setting("Default branch").textContent.includes("the box said no"), "no word why");
  },
  async "text that was not saved stays, marked as not saved"() {
    await page("general", { describe: fails });
    for (const [title, value] of [["Description", "Wet beds"], ["Topics", "water"]]) {
      type(title, value);
      await settle();
      must(shows(title) === value, `${title} lost what was typed`);
      must(setting(title).textContent.includes("Not saved"), `${title} is not marked`);
    }
  },
  async "rename is sent once while it runs"() {
    let done;
    const p = await page("general", { rename: () => new Promise((_, no) => { done = no; }) });
    type("Name", "orchard");
    await press("Rename");
    button("Rename")?.click();
    await settle();
    must(p.asked("rename").length === 1, `sent ${p.asked("rename").length} times`);
    done(new Error("the box said no"));
    await settle();
    must(!button("Rename").disabled, "Rename stays held after it failed");
  },
  async "the last of two quick changes wins"() {
    const open = [];
    let kept = null;
    const p = await page("general", { describe: (_, what) => new Promise((done) => open.push(() => { kept = what.description; done(); })) });
    type("Description", "first");
    await settle();
    type("Description", "second");
    await settle();
    // the box answers the newest request first, then whatever else came
    for (let i = 0; i < 4 && open.length; i++) { open.pop()(); await settle(); }
    must(kept === "second", `kept ${kept} of ${p.asked("describe").map((a) => a[2].description)}`);
    must(setting("Description").textContent.includes("Saved"), "not shown as saved");
  },
};

const lines = [];
let failed = false;
for (const [name, test] of Object.entries(TESTS)) {
  try { await test(); lines.push(`ok ${name}`); } catch (e) { failed = true; lines.push(`FAILED ${name}: ${e.message}`); }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "SETTINGS FAILED" : "SETTINGS OK"}\n${lines.join("\n")}`;
