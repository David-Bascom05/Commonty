// The apps the crawl walks (crawl.js), each with made-up data
import { render, to, up, parse } from "./screens/git/git.js";
import { siteHost } from "./site/public.js";

const id = "a".repeat(40);
const who = { name: "ann" };
const commit = { id, summary: "Water dry beds", message: "Water dry beds", author: { ...who, time: 1 }, committer: { ...who, time: 1 } };
const repo = { owner: "ann", name: "garden", public: true, defaultBranch: "main", branches: 1, commits: 1, description: "Beds" };
const thread = (kind) => ({ number: 1, kind, title: "Dry beds", body: "Water them", state: "open", author: "ann", created: 1, labels: [], assignees: [], reviewers: [], comments: [], reactions: [], reviews: [], timeline: [], revisions: [], checks: [], head: "dry", base: "main", mine: true, canManage: true });
const ANSWERS = {
  mine: [repo], userRepos: [repo], recent: { hits: [{ ...repo, owner: "bo", name: "shed" }] }, repo,
  branches: [{ name: "main", commit }, { name: "dry", commit }], tags: [{ name: "v1", commit }],
  tree: { entries: [{ name: "src", path: "src", kind: "dir" }, { name: "README.md", path: "README.md", kind: "file" }] },
  blob: { text: "water", size: 5 }, readme: { text: "# Garden", path: "README.md" }, paths: ["README.md"], last: {},
  commits: { commits: [commit] }, commit: { commit, files: [{ path: "README.md", additions: 1, deletions: 0, hunks: [] }] },
  pullDiff: { rev: 1, head: id, from: id, files: [{ path: "README.md", additions: 1, deletions: 0, hunks: [] }, { path: "src/bed.rs", additions: 2, deletions: 1, hunks: [] }] },
  releases: [{ tag: "v1", name: "v1", created: 1, assets: [] }], packages: [], images: { images: [], commit: id }, runs: [{ run: "1", commit: id, job: "test", workflow: ".commonty/workflows/test.yml", conclusion: "success", started: 1, finished: 61, outputs: [] }], caches: [],
  about: { languages: [{ name: "rust", bytes: 900 }, { name: "nix", bytes: 100 }], contributors: [{ name: "ann", commits: 1 }] },
  activity: { days: [[20000, 1]], contributors: [{ name: "ann", commits: 1 }] }, accountActivity: { repos: [{ name: "garden", days: [[20000, 1]] }], elsewhere: 0 },
  actions: [], secrets: [], environments: [], environmentWaiting: [], jobTokens: [], workflows: { workflows: [] }, onFailure: {}, githubApi: {},
  notifications: { unread: 1, items: [{ owner: "ann", repo: "garden", number: 1, what: "commented", by: "bo", title: "Dry beds", time: 1, why: "yours" }] },
  blame: { runs: [] }, contributors: { total: 1, contributors: [{ name: "ann", commits: 1, last: 1 }] }, watch: { level: "all" }, keys: { address: "http://127.0.0.1:1/ann/", repos: ["garden"], keys: [] },
  searchRepos: { hits: [repo], total: 1 }, searchCode: { hits: [], total: 0 },
};
const data = new Proxy({}, {
  get: (_, name) => async (...args) => {
    if (name === "issues") return { open: 1, closed: 0, verified: true, items: [{ ...thread(args[2]), number: args[2] === "pull" ? 2 : 1 }] };
    if (name === "issue") return args[2] === 2 ? { ...thread("pull"), number: 2, revisions: [{ n: 1, head: id, base: id, time: 1, by: "ann" }] } : thread("issue");
    return structuredClone(ANSWERS[name] ?? null);
  },
});
const host = { web: false, readOnly: false, me: () => "ann", data, go: () => {}, redirect: () => {}, toast: () => {}, fail: () => {} };

const git = {
  name: "git",
  render: (href) => render(href, host),
  up,
  kind: (href) => { const p = parse(href); if (p.view === "settings" || p.view === "keys") return `${p.view} (${p.section})`; if (p.files) return p.file ? "a pull request's file" : "a pull request's files"; return p.view === "threads" || p.view === "thread" ? `${p.view} (${p.kind})` : p.view === "code" && p.path ? "folder" : p.view; },
  // the header's search box, on every screen, opens the search
  roots: [to.home(), to.search("water")],
  pages: [
    to.home(), to.search("water"), to.newRepo(), to.notifications(), to.keys(), to.account("notifications"), to.profile("ann"), to.repo("ann", "garden"),
    to.tree("ann", "garden", "", "src"), to.blob("ann", "garden", "", "README.md"), to.commits("ann", "garden"), to.commit("ann", "garden", id),
    to.branches("ann", "garden"), to.tags("ann", "garden"), to.activity("ann", "garden"), to.settings("ann", "garden"), to.settings("ann", "garden", "access"), to.settings("ann", "garden", "rules"), to.settings("ann", "garden", "actions"),
    to.settings("ann", "garden", "keys"), to.settings("ann", "garden", "notifications"), to.settings("ann", "garden", "danger"), to.actions("ann", "garden"), to.releases("ann", "garden"),
    to.packages("ann", "garden"), to.images("ann", "garden"), to.issues("ann", "garden"), to.pulls("ann", "garden"),
    to.issue("ann", "garden", 1), to.pull("ann", "garden", 2), to.pullFiles("ann", "garden", 2), to.pullFiles("ann", "garden", 2, "README.md"), to.newIssue("ann", "garden"), to.newPull("ann", "garden"),
  ],
  unreached: [],
  stuck: [],
};

// the same screens as they show for another member's repository, and on a
// phone, which reads and changes nothing
const theirs = {
  ...git, name: "git, another member's",
  render: (href) => render(href, { ...host, me: () => "bo" }),
  // a repository's settings and images are its owner's
  pages: git.pages.filter((h) => !["settings", "images"].includes(parse(h).view)),
};
const phone = {
  ...git, name: "git, reading only",
  render: (href) => render(href, { ...host, readOnly: true }),
  pages: git.pages.filter((h) => !["settings", "new", "newPull", "keys"].includes(parse(h).view)),
};

// git.commonty.org, where nobody is signed in
const APP_ONLY = ["new", "notifications", "keys", "settings", "activity", "images"];
const site = {
  ...git, name: "git.commonty.org",
  render: (href) => render(href, siteHost({ ...host, web: true, me: () => "" })),
  // its list of repositories is the search with no words
  up: (href) => (href === to.search("") ? null : ["search", "profile"].includes(parse(href).view) ? to.search("") : up(href)),
  pages: [...git.pages.filter((h) => !APP_ONLY.includes(parse(h).view) && !parse(h).files), to.contributors("ann", "garden"), to.blame("ann", "garden", "", "README.md")],
};

export const APPS = [git, theirs, phone, site];
