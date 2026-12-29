// A repository's front page over made-up answers (docs/design/git.md, Pages).
// The verdict is the page's text
import "./kit/late.js";
import { appData, render, to } from "./screens/git/git.js";

const settle = (ms = 30) => new Promise((done) => setTimeout(done, ms));
const box = document.getElementById("box");
const id = "a".repeat(40);
const who = { name: "ann", time: 1 };
const commit = { id, summary: "Water dry beds", message: "Water dry beds", author: who, committer: who };

async function page(answers = {}, href = to.repo("ann", "garden")) {
  const asked = [];
  const ANSWERS = {
    repo: { owner: "ann", name: "garden", public: false, defaultBranch: "main", commits: 1, branches: 1 }, branches: [{ name: "main", commit }], tags: [],
    tree: { entries: [{ name: "a.rs", path: "a.rs", kind: "file" }] }, commits: { commits: [commit] }, last: {}, readme: null, releases: [], runs: [],
    commit: { commit, files: [] }, about: null, ...answers,
  };
  const data = new Proxy({}, {
    get: (_, name) => async (...args) => {
      asked.push([name, ...args]);
      const a = name === "aboutNow" && !("aboutNow" in ANSWERS) ? ANSWERS.about : ANSWERS[name];
      return typeof a === "function" ? a(...args) : structuredClone(a ?? null);
    },
  });
  const host = { web: false, readOnly: false, me: () => "ann", data, go: () => {}, back: () => {}, redirect: () => {}, toast: (t) => asked.push(["toast", t]), fail: (e) => asked.push(["fail", e]) };
  box.replaceChildren(render(href, host));
  await settle(80);
  return { asked: (name) => asked.filter((a) => a[0] === name) };
}

const must = (ok, what) => { if (!ok) throw new Error(what); };
const run = (job, conclusion, started, more = {}) => ({ run: `${job}-${started}`, commit: id, workflow: ".commonty/workflows/test.yml", job, conclusion, started, finished: started + 1, outputs: [], ...more });
const live = (conclusion) => ({ commit: id, workflow: ".commonty/workflows/test.yml", job: "", conclusion, live: true });
const checks = () => box.querySelector("a[aria-label^='Checks']")?.ariaLabel.replace("Checks: ", "");

// what the calendar says with the mouse on the day so many days ago
const dayTip = (ago) => {
  const grid = box.querySelector("c-year .grid"), at = grid.getBoundingClientRect(), day = Math.floor(Date.now() / 86400000) - ago;
  const first = Math.floor(Date.now() / 86400000), saturday = first + 6 - ((first + 4) % 7), week = 52 - Math.floor((saturday - day) / 7);
  grid.dispatchEvent(new PointerEvent("pointermove", { bubbles: true, clientX: at.left + 7 + week * 13, clientY: at.top + 25 + ((day + 4) % 7) * 13 }));
  return grid.querySelector("i").dataset.tip;
};

