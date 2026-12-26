// A repository's Site tab as its owner has it in the app: only with a domain,
// made of the kit's parts, and each press asks for what it says. The app is
// made up; the verdict is the page's text
import { failure } from "./kit/failure.js";
import "./kit/late.js";
import { render, to } from "./screens/git/git.js";
import { nameIn } from "./screens/git/domains.js";

const bad = [], asked = [];
const is = (got, want, what) => { if (got !== want) bad.push(`${what}: ${JSON.stringify(got)}, not ${JSON.stringify(want)}`); };
const deployment = (id, summary, more) => ({ id, summary, commit: id.repeat(40), built: 1, files: 1, bytes: 900, live: false, ...more });
const base = { domain: "sites.example", name: "garden", branch: "main", plan: { framework: "Vite", install: "npm ci", build: "npm run build", output: "dist" } };
const site = { label: "garden--david", branch: "main", held: false, wrong: null, openPreviews: false, mineOnly: false,
  deployments: [deployment("b", "Second", { live: true }), deployment("a", "First"), deployment("c", "Beans", { pull: 2 })] };
let now = { ...base, site: null }, names = { open: false, domains: [] };
const answers = {
  repo: async (o, r) => ({ name: r, defaultBranch: "main", public: true }),
  site: async () => { if (now.id) throw now; return now; },
  siteDomains: async (r, wish) => {
    if (wish.add || wish.remove) asked.push(`domains ${Object.keys(wish)} ${Object.values(wish)}`);
    if (names.id) throw names;
    return names;
  },
  openDeployment: async (r, id) => { asked.push(`open ${id}`); },
  visitSite: async (r, pull) => { asked.push(`visit ${pull ?? ""}`); },
  changeSite: async (r, what) => {
    asked.push(Object.values(what).join(" "));
    if (what.name === "Gar den") throw failure("use lower-case letters");
    return (now = { ...base, site: what.to === "remove" ? null : site });
  },
};
const host = {
  web: false, readOnly: false, sites: true, me: () => "david", go() {}, toast() {}, fail: (e) => bad.push(`failed: ${e}`),
  data: new Proxy(answers, { get: (a, k) => a[k] ?? (async () => []) }),
};
const settle = () => new Promise((r) => { setTimeout(r, 60); });
const work = document.getElementById("work"), $ = (q) => work.querySelector(q);
async function page(href) {
  work.replaceChildren(render(href, host));
  await import("./kit/late.js"); // after the screen is drawn, as app.js does
  await settle();
}
const press = async (all, words) => {
  const b = [...document.querySelectorAll(all)].find((x) => (x.textContent.trim() || x.ariaLabel) === words);
  if (!b) throw new Error(`no "${words}" in ${all}`);
  b.click();
  await settle();
};
const tabs = () => [...work.querySelectorAll("c-repohead .tabs a")].map((t) => t.textContent.trim());

