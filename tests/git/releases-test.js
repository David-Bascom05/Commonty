// The page of a repository's releases: a draft made, given a file, published;
// the links that stay, a file taken out only when asked twice, and what is
// being written kept while another release changes. The app is made up; the
// verdict is the page's text
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";
import { fileAt, newestOf, stillThere } from "./screens/git/releases.js";

const bad = [], asked = [], copied = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`); };
const release = (tag, created, more = {}) => ({ tag, name: tag, notes: "", draft: false, prerelease: false, created, assets: [], ...more });
let kept = [release("v2-rc", 30, { prerelease: true }), release("v1", 10, { assets: [{ name: "a b.pdf", oid: "c".repeat(64), size: 1200 }] })];
const change = (tag, f) => { kept = kept.map((r) => (r.tag === tag ? f(r) : r)); return kept.find((r) => r.tag === tag); };
let closed = false, left = null;
const answers = {
  repo: async (o, r) => ({ name: r, defaultBranch: "main", public: true }),
  tags: async () => [{ name: "v2" }, { name: "v2-rc" }, { name: "v1" }],
  releases: async () => kept,
  newRelease: async (r, tag, name, notes, prerelease, draft) => {
    asked.push(`new ${tag} ${draft}`);
    if (!kept.some((x) => x.tag === tag)) kept = [release(tag, 40), ...kept];
    return change(tag, (x) => ({ ...x, name: name || tag, notes, prerelease, draft }));
  },
  addReleaseFiles: async (r, tag) => { asked.push(`add ${tag}`); if (left) return change(tag, (x) => ({ ...x, behind: left })); return closed ? null : change(tag, (x) => ({ ...x, assets: [...x.assets, { name: "tool.zip", oid: "d".repeat(64), size: 5 }] })); },
  removeReleaseFile: async (r, tag, name) => { asked.push(`remove ${tag} ${name}`); return change(tag, (x) => ({ ...x, assets: x.assets.filter((a) => a.name !== name) })); },
};
const host = {
  web: false, readOnly: false, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
Object.defineProperty(navigator, "clipboard", { value: { writeText: async (t) => { copied.push(t); } } });
const settle = () => new Promise((r) => { setTimeout(r, 80); });
const work = document.getElementById("work");
const card = (tag) => document.getElementById(tag);
const press = async (inside, name) => {
  const b = [...inside.querySelectorAll("button")].find((x) => (x.ariaLabel || x.textContent) === name);
  if (!b) throw new Error(`no "${name}" button`);
  b.click();
  await settle();
};
// the menu that is open
const items = () => [...document.querySelectorAll(".c-menu button")].filter((b) => b.checkVisibility());
const badges = (tag) => [...card(tag).querySelectorAll("c-badge")].map((b) => b.textContent).join();

try {
  is(newestOf(kept)?.tag, "v1", "the newest is no pre-release");
  is(fileAt("https://x/o/r", "pkg/1.0", "a b.pdf"), "https://x/o/r/releases/download/pkg/1.0/a%20b.pdf", "a file's address");
  work.append(render(to.releases("david", "garden"), host));
  await settle();
  is([badges("v2-rc"), badges("v1")].join(" "), "Pre-release Newest", "what each is");

  await press(work, "New release");
  const form = work.querySelector(".rel-form");
  is([...form.querySelectorAll("option")].map((o) => o.value).join(), "v2", "only tags with no release");
  [...form.querySelectorAll("c-field")].find((f) => f.label === "Notes").value = "It *works* <img src=x onerror='window.pwned=1'>";
  await press(form, "Save draft");
  is(badges("v2"), "Draft", "a draft");
  is(work.querySelectorAll(".rel-form").length, 0, "the form is closed");
  is([card("v2").querySelector(".notes em")?.textContent, card("v2").querySelectorAll(".notes img").length, window.pwned].join(), "works,0,", "notes run nothing");
  is(badges("v1"), "Newest", "a draft is not the newest");

  // what is being written in one stays while another gets a file
  await press(card("v1"), "Change v1");
  card("v1").querySelector("c-field").value = "First";
  await press(card("v2"), "Add files");
  is(card("v1").querySelector("c-field")?.value, "First", "what was being written");
  await press(card("v1"), "Cancel");
  is(card("v2").querySelectorAll(".asset").length, 1, "a file added");
  closed = true;
  await press(card("v2"), "Add files");
  is([card("v2").querySelectorAll(".asset").length, card("v2").querySelector("c-button").busy ?? false].join(), "1,false", "the dialog closed");
  await press(card("v2"), "More for tool.zip");
  is(items().map((b) => b.textContent.trim()).join(), "Delete", "a draft's file has no link");
  document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true }));
  await settle();
  is(items().length, 0, "the menu closed");

  await press(card("v2"), "Change v2");
  await press(card("v2"), "Publish");
  is([badges("v2"), badges("v1")].join(" "), "Newest ", "published, it is the newest");
  await press(card("v2"), "More for tool.zip");
  items().find((b) => b.textContent.includes("newest")).click();
  await settle();
  is(copied.join(), "https://git.commonty.org/david/garden/releases/latest/download/tool.zip", "the link to the newest");

  // a box that was away has a file still: said where it was, until it is gone
  is(work.querySelectorAll(".behind").length, 0, "nothing left on a box");
  left = ["tool.zip"];
  await press(card("v2"), "Add files");
  is(card("v2").querySelector(".behind")?.textContent, stillThere(["tool.zip"]), "left on a box");
  is(card("v1").querySelector(".behind"), null, "only at its release");
  is(stillThere(["a", "b", "c", "d"]).startsWith("a, b, c and 1 more are"), true, "several");
  left = [];
  await press(card("v2"), "Add files");
  is(card("v2").querySelector(".behind"), null, "gone from the boxes");

  await press(card("v1"), "More for a b.pdf");
  items().find((b) => b.textContent.includes("Delete")).click();
  await settle();
  is(asked.some((a) => a.startsWith("remove")), false, "asked first");
  await press(card("v1").querySelector(".asset"), "Delete");
  is(card("v1").querySelectorAll(".asset").length, 0, "the file is gone");
  is(asked.join(), "new v2 true,add v2,add v2,new v2 false,add v2,add v2,remove v1 a b.pdf", "what the app was asked");
} catch (e) { bad.push(String(e?.stack ?? e)); }
document.getElementById("out").textContent = bad.length ? `RELEASES FAILED\n${bad.join("\n")}` : "RELEASES OK";
