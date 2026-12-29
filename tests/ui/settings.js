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
  const asked = [], toasts = [], went = [];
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
  const host = { web: false, readOnly: false, me: () => "ann", data, go: (to) => went.push(to), back: () => went.push("back"), canBack: () => true, redirect: () => {}, toast: (t) => toasts.push(t), fail: (e) => toasts.push(String(e)) };
  box.replaceChildren(render(to.settings("ann", "garden", section), host));
  await settle(60);
  return { asked: (name) => asked.filter((a) => a[0] === name), toasts, went };
}

const rules = (sets) => page("rules", { rulesets: () => ({ sets: structuredClone(sets) }), rulesetSave: () => ({ sets }) });
// a field or a box of the rule being changed, by its words
const labelled = (words) => [...box.querySelectorAll("label")].find((l) => l.textContent.trim().startsWith(words) && l.getClientRects().length);
const type_ = (words, value) => { const i = labelled(words)?.querySelector("input, textarea"); if (!i) throw new Error(`no field "${words}"`); i.value = value; i.dispatchEvent(new Event("input", { bubbles: true })); i.dispatchEvent(new Event("change", { bubbles: true })); };
const tick = (words, on) => { const i = labelled(words)?.querySelector("input"); if (!i) throw new Error(`no box "${words}"`); if (i.checked !== on) i.click(); };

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
  async "deleting one of two with one name asks about both"() {
    const remove = (_, both) => { if (!both) throw new Error("an earlier repository of this name is still stored, made by a device you removed. It would be deleted too: nothing was deleted"); return {}; };
    const p = await page("danger", { remove });
    const all = () => [...document.querySelectorAll("button")].filter((b) => b.getClientRects().length);
    await press("Delete this repository").catch(() => press("Delete"));
    type_("Type ann/garden", "ann/garden");
    await settle();
    all().filter((b) => b.textContent.trim() === "Delete" && !b.disabled).at(-1).click();
    await settle();
    const popup = () => document.querySelector(".c-popup");
    must(popup()?.textContent.includes("earlier repository with the same name") && popup().textContent.includes("Nothing is deleted yet"), `asks: ${popup()?.textContent}`);
    await press("Cancel", popup());
    must(p.asked("remove").length === 1 && !p.went.length, "deleted after Cancel");
    all().filter((b) => b.textContent.trim() === "Delete" && !b.disabled).at(-1).click();
    await settle();
    await press("Delete both", popup());
    must(p.asked("remove").at(-1)[2] === true && p.went.length === 1, "not deleted after yes");
  },
  async "deleting says where it cannot be told what else is there"() {
    const p = await page("danger", { remove: (_, both) => { if (!both) throw new Error("it cannot be told whether an earlier repository of this name is still stored: some of its settings cannot be read now. It would be deleted too: nothing was deleted"); return {}; } });
    await press("Delete this repository").catch(() => press("Delete"));
    type_("Type ann/garden", "ann/garden");
    await settle();
    [...document.querySelectorAll("button")].filter((b) => b.getClientRects().length && b.textContent.trim() === "Delete" && !b.disabled).at(-1).click();
    await settle();
    const popup = document.querySelector(".c-popup");
    must(popup?.textContent.includes("cannot be told") && !popup.textContent.includes("both"), `asks: ${popup?.textContent}`);
    await press("Delete all of it", popup);
    must(p.asked("remove").at(-1)[2] === true && p.went.length === 1, "not deleted after yes");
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
  async "what cannot be read now is the owner's to leave, each kind named"() {
    const no = "stopped before anything was cleared: 1 of your boxes does not answer. Try again when every box answers, or go on without what is missing";
    const p = await page("access", { repo: { public: true }, setPublic: (repo, open, without) => { if (!without) throw new Error(no); } });
    await press("Make private");
    const popup = document.querySelector(".c-popup");
    for (const kind of ["gone for good", "pushes", "releases", "packages", "CI runs", "issues", "pull requests", "comments", "large files"]) {
      must(popup?.textContent.includes(kind), `${kind} not named: ${popup?.textContent}`);
    }
    await press("Cancel", popup);
    must(p.asked("setPublic").length === 1, "went on after Cancel");
    await press("Make private");
    await press("Make private without them", document.querySelector(".c-popup"));
    must(p.asked("setPublic").at(-1).at(-1) === true, `sent ${JSON.stringify(p.asked("setPublic"))}`);
  },
  async "a name and going public that wait are said, and taken back"() {
    let p = await page("general", { rename: () => ({ name: "garden", coming: { name: "orchard", public: false, said: null } }) });
    type("Name", "orchard");
    await press("Rename");
    must(p.toasts.length === 0 && p.went.length === 1, `said ${p.toasts}, went ${p.went.length} times`);
    p = await page("general", { repo: { coming: { name: "orchard", public: false, said: null } }, rename: () => ({ name: "garden" }) });
    must(setting("Name").textContent.includes("Becomes orchard once your other device has sent the rest."), setting("Name").textContent);
    await press("Rename");
    must(p.asked("rename").length === 1, "the name it has cannot be kept");
    p = await page("general", { repo: { coming: { name: "orchard", public: false, said: "It keeps its name." } } });
    must(setting("Name").textContent.includes("Not yet orchard: It keeps its name."), setting("Name").textContent);
    p = await page("access", { repo: { coming: { name: null, public: true, said: null } } });
    must(box.textContent.includes("Becomes public once") && !button("Make public"), box.textContent);
    await press("Keep it private");
    must(p.asked("setPublic")[0]?.[2] === false, "not taken back");
    must(p.toasts[0] === "Stays private", `said ${p.toasts}`);
  },
  async "going public that waited too long is asked again"() {
    const coming = { name: null, public: true, said: null, again: true, commits: 2 };
    let p = await page("access", { repo: { coming } });
    must(box.textContent.includes("still private. 2 commits were added since.") && button("Keep it private"), box.textContent);
    await press("Make public");
    must(p.asked("setPublic").length === 0, "made public without asking");
    const popup = document.querySelector(".c-popup");
    must(popup.textContent.includes("2 commits were added since. The whole history"), popup.textContent);
    await press("Make public", popup);
    must(p.asked("setPublic")[0]?.[2] === true, "not made public after yes");
    p = await page("access", { repo: { coming: { ...coming, commits: null } } });
    must(!box.textContent.includes("added since"), box.textContent);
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
  async "a rule this version does not know is shown and comes back byte for byte"() {
    const set = { name: "main", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH"], exclude: [], rules: [
      { type: "quorum", of: 3, who: ["core"] }, { type: "checks", names: ["test "], strict: true, elsewhere: false, later: 7 }, { type: "deletion", note: "kept" },
    ], bypass: [{ account: "cd".repeat(32), pullsOnly: true, until: 9 }], added: "kept" };
    const p = await rules([set]);
    await press("Edit");
    must(box.textContent.includes("A rule this version cannot change"), "the unknown rule is not shown");
    type_("Names that match", "release/*");
    await press("Save");
    const sent = JSON.stringify(p.asked("rulesetSave")[0]?.[2]);
    const want = JSON.stringify({ ...set, include: ["~DEFAULT_BRANCH", "release/*"] });
    must(sent === want, `sent ${sent}\nnot ${want}`);
  },
  async "what a set covers is chosen and shown in words"() {
    const p = await rules([{ name: "all", tags: true, enforcement: "active", include: ["~ALL"], exclude: [], rules: [], bypass: [] },
      { name: "main", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH", "release/*"], exclude: [], rules: [], bypass: [] }]);
    must(!box.textContent.includes("~"), `the list shows ${box.textContent}`);
    must(box.textContent.includes("All tags") && box.textContent.includes("The default branch, release/*"), box.textContent);
    await press("New rule");
    must(!box.textContent.includes("~"), "the editor asks for ~ words");
    type_("Name", "every");
    tick("The default branch", false);
    tick("All branches", true);
    await press("Make the rule");
    const sent = p.asked("rulesetSave")[0]?.[2];
    must(JSON.stringify(sent?.include) === '["~ALL"]', `covers ${JSON.stringify(sent?.include)}`);
  },
  async "nobody is asked for an account key"() {
    await rules([{ name: "main", tags: false, enforcement: "active", include: ["~ALL"], exclude: [], rules: [{ type: "folder", path: "core", approvals: 1, codeOwners: false, writers: [] }], bypass: [{ role: "owner", pullsOnly: false }] }]);
    await press("Edit");
    must(!/account|by key/i.test(box.textContent), "an account is asked for");
    must(![...box.querySelectorAll("option")].some((o) => o.value === "account"), "One account is offered");
  },
  async "a pattern is one choice of must or must not"() {
    const p = await rules([{ name: "main", tags: false, enforcement: "active", include: ["~ALL"], exclude: [], rules: [{ type: "message", op: "contains", negate: true, text: "wip" }], bypass: [] }]);
    await press("Edit");
    const chosen = [...box.querySelectorAll(".rule select")][0];
    must(chosen.selectedOptions[0].textContent === "Must not contain", `shows ${chosen.selectedOptions[0].textContent}`);
    must(!box.textContent.includes("Refuse what does"), "still a box to refuse");
    chosen.value = "not startsWith"; chosen.dispatchEvent(new Event("change", { bubbles: true }));
    await press("Save");
    await press("Save", document.querySelector(".c-popup"));
    const rule = p.asked("rulesetSave")[0]?.[2].rules[0];
    must(JSON.stringify(rule) === '{"type":"message","op":"startsWith","negate":true,"text":"wip"}', JSON.stringify(rule));
  },
  async "an empty number is not saved as nothing"() {
    for (const [rule, field] of [[{ type: "pullRequest", approvals: 1, dismissStale: false, codeOwners: false, lastPush: false, resolved: false, methods: [] }, "Approvals needed"], [{ type: "fileSize", most: 5000000 }, "Megabytes"]]) {
      const p = await rules([{ name: "main", tags: false, enforcement: "active", include: ["~ALL"], exclude: [], rules: [rule], bypass: [] }]);
      await press("Edit");
      type_(field, "");
      await press("Save");
      must(p.asked("rulesetSave").length === 0, `saved with no ${field}`);
      const said = box.querySelector(".rule-edit .said")?.textContent;
      must(said?.includes(field), `does not name ${field}: ${said}`);
    }
  },
  async "removing or loosening a rule asks first"() {
    const set = { name: "main", tags: false, enforcement: "active", include: ["~DEFAULT_BRANCH"], exclude: [], rules: [{ type: "deletion" }, { type: "nonFastForward" }], bypass: [] };
    const off = () => { const i = [...box.querySelectorAll(".rule-edit select")].find((s) => [...s.options].some((o) => o.value === "disabled")); i.value = "disabled"; i.dispatchEvent(new Event("change", { bubbles: true })); };
    const without = async () => { box.querySelector('[label="Remove: Refuse deleting"] button, [aria-label="Remove: Refuse deleting"]').click(); await settle(); };
    for (const [loosen, word] of [[without, "removed: Refuse deleting"], [off, "no longer enforced"],
      [() => tick("The default branch", false), "covers less"], [() => press("Add who may bypass"), "may bypass"]]) {
      const p = await rules([set]);
      await press("Edit");
      await loosen();
      await press("Save");
      const asked = document.querySelector(".c-popup");
      must(p.asked("rulesetSave").length === 0 && asked?.textContent.includes(word), `${word}: ${asked?.textContent ?? "saved without asking"}`);
      await press("Cancel", asked);
      must(p.asked("rulesetSave").length === 0, `${word}: saved after Cancel`);
      await press("Save");
      await press("Save", document.querySelector(".c-popup"));
      must(p.asked("rulesetSave").length === 1, `${word}: not saved after yes`);
    }
    // only adding refuses more: nothing to ask
    const p = await rules([set]);
    await press("Edit");
    type_("Names that match", "release/*");
    await press("Save");
    must(!document.querySelector(".c-popup") && p.asked("rulesetSave").length === 1, "asked about a stricter rule");
    // the whole set
    const d = await rules([set]);
    await press("Edit");
    await press("Delete");
    const asked = document.querySelector(".c-popup");
    must(d.asked("rulesetDelete").length === 0 && asked?.textContent.includes("allowed again"), "deleted without asking");
    await press("Cancel", asked);
    must(d.asked("rulesetDelete").length === 0, "deleted after Cancel");
    await press("Delete");
    await press("Delete", document.querySelector(".c-popup"));
    must(d.asked("rulesetDelete").length === 1, "not deleted after yes");
  },
  async "leaving an edited set asks first"() {
    const set = { name: "main", tags: false, enforcement: "active", include: ["~ALL"], exclude: [], rules: [], bypass: [] };
    for (const leave of [() => press("Cancel"), () => { [...box.querySelectorAll(".settings-side a")].find((a) => a.textContent === "General").click(); return settle(); }, () => press("Back")]) {
      const p = await rules([set]);
      await press("Edit");
      type_("Names that match", "release/*");
      await leave();
      const asked = document.querySelector(".c-popup");
      must(asked?.textContent.includes("not saved"), "left without asking");
      must(box.querySelector(".rule-edit") && p.went.length === 0, "gone while it asks");
      await press("Cancel", asked);
      must(box.querySelector(".rule-edit"), "gone though the person stayed");
      await leave();
      await press("Leave", document.querySelector(".c-popup"));
      must(!box.querySelector(".rule-edit") || p.went.length === 1, "did not leave on yes");
    }
    // nothing changed: nothing to ask
    await rules([set]);
    await press("Edit");
    await press("Cancel");
    must(!document.querySelector(".c-popup") && !box.querySelector(".rule-edit"), "asked though nothing changed");
  },
  async "a box to tick is drawn as one, not as a field"() {
    await page("actions", { secrets: () => [], environments: () => [], onFailure: () => ({ onFailure: "default" }) });
    const r = labelled("Each run waits for your approval").querySelector("input").getBoundingClientRect();
    must(r.width < 24 && r.height < 24, `${r.width} by ${r.height}`);
  },
  async "what is heard of a repository is saved as chosen, and a refusal puts it back"() {
    let level = "participating";
    const p = await page("notifications", { watch: (o, r, to) => { if (to === "ignore") fails(); level = to ?? level; return { level }; } });
    const pick = box.querySelector(".setting c-select");
    must(pick.value === "participating", `shows ${pick.value}`);
    const choose = async (v) => { const s = pick.querySelector("select"); s.value = v; s.dispatchEvent(new Event("change", { bubbles: true })); await settle(60); };
    await choose("all");
    must(p.asked("watch").at(-1).join() === "watch,ann,garden,all" && level === "all", "not saved");
    await choose("ignore");
    must(pick.value === "all", `shows ${pick.value} though it was refused`);
  },
};

const lines = [];
let failed = false;
for (const [name, test] of Object.entries(TESTS)) {
  try { await test(); lines.push(`ok ${name}`); } catch (e) { failed = true; lines.push(`FAILED ${name}: ${e.message}`); }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "SETTINGS FAILED" : "SETTINGS OK"}\n${lines.join("\n")}`;