try {
  host.sites = false;
  await page(to.issues("david", "garden"));
  is(tabs().includes("Site"), false, "a Site tab without a domain");
  host.sites = true;
  await page(to.issues("david", "garden"));
  is(tabs().includes("Site"), true, "a Site tab with one");

  await page(to.site("david", "garden"));
  const fields = [...work.querySelectorAll(".site-form c-field")];
  is(fields.map((f) => `${f.label}=${f.value}`).join(), "Name=garden,Install=npm ci,Build=npm run build,Folder with the built files=dist", "the form");
  const name = fields[0];
  name.value = "Gar den";
  name.input.dispatchEvent(new Event("input", { bubbles: true }));
  is($(".site-form .note.mono").textContent, "Gar den--david.sites.example", "the address follows the name");
  await press(".site-form button", "Make the site");
  is($(".site-form c-notice span:not(.icon)")?.textContent, "use lower-case letters", "a refusal");
  is(Boolean($(".site-form c-notice .c-copy")), true, "a refusal has Copy details");
  is(name.value, "Gar den", "what was typed stays");
  name.value = "garden";
  await press(".site-form button", "Make the site");

  is([...work.querySelectorAll(".site-row b")].map((b) => b.textContent).join(), "Second,First,Beans", "the deployments and the preview");
  is([...work.querySelectorAll(".site-row")].map((r) => r.querySelectorAll("c-button").length).join(), "1,2,1", "each can be opened, and only what is not live gone back to");
  await press(".site-row:first-child button", "Open");
  await press(".site-row button", "Go back to this");
  await press(".c-popup-foot button", "Go back");
  await press(".site-row button", "Delete the deployment First");
  await press(".c-popup-foot button", "Delete");
  await press("c-toggle button", "My hardware only");
  await press(".danger-zone button", "Take down");
  await press(".c-popup-foot button", "Take down");
  is(Boolean($(".site-form")), true, "it can be set up again");
  is(asked.join("; "), "setUp Gar den npm ci npm run build dist; setUp garden npm ci npm run build dist; open b; live a true; forget a; mineOnly true; remove", "what was asked for");

  now = { ...base, site: { ...site, deployments: [], building: { commit: "e".repeat(40), summary: "First page", waits: true } } };
  await page(to.site("david", "garden"));
  is($(".site-building .head").textContent, "First pageQueued", "a build that waits for a box");
  is(Boolean($(".site-address c-button")), false, "nothing to visit before it is live");
  is([...work.querySelectorAll("c-empty")].some((e) => e.textContent === "No deployments yet"), false, "a build is no empty list");
  now.site.building.waits = false;
  now.site.deployments = site.deployments;
  await page(to.site("david", "garden"));
  is($(".site-building .head").textContent, "First pageBuilding", "a build going on");
  is($(".site-address .note").textContent.startsWith("Shows “Second”"), true, "what is live stays");
  await press(".site-address button", "Visit");
  is(asked.at(-1), "visit ", "the live site opens");
  is(Boolean($(".site-address button[aria-label='Copy the address']")), true, "and its address can be copied");
  now = { ...base, site: { ...site, unbuilt: { summary: "Third", why: "actions: no answer" } } };
  await page(to.site("david", "garden"));
  is($(".site-unbuilt").textContent.includes("“Third” waits") && $(".site-unbuilt .mono").textContent === "actions: no answer", true, "a build that could not start, and why");
  now = { ...base, site: { ...site, mineOnly: true } };
  await page(to.site("david", "garden"));
  is(Boolean($(".site-address c-button")), false, "no public address to visit on My hardware only");

  now = { ...base, site: { ...site, suspended: true } };
  await page(to.site("david", "garden"));
  is($("c-notice")?.textContent.includes("suspended this site"), true, "the owner is told of a suspension");
  is(work.querySelectorAll(".site-row").length, 3, "and still has the deployments");

  now = { ...base, site: { ...site, out: 1 } };
  await page(to.site("david", "garden"));
  is($("c-notice")?.textContent.includes("A box was taken out"), true, "the owner is told of a box taken out");
  await press("c-notice button", "Let back in");
  await press(".c-popup-foot button", "Let back in");
  is(asked.at(-1), "letBack", "and can let it back");

  answers.runLog = async (r, run) => { asked.push(`log ${run}`); return { text: "\x1b[32mline one\x1b[0m\nline two\n", cut: run === "f1" }; };
  now = { ...base, site: { ...site, deployments: [deployment("b", "Second", { live: true, run: "r2" }), deployment("a", "First")], failed: { run: "f1", commit: "f".repeat(40), at: 1, summary: "Broken", passed: false } } };
  await page(to.site("david", "garden"));
  is($(".site-failed h2")?.textContent, "The last build failed", "a failed build is told");
  is([...work.querySelectorAll(".site-row")].map((r) => r.querySelectorAll(".outs button").length).join(), "1,0", "a log only where one is kept");
  await press(".site-row button", "Build log");
  is($(".site-row pre")?.textContent, "line one\nline two", "the log, without its colours");
  await press(".site-row button", "Build log");
  is($(".site-row .run-log").hidden, true, "and hidden again");
  await press(".site-failed button", "Build log");
  is($(".site-failed pre")?.textContent.startsWith("The start is left out"), true, "a long log says it is cut");
  is(asked.slice(-2).join(), "log r2,log f1", "each log read once");
  now.site.failed.passed = true;
  await page(to.site("david", "garden"));
  is($(".site-failed h2")?.textContent, "The last build was not deployed", "a build that passed and was refused");

  now = { ...base, site: { ...site, secrets: [{ name: "FEED_KEY", production: true, preview: false }] } };
  await page(to.site("david", "garden"));
  const secrets = $(".site-secrets");
  is(secrets.querySelector(".rrow").textContent.includes("FEED_KEYLive only"), true, "a secret says what it is for");
  const [name2, value] = secrets.querySelectorAll("c-field");
  name2.value = "MAP_KEY";
  value.value = "a-long-value";
  secrets.querySelectorAll("c-check input")[1].click();
  await press(".site-secrets button", "Save secret");
  is(asked.at(-1), "setSecret MAP_KEY a-long-value true true", "a secret is saved for both");
  is(document.body.innerHTML.includes("a-long-value") || [...work.querySelectorAll("textarea")].some((t) => t.value), false, "and its value is nowhere after");
  now = { ...base, site: { ...site, secrets: [{ name: "FEED_KEY", production: true, preview: false }] } };
  await page(to.site("david", "garden"));
  await press(".site-secrets button", "Delete");
  await press(".c-popup-foot button", "Delete");
  is(asked.at(-1), "dropSecret FEED_KEY", "a secret is deleted");

  now = { ...base, site: { ...site, again: "day" } };
  await page(to.site("david", "garden"));
  const often = $(".site-again c-select");
  is(often.value, "day", "how often it is built again");
  often.value = "hour";
  often.dispatchEvent(new Event("change"));
  await settle();
  is(asked.at(-1), "again hour", "it is built more often");
  now = { ...base, site: { ...site, again: "own" } };
  await page(to.site("david", "garden"));
  is(`${$(".site-again c-select").value} ${$(".site-again c-select").disabled}`, "own true", "a schedule the member wrote is left to them");

  now = { ...base, site };
  await page(to.site("david", "garden"));
  is($(".site-domains").hidden, true, "nothing of domains before they are open");
  const proof = { name: "_commonty.example.com", value: "commonty=ab", seen: false, missing: 0 };
  const at = (name, record, more) => ({ name, record, value: "domains.sites.example", seen: false, works: false, why: "", ...more });
  const domain = { domain: "example.com", site: "garden--david", looked: 1, proof, hosts: [at("example.com", "ALIAS"), at("www.example.com", "CNAME")], holds: false, taken: false, full: false };
  const shows = async (more, room = true) => {
    names = { open: true, room, domains: more ? [{ ...domain, ...more }] : [] };
    await page(to.site("david", "garden"));
    return $(".site-domain .head c-badge")?.textContent;
  };
  await shows(null);
  const typed = $(".site-domains c-field");
  typed.value = "https://WWW.Example.com/shop?a=1";
  names = { ...names, domains: [domain] };
  await press(".site-domains button", "Add domain");
  is(asked.at(-1), "domains add www.example.com", "the name in a typed address is added");
  is(typed.value, "", "and the field is free again");
  is([" example.com ", "http://example.com:80/a", "b\u00fccher.example", "a b"].map(nameIn).join(), "example.com,example.com,xn--bcher-kva.example,a b", "names in what is typed");
  is([...work.querySelectorAll(".site-record")].map((r) => [r.querySelector("b"), ...r.querySelectorAll("code"), r.querySelector("c-badge")].map((x) => x.textContent).join(" ")).join("; "),
    "TXT _commonty.example.com commonty=ab Not seen yet; ALIAS example.com domains.sites.example Not seen yet; CNAME www.example.com domains.sites.example Not seen yet", "every record to make");
  is($(".site-domain .head c-badge").textContent, "Waiting for DNS", "a new domain");
  await press(".site-domain button", "Check now");
  is(asked.at(-1), "domains add example.com", "looked at now");
  const [held, came] = [{ ...proof, seen: true }, [at("example.com", "ALIAS", { seen: true }), domain.hosts[1]]];
  is(await shows({ proof: held, hosts: came }), "Getting a certificate", "the records seen");
  is(await shows({ proof: held, full: true, hosts: came }), "Waits for a place", "no place for one more");
  is(await shows({ taken: true, proof: held }), "Another member's", "one that shows another member's");
  const up = [at("example.com", "ALIAS", { seen: true, works: true }), at("www.example.com", "CNAME", { seen: true, works: true })];
  is(await shows({ proof: held, hosts: up }, false), "Works", "one that works");
  is([...work.querySelectorAll(".site-domain c-button")].map((b) => b.label).join(), "DNS records,Remove", "has nothing to check");
  is($(".site-records").hidden, true, "its records are put away");
  await press(".site-domain button", "DNS records");
  is($(".site-records").hidden, false, "and there when asked for");
  is($(".site-domains form").hidden, true, "no form without room for one more");
  is(await shows({ proof: { ...proof, missing: 5 }, hosts: up }), "Record gone", "a record that went");
  is(await shows({ proof: { ...proof, missing: 5 } }), "Off", "and what comes of it");
  names = failure("the control service did not answer");
  await press(".site-domain button", "Check now");
  is($(".site-domains c-notice span:not(.icon)")?.textContent, "the control service did not answer", "no answer is said");
  is(Boolean($(".site-domain")) && $(".site-domain c-button").disabled, false, "and what was known stays");
  names = { open: true, room: true, domains: [] };
  await press(".site-domain button", "Remove");
  await press(".c-popup-foot button", "Remove");
  is(`${asked.at(-1)} ${work.querySelectorAll(".site-domain").length}`, "domains remove example.com 0", "a domain is removed");
  now = { ...base, site: { ...site, mineOnly: true } };
  await shows(null);
  is($(".site-domains").hidden, true, "no domain for My hardware only");

  const sha = (c) => c.repeat(40);
  const pull = { number: 2, kind: "pull", title: "Beans", body: "", author: "david", state: "open", created: 1, labels: [], base: "main", head: "beans", revisions: [{ n: 1, head: sha("c"), by: "david", time: 1 }] };
  const side = async (its, more = {}, who = "david") => {
    answers.issue = async () => ({ ...pull, ...its });
    now = { ...base, site: { ...site, ...more } };
    await page(to.pull(who, "garden", 2));
    const box = $(".site-preview");
    return !box || box.hidden ? "none" : box.textContent;
  };
  is((await side({})).includes("Only you can open it."), true, "a pull request shows its preview");
  await press(".site-preview button", "Open");
  is(asked.at(-1), "open c", "and opens it");
  is((await side({}, { openPreviews: true })).includes("pr-2--garden--david.sites.example"), true, "with its address once previews are open");
  await press(".site-preview button", "Visit");
  is(asked.at(-1), "visit 2", "where anyone may look");
  const newer = { revisions: [...pull.revisions, { n: 2, head: sha("d"), by: "david", time: 2 }] };
  is((await side(newer)).includes("Of an earlier revision"), true, "an older revision's is said to be one");
  is((await side(newer, { refused: { [sha("d")]: "r9" } })).includes("could not be deployed"), true, "a build that was refused");
  await press(".site-preview button", "Build log");
  is(asked.at(-1), "log r9", "with its log");
  is((await side({ state: "merged" })).includes("ended with the pull request"), true, "none after it");
  is(work.querySelectorAll(".site-preview c-button").length, 0, "and nothing to open");
  is((await side({ headRepo: "ann/garden", number: 3 })).includes("from a fork"), true, "none for a fork");
  is((await side({ number: 4 })).includes("once the site's build has passed"), true, "one not built yet");
  is(await side({}, {}, "ann"), "none", "nothing on another member's");
  now = { ...base, site: null };
  await page(to.pull("david", "garden", 2));
  is($(".site-preview").hidden, true, "nothing without a site");

  now = failure("no box answered");
  await page(to.site("david", "garden"));
  is($("c-empty .said")?.firstChild.textContent, "no box answered", "a site that cannot be read");
} catch (e) { bad.push(String(e.stack ?? e)); }

document.getElementById("out").textContent = bad.length ? `SITES FAILED\n${bad.join("\n")}` : "SITES OK";
