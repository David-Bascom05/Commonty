// Projects in a real window (tests/window/look.mjs): each kind of page.
//   node states/projects.mjs <app/web> <chromium> [folder for pictures]
import { look } from "../look.mjs";

const APP = `(() => {
  const now = Math.floor(Date.now() / 1000), full = () => window.__mode === "full", some = (l) => (full() ? l : []);
  const day = (n) => new Date(Date.now() + n * 864e5).toISOString().slice(0, 10);
  const project = (id, name, more) => ({ id, team: "T", teamName: "House", name, icon: null, lead: "ann", leadName: "Ann", members: ["ann"], description: "", state: "started", start: day(-20), target: day(40), initiative: "I", issues: 12, done: 5, health: "onTrack", ...more });
  const projects = [project("P", "Move"), project("Q", "A project with a name that is longer than most of the others", { health: "atRisk", start: null, target: null })];
  const statuses = [["s0", "Triage", "triage"], ["s1", "Backlog", "backlog"], ["s2", "Todo", "unstarted"], ["s3", "In progress", "started"], ["s4", "Done", "completed"]].map(([id, name, kind]) => ({ id, name, kind, wip: null }));
  const issue = (n, more) => ({ id: "i" + n, key: "HM-" + n, team: "T", title: "Paint the door", status: "s2", kind: "unstarted", assignee: "ann", priority: 2, labels: ["l1"], estimate: null, due: day(3), project: "P", milestone: null, cycle: "c2", carried: false, parent: null, clash: false, was: [], updated: now, created: now - 9e5, subs: 0, subsDone: 0, custom: {}, ...more });
  const issues = [issue(1), issue(2, { title: "An issue with a title that is a good deal longer than the page of a phone is wide, and then some more", labels: ["l1", "l2"], carried: true, status: "s3" }), issue(3, { assignee: null, due: null, priority: 0, labels: [] })];
  const team = () => ({ id: "T", name: "House", prefix: "HM", estimates: "points", scale: [{ value: 1, word: "1" }], cycleWeeks: full() ? 2 : 0, cycleStart: day(-30), guestIssues: true, private: false, statuses, labels: some([{ id: "l1", name: "home", color: "#2a6" }, { id: "l2", name: "a longer label", color: "#a26" }]),
    projects: some(projects), milestones: [], cycles: some([{ id: "c1", number: 1 }, { id: "c2", number: 2 }]), views: [], templates: [], issueTemplates: [], roles: [{ id: "owner", name: "Owner", rung: "owner", limits: [] }], people: [{ account: "ann", name: "Ann", kind: "member" }], rung: "owner", role: "owner", limits: [], version: 1, fields: [], money: true, projectExtras: {}, workload: true, calendar: { week: 31, holidays: [] }, capacity: {} });
  const home = () => ({ me: "ann", mine: some(issues).length, guest: false, unread: some([1, 2]).length, favourites: some([{ id: "P", kind: "project", team: "T", name: "Move" }]), teams: window.__mode === "empty" ? [] : [{ id: "T", name: "House", prefix: "HM", triage: 2, open: 3, cycle: 2, views: [], version: 1 }] });
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["projects"], settings: {}, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: () => [],
    projects: (a) => ({ home, team,
      list: () => ({ rows: Object.fromEntries(some(issues).map((i) => [i.id, i])), groups: statuses.map((s) => ({ key: s.id, name: s.name, count: some(issues).filter((i) => i.status === s.id).length, rows: some(issues).filter((i) => i.status === s.id).map((i) => [i.id, 0]) })), board: null, count: some(issues).length }),
      issue: () => ({ issue: issues[1], description: "Two coats", creator: "ann", creatorName: "Ann", subs: [issues[0]], relations: [{ id: "r", kind: "blocks", outgoing: true, other: "i3", key: "HM-3", title: "Buy the paint", status: "s2" }], comments: [{ id: "c", text: "Bought the paint", by: "ann", name: "Ann", at: now - 60, mine: true }], activity: [], branch: "ann/hm-2-an-issue-with-a-title-that-is-a-good-deal-longer", parentIssue: null, declineReason: null, team: team(), extras: null }),
      issueLinks: () => ({ links: [], rung: "owner", subscribed: true, muted: false }), projectLinks: () => ({ links: [], pulls: [], rung: "owner", subscribed: true }),
      project: () => ({ project: projects[1], milestones: [{ id: "m", name: "Keys", date: day(9), issues: 4, done: 1 }], updates: [{ id: "u", health: "onTrack", text: "On the way", by: "ann", name: "Ann", at: now - 9e4 }], team: team(), today: day(0), extras: {} }),
      roadmap: () => ({ projects: some([projects[0], { ...projects[1], name: "Garden" }]), initiatives: some([{ id: "I", team: "T", name: "A new house", description: "By summer", target: day(90), rung: "owner" }]), today: day(0) }),
      cycles: () => ({ cycles: some([{ id: "c1", number: 1, start: day(-28), end: day(-15), past: true, issues: 9, done: 7, carried: 2 }, { id: "c2", number: 2, start: day(-14), end: day(0), current: true, issues: 6, done: 2, carried: 0 }]), today: day(0) }),
      inbox: () => ({ notes: some([{ id: "n", issue: "i2", key: "HM-2", title: issues[1].title, what: "comment", detail: "Bought the paint", byName: "Ann", at: now - 60, read: false }]), unread: 1 }),
      alarms: () => ({ alarms: some([{ issue: "i1", key: "HM-1", title: "Paint the door", due: day(1), overdue: false }]) }),
      notifySettings: () => ({ kinds: [{ kind: "assigned", reach: "popup" }, { kind: "comments", reach: "inbox" }], muted: [], off: [], teams: some([{ id: "T", name: "House", projects: [{ id: "P", name: "Move", subscribed: true }] }]) }),
      gitFollow: () => ({ pushed: true, review: true, merged: true }),
    })[a.do]?.(),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "projects") {
      // "part": the teams are known, and nothing else is answered
      if (window.__mode === "refused" || (window.__mode === "part" && args.action.do !== "home")) return Promise.reject("the disk does not answer");
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const says = { empty: [["Start a team", true]], refused: [[why, true], ["Try again", true], ["Start a team", false]], waiting: [["Start a team", false]] };
// the timeline, and on a phone the menu, are moved sideways
const STRIP = `for (const e of document.querySelectorAll(".pj-nav, .pj-tl-scroll")) e.dataset.sideways = "";`;
const at = (name, place, words) => [name, "projects", { place }, STRIP, { ...says, full: words.map((w) => [w, true]) }];
const views = [
  at("mine", { kind: "mine" }, ["HM-1", "In progress"]),
  at("issues", { kind: "list", team: "T", scope: "" }, ["HM-2"]),
  at("triage", { kind: "list", team: "T", scope: "triage" }, []),
  at("issue", { kind: "issue", id: "i2" }, ["Bought the paint"]),
  at("projects", { kind: "projects", team: "T" }, ["Move"]),
  at("project", { kind: "project", team: "T", project: "Q" }, ["On the way"]),
  at("cycles", { kind: "cycles", team: "T" }, ["Cycle 2"]),
  at("roadmap", { kind: "roadmap" }, ["Move"]),
  at("initiatives", { kind: "initiatives" }, ["A new house"]),
  at("inbox", { kind: "inbox" }, ["commented"]),
  at("notify", { kind: "notify" }, ["Assigned to me"]),
  at("settings", { kind: "settings", team: "T" }, ["Statuses"]),
];
await look({
  app: APP,
  views,
  also: async (p, mode) => {
    if (mode !== "refused") return [];
    const wait = "new Promise((r) => setTimeout(r, 200))", read = () => p.run("document.querySelector('.pj-main').innerText"), found = [];
    // the teams are known and the page's own answer is refused; Try again then shows it
    for (const [name, , params, , { full }] of views.filter((v) => !["triage", "notify", "settings"].includes(v[0]))) {
      await p.run(`window.__mode = "part"; import("./app.js").then(async (m) => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", ${JSON.stringify(params)}); return ${wait}; })`);
      const said = await read();
      if (!said.includes(why) || !said.includes("Try again")) found.push(`${name}, with the teams known, says ${JSON.stringify(said.slice(0, 80))}`);
      await p.run(`window.__mode = "full"; [...document.querySelectorAll(".pj-main c-empty button")].find((b) => b.textContent === "Try again")?.click(); ${wait}`);
      const then = await read();
      if (!full.every(([w]) => then.includes(w))) found.push(`${name}: Try again shows ${JSON.stringify(then.slice(0, 80))}`);
    }
    return found;
  },
});