const TESTS = {
  async "what a removed device signed and one home has is asked about, once"() {
    const mine = [{ owner: "ann", name: "garden", public: false, updated: 1 }];
    let asks = ["garden: branch beans", "garden: release v2"];
    const left = (keep) => { if (keep !== undefined) asks = []; return { asks }; };
    const p = await page({ mine, left, recent: { hits: [] } }, to.home());
    const card = box.querySelector(".left-behind");
    must(card?.textContent.includes("garden: branch beans") && card.textContent.includes("garden: release v2"), `not asked: ${box.textContent}`);
    [...card.querySelectorAll("c-button")].find((b) => b.textContent.trim() === "Keep").querySelector("button").click();
    await settle();
    must(p.asked("left").at(-1)[1] === true && !box.querySelector(".left-behind"), "not kept");
    await page({ mine, left, recent: { hits: [] } }, to.home());
    must(!box.querySelector(".left-behind"), "asked again");
  },
  async "an earlier repository whose name was given again is said to be there"() {
    const mine = () => [{ owner: "ann", name: "garden", public: false }];
    await page({ mine, left: () => ({ asks: [], earlier: ["garden"] }), recent: { hits: [] } }, to.home());
    const card = box.querySelector(".left-behind");
    must(card?.textContent.includes("still stored") && card.textContent.includes("garden") && !card.querySelector("button"), card?.textContent);
  },
  async "an earlier repository on a box that was away can be deleted too"() {
    const p = await page({ mine: [], left: () => ({ asks: [], earlier: ["garden"], deleted: ["garden"] }), removeEarlier: {}, recent: { hits: [] } }, to.home());
    const cards = [...box.querySelectorAll(".left-behind")];
    must(cards.length === 1 && cards[0].textContent.includes("a box that was away"), box.textContent);
    cards[0].querySelector("button").click();
    await settle();
    must(!p.asked("removeEarlier").length, "deleted without asking");
    [...document.querySelectorAll(".c-popup button")].find((b) => b.textContent.trim() === "Delete").click();
    await settle();
    must(p.asked("removeEarlier")[0][1] === "garden" && !p.asked("remove").length && !box.querySelector(".left-behind"), "not deleted after yes");
  },
  async "a job that failed and passed when run again says Passed"() {
    await page({ runs: [run("build", "success", 20), run("build", "failure", 10), run("lint", "success", 12)] });
    must(checks() === "Passed", `says ${checks()}`);
  },
  async "a newest attempt that failed says Failed"() {
    await page({ runs: [run("build", "failure", 20), run("build", "success", 10)] });
    must(checks() === "Failed", `says ${checks()}`);
  },
  async "a run going again says Running, and a job not started Waiting"() {
    await page({ runs: [live("running"), run("build", "failure", 10)] });
    must(checks() === "Running", `says ${checks()}`);
    await page({ runs: [run("build", "success", 10), run("release", "waiting", 11)] });
    must(checks() === "Waiting", `says ${checks()}`);
    await page({ runs: [live("failed, 1 still running")] });
    must(checks() === "Failed", `says ${checks()}`);
  },
  async "a commit's runs show the newest attempt, the earlier ones behind it"() {
    await page({ runs: [run("build", "success", 20), run("build", "failure", 10), run("lint", "success", 12)] }, to.commit("ann", "garden", id));
    const card = box.querySelector(".commit-runs");
    const shown = [...card.querySelectorAll(".rrow")].filter((r) => !r.closest("details")).map((r) => r.textContent);
    must(shown.length === 2 && !shown.join(" ").includes("Failed"), `shows ${shown.join(" | ")}`);
    const behind = card.querySelector("details");
    must(behind && !behind.open && behind.querySelector("summary").textContent === "1 earlier attempt", `behind: ${behind?.textContent}`);
    must(behind.querySelector(".rrow").textContent.includes("Failed"), behind.textContent);
  },
  async "a count that stopped short says so"() {
    await page({ about: { languages: [{ name: "rust", bytes: 10 }], contributors: [{ name: "Ann", commits: 200000 }], commits: 200000, cut: true, counting: false } });
    const side = box.querySelector(".about-side").textContent;
    must(side.includes("in the last 200,000 commits"), side);
  },
  async "a count still going is asked for again until done"() {
    let n = 0;
    const answer = (name, counting) => ({ languages: [], contributors: [{ name, commits: 1 }], commits: 1, cut: false, counting });
    const p = await page({ about: answer("Old", true), aboutNow: () => (++n < 2 ? answer("Old", true) : answer("Ann", false)) });
    must(box.querySelector(".about-side").textContent.includes("Old"), "the kept count does not show at once");
    await settle(3500);
    must(box.querySelector(".about-side").textContent.includes("Ann"), "the new count never shows");
    const before = p.asked("aboutNow").length;
    await settle(2500);
    must(p.asked("aboutNow").length === before, "still asking after it is done");
  },
  async "a repository's Activity counts its year, its talk and its people"() {
    const day = Math.floor(Date.now() / 86400000);
    const thread = (created) => ({ number: 1, title: "x", created, labels: [] });
    const now = Date.now() / 1000;
    const p = await page({ activity: { days: [[day - 400, 50], [day - 100, 3], [day - 2, 2], [day, 1]], contributors: [{ name: "ann", commits: 56 }] },
      issues: (o, r, kind, state) => ({ open: 1, closed: 1, items: [thread(state === "open" ? now : now - 500 * 86400)] }) }, to.activity("ann", "garden"));
    const said = box.querySelector(".year-top").textContent;
    must(said === "6 commits in the last year3 in the last 30 days", said);
    const squares = (which) => [...box.querySelectorAll(`c-year .grid .days${which}`)].reduce((n, d) => n + getComputedStyle(d).clipPath.split("M").length - 1, 0);
    must(squares("") > 364 && squares("") <= 371, `${squares("")} days`);
    must(dayTip(0).startsWith("1 commit, ") && dayTip(2).startsWith("2 commits, ") && dayTip(1).startsWith("No commits, "), dayTip(2));
    must(box.querySelectorAll("c-year .grid i").length === 1, "more than the day under the mouse has an element");
    box.querySelector("c-year .grid").dispatchEvent(new PointerEvent("pointerleave"));
    must(!box.querySelector("c-year .grid i"), "a day stays when the mouse has gone");
    for (const b of box.querySelectorAll("c-year .grid b")) {
      const text = document.createRange();
      text.selectNodeContents(b);
      must(text.getBoundingClientRect().right <= b.getBoundingClientRect().right, `${b.textContent} is wider than its place`);
    }
    must(squares(":not(.l0)") === 3, "the days with commits do not stand out");
    must(box.querySelector(".rows-of").textContent.includes("1 opened in the last year · 1 open · 1 closed"), box.querySelector(".rows-of").textContent);
    must(box.textContent.includes("56 commits"), "no contributors");
    must(p.asked("activity").length === 1, "asked again though it is counted");
  },
  async "one's own profile adds up every repository, and nobody else's shows it"() {
    const day = Math.floor(Date.now() / 86400000);
    const all = { repos: [{ name: "garden", days: [[day, 2]] }, { name: "shed", days: [[day, 3], [day - 9, 1]] }], elsewhere: 1 };
    await page({ userRepos: [], accountActivity: all }, to.profile("ann"));
    const card = box.querySelector(".year-card");
    must(card.querySelector("b").textContent === "6 commits in the last year", card.textContent);
    must(dayTip(0).startsWith("5 commits"), "a day is not the sum");
    must([...card.querySelectorAll("a")].map((a) => a.getAttribute("href")).join() === "/ann/shed/activity,/ann/garden/activity", "not the most first");
    must(card.textContent.includes("1 repository not on this device yet is not counted"), card.textContent);
    const p = await page({ userRepos: [], accountActivity: (o) => (o === "ann" ? all : { repos: [], elsewhere: 0 }) }, to.profile("bo"));
    must(box.querySelector(".year-card")?.hidden && p.asked("accountActivity").every((a) => a[1] === "bo"), "shown on another member's profile");
  },
  async "a pull request to someone else's repository starts from one's fork"() {
    const theirs = { owner: "bo", name: "shed", public: true, defaultBranch: "main", commits: 1, branches: 1 };
    await page({ repo: theirs, mine: [{ owner: "ann", name: "garden" }, { owner: "ann", name: "my-shed", forkOf: "bo/shed" }] }, to.newPull("bo", "shed"));
    const links = [...box.querySelectorAll("main a")].map((a) => a.getAttribute("href"));
    must(links.join() === `${to.pulls("bo", "shed")},${to.newPull("ann", "my-shed")}`, links.join());
    await page({ repo: theirs, mine: [] }, to.newPull("bo", "shed"));
    must([...box.querySelectorAll("main button")].some((b) => b.textContent === "Fork"), "no fork, and no way to make one");
  },
  async "a commit leads to what it names by number, and to nothing else"() {
    const c = { ...commit, summary: "Dry beds (#2)", message: "Dry beds (#2)\n\nSee #14, a#3, x/#5 and #0 <i>#6b</i>" };
    await page({ commit: { commit: c, files: [] } }, to.commit("ann", "garden", id));
    const links = [...box.querySelectorAll(".commit-card h1 a, .commit-card pre a")].map((a) => a.getAttribute("href"));
    must(links.join() === `${to.issue("ann", "garden", 2)},${to.issue("ann", "garden", 14)}`, links.join());
    must(box.querySelector(".commit-card pre").textContent === "See #14, a#3, x/#5 and #0 <i>#6b</i>", box.querySelector(".commit-card pre").textContent);
  },
  async "a star is given, taken back, and put back when it was refused"() {
    let refuse = false;
    let alone = false;
    const star = (o, r, on) => { if (refuse) throw "locked"; if (alone) return { starred: on, stars: 1, whole: false }; return { starred: on ?? false, stars: on ? 3 : 2 }; };
    const p = await page({ star });
    const button = box.querySelector("button.star");
    const says = () => `${button.textContent} ${button.ariaPressed}`;
    must(says() === "Star2 false", says());
    button.click(); await settle();
    must(says() === "Starred3 true" && p.asked("star").at(-1).join() === "star,ann,garden,true", says());
    button.click(); await settle();
    must(says() === "Star2 false", says());
    // the others' could not be read this time: the count shown stays
    alone = true;
    button.click(); await settle();
    must(says() === "Starred3 true", says());
    alone = false;
    button.click(); await settle();
    refuse = true;
    button.click(); await settle();
    must(says() === "Star2 false" && p.asked("fail").length === 1 && !button.disabled, says());
  },
  async "one's own page lists what they starred, and hides the list"() {
    const stars = (set) => ({ shown: set?.show ?? true, tell: false, left: set ? 1 : 0, repos: [{ owner: "bo", name: "shed" }] });
    const p = await page({ stars, userStars: [], userRepos: [], accountActivity: { repos: [], elsewhere: 0 } }, to.profile("ann"));
    must(box.querySelector(".starred .repo-row a")?.getAttribute("href") === to.repo("bo", "shed"), "the list");
    box.querySelector(".starred c-check input").click(); await settle();
    must(p.asked("stars").at(-1)[1].show === false && p.asked("toast").at(-1)[1] === "Hidden from your page soon", JSON.stringify(p.asked("toast")));
  },
  async "another member's year is their public repositories', the newest 20, and says what is left out"() {
    const now = Math.floor(Date.now() / 86400000), asked = [];
    let open = 0, most = 0;
    const list = Array.from({ length: 23 }, (_, i) => ({ owner: "bo", name: `r${i}`, public: true, updated: i }));
    const data = appData(async (a) => {
      asked.push(a.do === "public" ? a.path : a.do);
      if (a.path === "users/bo/repos") return list;
      if (!a.path?.endsWith("/contributors")) return [];
      most = Math.max(most, ++open); await settle(5); open--;
      if (a.path.includes("/r22/")) throw "no answer";
      return { contributors: [], ...(a.path.includes("/r21/") ? {} : { days: [[now, 2]] }) }; // r21: a box of an older version
    }, () => "ann", () => {});
    const host = { web: false, readOnly: false, me: () => "ann", data, go() {}, back() {}, redirect() {}, toast() {}, fail() {} };
    box.replaceChildren(render(to.profile("bo"), host)); await settle(300);
    const card = box.querySelector(".year-card");
    must(!card.hidden && card.textContent.includes("36 commits in the last year") && card.textContent.includes("5 repositories are not counted."), card.textContent);
    must(card.querySelector("a.about-line").getAttribute("href").startsWith("/bo/"), "leads elsewhere");
    must(most <= 4 && asked.filter((p) => p.endsWith("/contributors")).length === 20, `asked ${asked.length}, ${most} at once`);
    must(!asked.includes("activity") && !asked.some((p) => p.includes("/r0/")), `asked ${asked}`);
  },
  async "a page that did not load still leads away"() {
    const garden = { owner: "ann", name: "garden", public: true, defaultBranch: "main", commits: 1, branches: 1 };
    const row = () => [...box.querySelectorAll(".git-row a")].map((a) => a.getAttribute("href"));
    // a commit that is not there: the repository's name and tabs stay
    await page({ repo: garden, commit: () => { throw "no such commit"; } }, to.commit("ann", "garden", id));
    must(box.querySelector("main .notfound b").textContent === "Not found", "does not say so");
    must(row().includes(to.home()) && box.querySelector(`c-repohead a[href="${to.commits("ann", "garden")}"]`), "no way to the commits");
    // a repository that is not there: the row stays
    await page({ repo: () => { throw "no such repository"; } }, to.repo("ann", "nothing"));
    must(box.querySelector(".notfound") && row().includes(to.home()) && !box.querySelector("c-repohead"), "no way home");
    // an address that is none
    await page({}, "/ann/garden/nothing");
    must(box.querySelector(".notfound") && row().includes(to.home()), "no way home from an address that is none");
  },
  async "a folder is shown before who changed it last is known"() {
    let tell;
    await page({ commits: () => new Promise((done) => { tell = done; }) });
    const card = () => box.querySelector(".tree-card").textContent;
    must(card().includes("a.rs") && card().includes("Loading…"), card());
    tell({ commits: [commit] });
    await settle();
    must(card().includes("Water dry beds") && !card().includes("Loading…"), card());
    await page({ commits: () => Promise.reject(new Error("not here")) });
    must(card().includes("a.rs") && !card().includes("Loading…"), card());
  },
  async "Go to file finds what has come, and more as it comes"() {
    const some = (more, ...paths) => Object.assign(paths, more ? { more: true } : {});
    let now = some(true, "docs/water.md");
    const p = await page({ paths: () => now });
    const pop = box.querySelector(".files-pop"), input = pop.parentElement.querySelector("input");
    const find = (q) => { input.value = q; input.dispatchEvent(new Event("input", { bubbles: true })); return settle(); };
    await find("water");
    must(pop.textContent === "docs/water.mdMore files are loading…", pop.textContent);
    await find("seeds");
    must(pop.textContent === "More files are loading…", pop.textContent);
    now = some(false, "docs/water.md", "src/seeds.rs");
    await settle(1100);
    must(pop.textContent === "src/seeds.rs", pop.textContent);
    await find("stones");
    must(pop.textContent === "No file matches", pop.textContent);
    await settle(1100);
    must(p.asked("paths").length === 2, `asked ${p.asked("paths").length} times`);
  },
  async "one's own files are downloaded as the branch shown, and only one's own"() {
    const garden = { owner: "ann", name: "garden", public: true, defaultBranch: "main", commits: 1, branches: 1 };
    const button = (kind) => [...box.querySelectorAll(".clone-pop c-button button")].find((b) => b.textContent.trim() === `Download ${kind}`);
    const p = await page({ repo: garden, archive: { path: "/home/ann/Downloads/garden-dry.zip" } }, to.tree("ann", "garden", "dry", ""));
    button("zip").click();
    await settle();
    must(JSON.stringify(p.asked("archive")) === JSON.stringify([["archive", "garden", "dry", "zip"]]), JSON.stringify(p.asked("archive")));
    must(button("tar.gz") && !button("zip").disabled, "not two kinds, or not again");
    await page({ repo: { ...garden, commits: 0 } });
    must(!button("zip"), "nothing to download is offered");
    await page({ repo: { ...garden, owner: "bob" } }, to.repo("bob", "garden"));
    must(!button("zip"), "another member's is offered here");
  },
};

const lines = [];
let failed = false;
for (const [name, test] of Object.entries(TESTS)) {
  try { await test(); lines.push(`ok ${name}`); } catch (e) { failed = true; lines.push(`FAILED ${name}: ${e.message}`); }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "FRONT FAILED" : "FRONT OK"}\n${lines.join("\n")}`;
