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
  const issues = [issue(1), issue(2, { title: "An issue with a title that is a good deal longer than the page of a phone is wide, and then some more", labels: ["l1", "l2"], carried: true, status: "s3" }), issue(3, { blocked: true, assignee: null, due: null, priority: 0, labels: [] })];
  const team = () => ({ id: "T", name: "House", prefix: "HM", estimates: "points", scale: [{ value: 1, word: "1" }], cycleWeeks: full() ? 2 : 0, archiveMonths: full() ? 4 : 3, cycleStart: full() ? day(-30) : null, guestIssues: true, private: false, statuses, labels: some([{ id: "l1", name: "home", color: "#2a6" }, { id: "l2", name: "a longer label", color: "#a26" }]),
    projects: some(projects), milestones: [], cycles: some([{ id: "c1", number: 1, start: day(-28), end: day(-15) }, { id: "c2", number: 2, start: day(-14), end: day(0) }]), views: [], templates: [], projectTemplates: some([{ id: "pt", name: "A move", icon: "", issues: 12, milestones: 1, target: 60 }]), issueTemplates: some([{ id: "it", name: "Fault", title: "Broken: ", description: "", labels: [] }]), roles: [{ id: "owner", name: "Owner", rung: "owner", limits: [] }], people: [{ account: "ann", name: "Ann", kind: "member" }], rung: "owner", role: "owner", limits: [], version: 1, fields: [], money: true, projectExtras: {}, workload: true, calendar: { week: 31, holidays: [] }, capacity: {}, ...(window.__shared ?? {}) });
  const home = () => ({ me: "ann", shapes: window.__shapes ?? {}, drafts: window.__drafts ?? {}, mine: some(issues).length, guest: false, links: { git: full(), library: full() }, unread: some([1, 2]).length, favourites: some([{ id: "P", kind: "project", team: "T", name: "Move" }]), teams: window.__mode === "empty" && !window.__bare ? [] : [{ id: "T", name: "House", prefix: "HM", triage: 2, open: 3, cycle: 2, views: window.__views ?? [], version: 1 }, ...(window.__garden ? [{ id: "G", name: "Garden", prefix: "GD", triage: 0, open: 0, cycle: null, views: [], version: 1 }] : [])] });
  // the parts of Projects under a team
  const chart = (names) => ({ x: [day(-14), day(-7), day(0)], series: names.map((name, i) => ({ name, values: [6 - i, 4, 2 + i], style: ["line", "dashed", "bar"][i % 3] })) });
  const report = (title, columns, rows, facts) => ({ title, chart: chart(["Left", "Ideal"]), table: { columns, rows }, facts });
  const nothing = (title) => ({ title, chart: { x: [], series: [] }, table: { columns: [], rows: [] }, facts: [] });
  const sched = (n, more) => issue(n, { mode: "automatic", duration: 3, notBefore: null, start: day(n * 2 - 6), finish: day(n * 2 - 1), spans: false, earliest: null, depth: 0, ...more });
  const list = (a) => {
    const all = window.__many ? Array.from({ length: window.__many }, (_, i) => issue(i + 1, { title: "Issue number " + (i + 1) + (i % 7 ? "" : ", with a title that is a good deal longer than the others are"), status: statuses[1 + i % 4].id, kind: statuses[1 + i % 4].kind, due: i % 3 ? day(i % 28) : null, labels: i % 2 ? ["l1"] : ["l1", "l2"] })) : some(issues).filter((i) => a.scope !== "planned" && a.scope !== "backlog" || (a.scope === "backlog" ? ["s1"] : ["s2", "s3"]).includes(i.status));
    const cols = statuses.map((s) => ({ key: s.id, name: s.name, rows: all.filter((i) => i.status === s.id).map((i) => [i.id, 0]) })).map((g) => ({ ...g, count: g.rows.length }));
    return { rows: Object.fromEntries(all.map((i) => [i.id, i])), groups: cols, board: a.layout === "board" ? { columns: cols, lanes: [["", "", cols.map((c) => c.rows.map((r) => r[0]))]] } : null, count: all.length };
  };
  const extras = {
    gantt: () => ({ rows: some([sched(1), sched(2, { title: issues[1].title, mode: "manual", spans: false }), sched(3, { depth: 1, start: null, finish: null }), sched(4, { spans: true })]), relations: some([{ id: "r1", from: "i2", to: "i1", lag: 0, aside: false }, { id: "r2", from: "i4", to: "i2", lag: 0, aside: true }]), warnings: some([{ issue: "i2", days: 2 }]), cross: some([{ issue: "i1", relation: "x", hidden: false, text: "Blocked, now late", by: "GD-4", byTitle: "Dig the pond" }]), today: day(0), extras: { gantt: true, time: true } }),
    time: () => ({ entries: some([{ id: "e1", person: "ann", name: "Ann", issue: "i1", key: "HM-1", title: "Paint the door", date: day(-1), hours: 1.5, note: "First coat, and then the second one in the afternoon as it had dried by then", mine: true }, ...Array.from({ length: window.__times ?? 0 }, (_, n) => ({ id: "t" + n, person: "ann", name: "Ann", issue: "i2", key: "HM-2", title: "Hang it", date: day(-2), hours: 1, note: "", mine: false }))]), report: full() ? report("Hours", ["Person", "Hours"], [["Ann", "1.50"]], [["Hours", "1.50"]]) : nothing("Hours"), timer: full() ? { running: true, issue: "i1", key: "HM-1", seconds: 75 } : { running: false } }),
    money: () => ({ rates: some([{ id: "r", person: "ann", name: "Ann", from: day(-30), perHour: 40 }]), costs: some([{ id: "k", project: "P", date: day(-3), amount: 120, what: "Paint, brushes and what else it takes to do a door" }]), budgets: full() ? { P: { hours: 20, labour: 800, other: 200 } } : {}, report: full() ? report("Costs", ["Project", "Hours", "Labour", "Other", "Total"], [["Move", "1.50", "60.00", "120.00", "180.00"]], [["Total", "180.00"]]) : nothing("Costs"), today: day(0), manage: true }),
    workload: () => ({ grid: { weeks: Array.from({ length: 8 }, (_, i) => day(i * 7)), people: full() ? { ann: Array.from({ length: 8 }, (_, i) => ({ load: i * 6, capacity: 30, over: i > 5, issues: i ? [["i1", 3], ["i2", 3]] : [] })) } : {} }, issues: { i1: { key: "HM-1", title: "Paint the door" }, i2: { key: "HM-2", title: "Longer" } }, names: { ann: "Ann" }, unit: "points", capacity: full() ? { ann: { hours: 30, days_off: [] } } : {}, on: true }),
    report: (a) => (full() ? report({ team: "House", cycle: "Cycle 2", project: "Move" }[a.kind], ["Day", "Left"], [[day(0), "2"]], [["Done", "4"], ["Left", "2"]]) : nothing("House")),
    importRead: () => ({ pending: "p", format: "csv", issues: 2, people: ["Bo"], statuses: ["To do"], labels: ["paint"], projects: [], cycles: [], fields: [], columns: ["Name", "A column with a name longer than the others"], targets: ["", "title"], skipped: ["x"], sample: [{ key: "", title: "Paint the door" }], mapping: { columns: { Name: "title" }, statuses: {}, people: {}, labels: { paint: "new" }, projects: {}, cycles: {}, fields: {} } }),
  };
  // (kept, as what was said is when the page asks again)
  const said = [{ id: "c", text: "Bought the paint", by: "ann", name: "Ann", at: now - 60, mine: true, to: null, reactions: [{ emoji: "🎉", names: ["Ann"], mine: true }, { emoji: "👍", names: ["Bo"], mine: false }] },
    { id: "c2", text: "Which colour was it in the end?", by: "bo", name: "Bo", at: now - 40, mine: false, to: "c", reactions: [] }];
  const pictures = {};
  const answers = {
    status: () => ({ setUp: true, unlocked: true, username: "ann", apps: ["projects"], settings: {}, organisations: true, account: { username: "ann" } }),
    apps: () => ({ apps: {}, running: {} }), org: (a) => window.__org?.(a) ?? window.__spaces ?? [],
    here: (a) => (a.do === "size" ? { bytes: 9, have: 0, room: 99, fits: true } : { things: some([{ app: "projects", id: "all", title: "Projects", files: 2, bytes: 1300, have: 1300 }]), busy: false }),
    projects: (a) => ({ home, team: () => (a.team === "G" ? { ...team(), id: "G", name: "Garden", prefix: "GD", rung: window.__garden } : team()), moveTeam: () => ({ id: "T" }),
      list: () => list(a), ...Object.fromEntries(Object.entries(extras).map(([k, f]) => [k, () => f(a)])),
      picture: () => { const url = ".commonty/projects/T/f/" + (Object.keys(pictures).length + 1); pictures[url] = a.base64; return { url }; },
      pictureShow: () => ({ mime: "image/png", base64: pictures[a.name] }),
      react: () => { const c = said.find((x) => x.id === a.id), r = c.reactions.find((x) => x.emoji === a.emoji) ?? { emoji: a.emoji, names: [] };
        r.names = r.names.filter((n) => n !== "Ann").concat(a.on ? "Ann" : []); r.mine = a.on; c.reactions = [...c.reactions.filter((x) => x !== r), r].filter((x) => x.names.length); return {}; },
      comment: () => { said.push({ id: "c" + (said.length + 1), text: a.text, by: "ann", name: "Ann", at: now, mine: true, to: a.to ?? null, reactions: [] }); return { id: "x", cannotRead: [] }; },
      search: () => ({ rows: issues }),
      shape: () => ({ at: 7 }),
      draft: () => { const at = ((window.__drafts ??= {})[a.of]?.[0] ?? 100) + 1; window.__drafts[a.of] = [at, a.words]; return { at }; },
      setTeam: () => team(),
      resolve: () => { said.find((x) => x.id === a.id).resolved = a.on ? "Ann" : null; return {}; },
      remind: () => { window.__remind = a.at; return { at: a.at }; },
      // (__went: what an issue is called in the team it moved to)
      moveIssue: () => { (window.__went ??= {})[a.id] = "g9"; return { id: "g9", key: "GD-9", team: a.team }; }, undo: () => { window.__went = {}; return { keys: [] }; },
      issue: () => ({ issue: { ...issues[1], id: window.__went?.[a.id] ?? a.id }, ...(window.__went?.[a.id] || a.id === "g9" ? { came: { key: "HM-2", name: "Bo", at: now - 9e6 } } : {}), description: window.__said ?? "Two coats", creator: "ann", creatorName: "Ann", subs: [issues[0]], relations: [{ id: "r", kind: "blocks", outgoing: true, other: "i3", key: "HM-3", title: "Buy the paint for the door and the frame, and two brushes that keep their hairs", status: "s2" }], reminder: window.__remind ?? null, comments: a.id === "g9" || window.__went?.[a.id] ? [...said, { id: "c3", text: "The blue one", by: "ann", name: "Ann", at: now - 30, mine: true, to: null, copied: "Bo", reactions: [] }] : said, activity: [{ at: now - 9000, by: "ann", name: "Ann", field: "priority", from: 0, to: 2 }, { at: now - 7200, by: "ann", name: "Ann", field: "label:l1", to: true }], branch: "ann/hm-2-an-issue-with-a-title-that-is-a-good-deal-longer", parentIssue: null, declineReason: null, team: team(), extras: null }),
      issueLinks: () => ({ links: [], rung: "owner", subscribed: true, muted: false }), projectLinks: () => ({ links: some([{ id: "w1", kind: "web", url: "https://example.com/plan", title: "The floor plan, as the builder drew it in the end", open: true }, { id: "w2", kind: "web", url: "https://www.example.com/a/b", title: "", open: true }, { id: "w3", kind: "page", ref: "p", title: "House rules", open: true }]), pulls: some([{ repo: "ann/a-repository-of-the-house", number: 14, title: "Paint the door in the colour of the wall beside it, twice", state: "open" }]), rung: "owner", subscribed: true }),
      project: () => ({ project: projects[1], milestones: [{ id: "m", name: "Keys", date: day(9), issues: 4, done: 1 }], updates: [{ id: "u", health: "onTrack", text: window.__said ?? "On the way", by: "ann", name: "Ann", at: now - 9e4, edited: true, mine: true, reactions: [{ emoji: "🎉", names: ["Bo"], mine: false }], answers: [{ id: "a", reactions: [{ emoji: "👍", names: ["Ann"], mine: true }], text: window.__said ?? "From when on?", by: "bo", name: "Bo", at: now - 8e4, mine: false }, { id: "b", text: "Monday", by: "ann", name: "Ann", at: now - 7e4, mine: true }] }, { id: "v", health: "atRisk", text: "The van is late", by: "bo", name: "Bo", at: now - 3e5, answers: [] }], team: team(), today: day(0), extras: {} }),
      roadmap: () => ({ projects: some([projects[0], { ...projects[1], name: "Garden" }]), initiatives: some([{ id: "I", team: "T", name: "A new house", description: "By summer", target: day(90), rung: "owner" }]), today: day(0) }),
      cycles: () => ({ cycles: some([{ id: "c1", number: 1, start: day(-28), end: day(-15), past: true, issues: 9, done: 7, carried: 2 }, { id: "c2", number: 2, start: day(-14), end: day(0), current: true, issues: 6, done: 2, started: 1, carried: 0, people: [["ann", 1, 3], ["bo", 1, 2], [null, 0, 1]] }]), today: day(0) }),
      inbox: () => ({ notes: some([...(window.__more ?? []), { id: "n", issue: "i2", key: "HM-2", title: issues[1].title, kind: "comments", what: "comment", teamName: "House", detail: "Bought the paint", byName: "Ann", at: now - 60, read: false }]), later: window.__later ?? [], unread: 1 }),
      alarms: () => ({ alarms: some([{ issue: "i1", key: "HM-1", title: "Paint the door", due: day(1), overdue: false, status: { name: "Todo", kind: "unstarted" } }]) }),
      notifySettings: () => ({ kinds: [{ kind: "assigned", reach: "popup" }, { kind: "comments", reach: "inbox" }], muted: [], off: [], teams: some([{ id: "T", name: "House", projects: [{ id: "P", name: "Move", subscribed: true }] }]) }),
      library: () => ({ items: [{ id: "p7", title: "House plan", kind: "page" }, { id: "7:1", title: "Papers/House/deed.pdf", kind: "file" }, { id: "ab", title: "house.jpg", kind: "photo" }].filter((x) => x.title.toLowerCase().includes((a.text ?? "").toLowerCase())) }),
      aside: () => ({ teams: window.__aside ?? [] }), putBack: () => { window.__aside = window.__aside.filter((t) => t.id !== a.team); return {}; },
      guests: () => window.__guests ?? { guests: [], space: "", at: null, can: false },
      create: () => ({ id: "i99", key: "HM-99" }),
      saveView: () => { const v = window.__views?.find((x) => x.id === a.id); if (v) Object.assign(v, { name: a.name, mine: a.mine, filter: a.filter, group: a.group, swimlane: a.lanes, order: a.order, layout: a.layout, hide: a.hide }); return {}; },
      gitFollow: () => ({ pushed: true, review: true, merged: true }),
    })[a.do]?.(),
  };
  window.__TAURI__ = { core: { convertFileSrc: () => "", invoke: (name, args) => {
    if (name === "projects") {
      (window.__sent ??= []).push(args.action);
      // "part": the teams are known, and nothing else is answered
      if (window.__mode === "refused" || (window.__mode === "part" && args.action.do !== "home")) return Promise.reject("the disk does not answer");
      if (window.__no && args.action.kind === window.__no) return Promise.reject("the disk does not answer");
      if (window.__gone && args.action.id === window.__gone) return Promise.reject("no such " + args.action.do);
      if (window.__mode === "waiting") return new Promise(() => {});
    }
    return Promise.resolve(structuredClone(answers[name]?.(args?.action ?? {}) ?? null));
  } } };
})();`;

const why = "the disk does not answer";
const says = { empty: [["Start a team", true]], refused: [[why, true], ["Try again", true], ["Start a team", false]], waiting: [["Start a team", false]] };
// the timeline, the workload and the board, and on a phone the menu, are moved sideways
const STRIP = `for (const e of document.querySelectorAll(".pj-nav, .pj-tl-scroll, .pj-load, .pj-board")) e.dataset.sideways = "";`;
// `layout`: the layout picked there
const pick = (layout) => (layout ? `[...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "${layout}")?.click(); await window.__settled(); ${STRIP}` : "");
const at = (name, place, words, layout) => [name, "projects", { place }, pick(layout) + STRIP, { ...says, full: words.map((w) => [w, true]) }];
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
  // one's own settings wait for no team
  ((v) => [...v.slice(0, 4), { ...v[4], empty: [["All of Projects", true], ["Start a team", false]] }])(at("mine", { kind: "settings" }, ["All of Projects", "Assigned to me"])),
  at("board", { kind: "list", team: "T", scope: "" }, ["In progress"], "Board"),
  at("calendar", { kind: "list", team: "T", scope: "" }, ["Paint the door"], "Calendar"),
  at("gantt", { kind: "gantt", team: "T" }, ["Set a start"]),
  at("time", { kind: "time", team: "T" }, ["First coat"]),
  at("money", { kind: "time", team: "T", tab: "money" }, ["40.00 an hour"]),
  at("workload", { kind: "time", team: "T", tab: "workload" }, ["6 / 30"]),
  at("reports", { kind: "reports", team: "T" }, ["burndown"]),
  at("import", { kind: "import", team: "T" }, ["Nothing read yet"]),
];
// a card with a long title leaves the columns under their heads
async function board(p, mode) {
  if (mode !== "full") return [];
  await p.run(`import("./app.js").then((m) => m.go("projects", ${JSON.stringify({ place: { kind: "list", team: "T", scope: "" } })}))`);
  await p.run(`(async () => { await window.__settled(); ${pick("Board")} await window.__settled(); })()`);
  const off = await p.run(`(() => { const x = (q) => [...document.querySelectorAll(q)].map((e) => Math.round(e.getBoundingClientRect().left)); const a = x(".pj-colhead"), b = x(".pj-cell-col"); const cards = [...document.querySelectorAll(".pj-card")].filter((c) => c.textContent.includes("HM-")).length; return a.length === 4 && a.join() === b.join() && cards === 3 ? "" : a + " over " + b + " with cards: " + cards; })()`);
  // List and Board again: nothing they show is made, taken out or put in, and
  // the one put away is out of reach of screen readers and of Tab
  const kept = await p.run(`(() => { const go = (t) => { [...document.querySelectorAll(".pj-seg button")].find((b) => b.textContent === t).click(); };
    go("List"); go("Board"); const o = new MutationObserver(() => {}); o.observe(document.querySelector(".pj-page"), { childList: true, subtree: true });
    const is = (q) => document.querySelector(q), said = [];
    go("List");
    if (!is(".pj-board.away") || is(".pj-list.away") || is(".pj-board").ariaHidden !== "true" || is(".pj-list").ariaHidden) said.push("the list does not take the board's place");
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Tab", bubbles: true }));
    if (!is(".pj-board").inert || is(".pj-list").inert) said.push("Tab reaches the board under the list");
    go("Board");
    if (is(".pj-board").inert || is(".pj-board").ariaHidden || !is(".pj-list.away")) said.push("the board does not come back");
    const moved = o.takeRecords().flatMap((m) => [...m.addedNodes, ...m.removedNodes]).filter((n) => n.nodeType === 1 && (n.matches(".pj-row, .pj-card") || n.querySelector(".pj-row, .pj-card"))).length;
    if (moved) said.push(moved + " parts with issues made or moved to go from the list to the board");
    return said; })()`);
  // a card dropped in another column is there in the list too, at once: not
  // only when the app has answered
  const dropped = await p.run(`(() => { const go = (t) => [...document.querySelectorAll(".pj-seg button")].find((b) => b.textContent === t).click();
    const d = new DataTransfer(), at = (n, t) => n.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true, clientY: 0 }));
    const card = document.querySelector('.pj-cell-col[data-key="s3"] .pj-card'), id = card.dataset.id;
    at(card, "dragstart"); at(document.querySelector('.pj-cell-col[data-key="s2"]'), "drop");
    go("List");
    const names = [...document.querySelectorAll(".pj-list:not(.away) .pj-group")].map((g) => [g.dataset.g, g.querySelector(".name").textContent]);
    const inList = [...document.querySelectorAll('.pj-list:not(.away) .pj-row[data-id="' + id + '"]')].map((r) => names.find((n) => n[0] === r.dataset.g)[1]).join();
    go("Board");
    return inList === "Todo" ? [] : ["a card dropped in Todo stands in the list under " + inList]; })()`);
  // and a row dragged in the list is in its column of the board, at once
  const moved = await p.run(`(() => { const go = (t) => [...document.querySelectorAll(".pj-seg button")].find((b) => b.textContent === t).click();
    const d = new DataTransfer(), at = (n, t) => n.dispatchEvent(new DragEvent(t, { dataTransfer: d, bubbles: true, cancelable: true, clientY: 0 }));
    const where = (id) => [...document.querySelectorAll('.pj-board:not(.away) .pj-card[data-id="' + id + '"]')].map((c) => c.closest(".pj-cell-col").dataset.key).join();
    const count = (name) => Number([...document.querySelectorAll(".pj-board:not(.away) .pj-colhead")].find((h) => h.querySelector(".name").textContent === name).querySelector(".n").textContent);
    const had = [count("Todo"), count("Done")], todo = [...document.querySelectorAll('.pj-board:not(.away) .pj-cell-col[data-key="s2"] .pj-card')].map((c) => c.dataset.id);
    go("List");
    const group = (name) => [...document.querySelectorAll(".pj-list:not(.away) .pj-group")].find((g) => g.querySelector(".name").textContent === name);
    const row = [...document.querySelectorAll('.pj-list:not(.away) .pj-row[data-g="' + group("Todo").dataset.g + '"]')].find((r) => todo.includes(r.dataset.id)), id = row.dataset.id;
    at(row, "dragstart"); at(group("Done"), "drop");
    go("Board");
    const said = [];
    if (where(id) !== "s4") said.push("a row dropped in Done stands on the board under " + where(id));
    if (count("Todo") !== had[0] - 1 || count("Done") !== had[1] + 1) said.push("the board's columns do not count a row dropped in the list");
    return said; })()`);
  const whole = await p.run(`(async () => { const $ = (q) => document.querySelector(q), said = [];
    if ([...document.querySelectorAll(".pj-colhead .name")].some((n) => n.textContent === "Triage")) said.push("the board has an empty Triage");
    if (innerWidth > 1000 && $(".pj-cell-col").getBoundingClientRect().bottom < innerHeight - 60) said.push("the board's columns end before the window does");
    $(".pj-colhead .pj-add").click(); await window.__settled();
    if (!$(".pj-create [data-prop=Status]")?.ariaLabel.includes("Backlog")) said.push("a column's + makes no issue in it");
    $(".c-popup-x").click(); await window.__settled(); return said; })()`);
  return [...(off ? [`the board's heads and columns stand at ${off}`] : []), ...kept, ...dropped, ...moved, ...whole];
}
// a team with nothing in it yet: each part of it says so
async function bare(p) {
  const found = [];
  for (const [name, place, words] of [["issues", { kind: "list", scope: "" }, "No issues here"], ["gantt", { kind: "gantt" }, "No projects yet"], ["time", { kind: "time" }, "No time logged"], ["money", { kind: "time", tab: "money" }, "Rates"],
    ["workload", { kind: "time", tab: "workload" }, "No one in this team yet"], ["reports", { kind: "reports" }, "Cycles are off for this team"], ["import", { kind: "import" }, "Nothing read yet"], ["projects", { kind: "projects" }, "No projects"], ["cycles", { kind: "cycles" }, "Cycles"]]) {
    await p.run(`window.__bare = true; import("./app.js").then(async (m) => { m.go("projects", ${JSON.stringify({ place: { team: "T", ...place } })}); return window.__settled(); })`);
    const said = await p.run("document.querySelector('.pj-main').innerText");
    if (!said.includes(words)) found.push(`${name} of a new team says ${JSON.stringify(said.slice(0, 200))}`);
  }
  // an empty list offers its first issue; one a filter emptied, the way back
  return [...found, ...await p.run(`window.__bare = true; import("./app.js").then(async (m) => { const found = [], wait = () => window.__settled(), list = () => document.querySelector(".pj-list:not(.away)"), b = (t) => [...(list()?.querySelectorAll(".pj-none button, c-empty button") ?? [])].find((x) => x.textContent === t);
    m.go("projects", { place: { team: "T", kind: "list", scope: "" } }); await wait(); b("New issue")?.click(); await wait();
    if (!document.querySelector(".pj-in-title")) found.push("an empty list does not offer its first issue"); document.querySelector(".c-popup-x")?.click(); await wait();
    const f = document.querySelector(".pj-filter"); f.value = "priority:urgent"; f.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })); await wait();
    if (!list().innerText.includes("No issues match") || b("New issue")) found.push("a list a filter emptied says " + JSON.stringify(list().innerText.slice(-80)));
    b("Clear filter")?.click(); await wait(); if (document.querySelector(".pj-chips") || !list().innerText.includes("No issues here")) found.push("the filter is not cleared from the empty list");
    m.go("projects", { place: { kind: "mine" } }); await wait(); if (b("New issue")) found.push("My issues offers one that would not be in it");
    return found; })`)];
}
// Somebody new: the first team, project and cycle, and the first other person
async function newcomer(p, width) {
  const said = await p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("newcomer: " + what); };
    const b = (t, e = $(".pj-main")) => [...e.querySelectorAll("button")].find((x) => x.checkVisibility() && x.textContent.trim() === t), go = async (place) => { m.go("projects", { place: { team: "T", ...place } }); await wait(); };
    const forget = async () => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); };
    window.__bare = false; await forget(); await go({ kind: "mine" });
    no("the first team is offered " + Math.round(b("New team").getBoundingClientRect().top) + " px down", b("New team").getBoundingClientRect().top < innerHeight / 2);
    await go({ kind: "settings", team: undefined }); no("one's own settings wait for a team", $(".pj-main").innerText.includes("On this device"));
    no("no switch for what is shared with them", $(".pj-main").innerText.includes("Shared with me"));
    window.__bare = true; await forget(); await go({ kind: "projects" });
    b("New project", $(".pj-projects"))?.click(); await wait(); no("no first project offered in the empty list", $(".pj-in-title")?.placeholder === "Project name"); $(".c-popup-x")?.click(); await wait();
    // somebody who just joined: nothing is theirs yet, and the team's issues are a press away
    await go({ kind: "mine", team: undefined }); no("nothing assigned says " + $(".pj-main c-empty")?.innerText, $(".pj-main c-empty")?.innerText.includes("Nothing assigned to you"));
    b("House issues")?.click(); await wait(); no("no way from there to the team's issues", $(".pj-title")?.textContent === "House · Issues");
    await go({ kind: "cycles" }); no("a browser's own date field", !$(".pj-main input[type=date]"));
    window.__sent.length = 0; b("Turn on cycles").click(); await wait();
    const sent = window.__sent.filter((a) => a.do === "setTeam"), first = new Date(sent[0]?.value + "T12:00"), ago = (Date.now() - first) / 864e5;
    no("cycles are turned on by " + JSON.stringify(sent), sent.length === 2 && sent[0].field === "cycleStart" && first.getDay() === 1 && ago > -1 && ago < 7 && sent[1].field === "cycleWeeks" && sent[1].value === 2);
    await forget(); await go({ kind: "settings" }); window.__sent.length = 0;
    $("[data-choice='Cycle length']").click(); await wait(); [...document.querySelectorAll(".c-picker [role=option]")].find((x) => x.textContent.includes("One week")).click(); await wait();
    no("a length alone sends " + JSON.stringify(window.__sent), window.__sent.filter((a) => a.do === "setTeam").map((a) => a.field).join() === "cycleStart,cycleWeeks");
    b("Add people")?.click(); await wait(); no("no way to add people to a team of one's own", document.querySelector(".settings, c-settings") && !$(".pj-page"));
    return found; })()`);
  await p.run('import("./app.js").then((m) => m.go("projects"))');
  return said;
}
// An issue's properties, by symbol: in a row, on a card, in New issue and on
// the issue's page each has a name and a tooltip, and opens a list of its own
// that a digit picks from
async function symbols(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), all = (q, e = document) => [...e.querySelectorAll(q)];
    const key = (k, to = document) => to.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    const go = async (place) => { m.go("projects", { place }); await wait(); };
    const seen = (e) => e.getClientRects().length && !e.closest(".away"), list = { kind: "list", team: "T", scope: "" };
    const press = async (where, name, digit, sent) => {
      const b = all('button.pj-sym[data-prop="' + name + '"]', document.querySelector(where)).find(seen), at = where + ", " + name;
      if (!b) { found.push(at + ": not there"); return; }
      if (!b.ariaLabel.startsWith(name + ": ") || !b.title.startsWith(b.ariaLabel)) found.push(at + ": is called " + b.ariaLabel + " and " + b.title);
      b.click(); await wait();
      const l = document.querySelector(".c-picker");
      if (l?.ariaLabel !== name || !l.querySelector("input")) { found.push(at + ": opens " + l?.ariaLabel); return; }
      const before = window.__sent.length;
      key(digit, l.querySelector("input")); await wait();
      if (name !== "Labels" && document.querySelector(".c-picker")) found.push(at + ": the list stays after " + digit);
      if (sent) { const a = window.__sent[before]; for (const [k, v] of Object.entries(sent)) if (JSON.stringify(a?.[k]) !== JSON.stringify(v)) found.push(at + ": sends " + JSON.stringify(a)); }
      if (document.querySelector(".c-picker")) key("Escape", document.querySelector(".c-picker input"));
      await wait();
    };
    const layout = async (t) => { all(".pj-bar button").find((b) => b.textContent === t).click(); await wait(); };
    await go(list); await layout("List");
    const row = '.pj-list .pj-row[data-id="i2"]';
    await press(row, "Priority", "1", { do: "set", ids: ["i2"], field: "priority", value: 1 });
    await press(row, "Status", "3", { do: "set", ids: ["i2"], field: "status", value: "s2" });
    await press(row, "Assignee", "0", { do: "set", field: "assignee", value: null });
    if (${width} > 1100) for (const [n, d, sent] of [["Labels", "2", { do: "label", label: "l2", on: false }], ["Project", "2", { field: "project", value: "Q" }], ["Cycle", "1", { field: "cycle", value: "c1" }], ["Due date", "0", { field: "due", value: null }]]) await press(row, n, d, sent);
    await layout("Board");
    await press('.pj-card[data-id="i1"]', "Priority", "4", { field: "priority", value: 4 });
    await press('.pj-card[data-id="i1"]', "Project", "0", { field: "project", value: null });
    await layout("List");
    await go({ kind: "issue", id: "i2" });
    for (const n of ["Status", "Priority", "Assignee", "Labels", "Project", "Estimate", "Due date", "Cycle"]) await press(".pj-props", n, "1", { ids: ["i2"] });
    await go(list); key("c"); await wait();
    const asked = window.__sent.length;
    for (const n of ["Status", "Priority", "Assignee", "Labels", "Project", "Estimate", "Due date", "Cycle"]) await press(".pj-create", n, "1");
    if (window.__sent.slice(asked).some((a) => a.do === "set")) found.push("New issue sets an issue before there is one");
    const title = document.querySelector(".pj-in-title"); title.value = "Hang the door"; title.dispatchEvent(new Event("input", { bubbles: true }));
    // closed by a slip, all of it is there again
    document.querySelector(".c-popup-x").click(); key("c"); await wait();
    if (document.querySelector(".pj-in-title").value !== "Hang the door" || document.querySelector('.pj-create [data-prop="Priority"]').ariaLabel !== "Priority: Urgent") found.push("what was typed and not made is lost");
    // and with a list open over it, the popup is no wider than the window
    document.querySelector('.pj-create [data-prop="Priority"]').click(); await wait();
    for (const q of [".c-veil", ".c-popup", ".c-popup-body", ".c-popup-foot"]) { const e = document.querySelector(q); if (e.scrollWidth > e.clientWidth + 1) found.push("New issue with a kept draft: " + q + " is " + (e.scrollWidth - e.clientWidth) + " wider than its room"); }
    key("Escape", document.querySelector(".c-picker input"));
    key("Enter", document.querySelector(".pj-in-title")); await wait();
    const made = window.__sent.find((a) => a.do === "create"), want = { title: "Hang the door", team: "T", status: "s0", priority: 1, assignee: "ann", labels: ["l1"], project: "P", estimate: 1, cycle: "c1" };
    for (const [k, v] of Object.entries(want)) if (JSON.stringify(made?.[k]) !== JSON.stringify(v)) found.push("New issue sends " + k + " " + JSON.stringify(made?.[k]));
    { const made = [...document.querySelectorAll(".c-toast")].at(-1), open = [...(made?.querySelectorAll("button") ?? [])].find((b) => b.textContent === "Open"); if (!made?.querySelector(".words").textContent.endsWith(" made")) found.push("a new issue's notice says " + made?.textContent);
      if (!open) found.push("a new issue's notice does not open it"); else { open.click(); await wait(); if (!document.querySelector(".pj-issue") || made.isConnected) found.push("Open on a new issue's notice does not open it, or the notice stays"); m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); } }
    key("c"); await wait();
    if (document.querySelector(".pj-in-title").value) found.push("an issue that was made is offered again");
    document.querySelector('.pj-create [data-prop="Template"]').click(); await wait(); document.querySelector(".c-picker [role=option]").click(); await wait();
    if (document.querySelector(".pj-in-title").value !== "Broken: ") found.push("a template fills in nothing");
    document.querySelector(".c-popup-x").click(); key("c"); await wait();
    if (document.querySelector(".pj-in-title").value) found.push("a template nobody typed in is kept as a draft");
    document.querySelector(".c-popup-x").click();
    return found; })()`);
}
// Picked issues: their properties in the panel an opened issue has, each once,
// with what they agree on or that it is mixed; one change goes to all of them
// and one Undo takes it back. No bar at the bottom
async function picked(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), all = (q, e = document) => [...e.querySelectorAll(q)];
    const key = (k, to = document) => to.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    const no = (what, ok) => { if (!ok) found.push("picked: " + what); };
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    all(".pj-bar button").find((b) => b.textContent === "List").click(); await wait();
    const row = (id) => document.querySelector('.pj-list:not(.away) .pj-row[data-id="' + id + '"]'), panel = () => document.querySelector(".pj-picked");
    const say = (name) => all('.pj-picked button[data-prop="' + name + '"]').map((b) => b.ariaLabel).join(" and ");
    const top = row("i3").getBoundingClientRect().top;
    row("i1").querySelector(".pj-pick-box").click(); await wait();
    no("one is " + say("Priority"), say("Priority") === "Priority: High" && panel().querySelector("strong").textContent === "1 issue");
    if (Math.abs(row("i3").getBoundingClientRect().top - top) > 1) found.push("picked: the next row moves " + (row("i3").getBoundingClientRect().top - top) + " px under the pointer");
    row("i3").querySelector(".pj-pick-box").click(); await wait();
    no("they agree: " + say("Status"), say("Status") === "Status: Todo");
    no("they agree: " + say("Project"), say("Project") === "Project: Move");
    { const strong = () => panel().querySelector("strong").textContent, fold = () => { const f = all(".pj-list:not(.away) .pj-group").find((h) => h.dataset.key === row0).querySelector(".pj-fold"); f.click(); };
      const row0 = [...all(".pj-list:not(.away) .pj-group")].filter((h) => h.compareDocumentPosition(row("i1")) & 4).at(-1).dataset.key, out = () => panel().querySelector(".head .out")?.textContent;
      no("issues in view are said to be out of it", strong() === "2 issues" && !out());
      fold(); await wait(); no("picked issues out of view are not told: " + strong() + ", " + out(), !row("i1") && strong() === "2 issues" && out() === "2 out of view");
      fold(); await wait(); no("they are told still, back in view", row("i1") && !out()); document.activeElement.blur(); }
    no("mixed: " + say("Priority"), say("Priority") === "Priority: mixed: High, none" && document.querySelector('.pj-picked [data-prop="Priority"] .w').textContent === "Mixed" && all('.pj-picked [data-prop="Priority"] .pj-prio').length === 2);
    no("some labels: " + say("Labels"), say("Labels") === "Labels: home (some)" && document.querySelector(".pj-picked .pj-label.some"));
    const r = panel().getBoundingClientRect(), list = document.querySelector(".pj-list:not(.away)").getBoundingClientRect();
    if (${width} > 860) no("the panel lies over the list or not at the right", r.left >= list.right - 1 && r.right === innerWidth && r.top < 80);
    else no("the sheet is not at the bottom, or covers the list", r.bottom === innerHeight && r.width === innerWidth && r.top > innerHeight / 2);
    window.__sent.length = 0;
    document.querySelector('.pj-picked [data-prop="Priority"]').click(); await wait();
    no("a value is ticked that not all have", !document.querySelector(".c-picker .i-check"));
    key("4", document.querySelector(".c-picker input")); await wait();
    const sets = window.__sent.filter((a) => a.do === "set");
    no("sends " + JSON.stringify(sets), sets.length === 1 && sets[0].ids.join() === "i1,i3" && sets[0].value === 4);
    const said = all(".c-toast").filter((t) => t.textContent.includes("2 issues changed"));
    no("the change has no Undo", said.length === 1);
    [...(said[0]?.querySelectorAll("button") ?? [])].find((b) => b.textContent === "Undo")?.click(); await wait();
    no("Undo is not one undo", window.__sent.filter((a) => a.do === "undo").length === 1);
    key("Escape"); await wait();
    row("i1").querySelector(".pj-pick-box").click(); m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait();
    no("what was picked goes along to another page", !panel()); m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    no("Esc keeps the panel", !panel() && !document.querySelector(".pj-row.picked") && !document.querySelector(".pj-page.picking"));
    return found; })()`);
}
// From issue to issue on the page, and back to the row; the list's keys do
// nothing where no list is
async function reading(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q);
    const key = (k, more = {}, to = document) => { const e = new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more }); to.dispatchEvent(e); return e; };
    const no = (what, ok) => { if (!ok) found.push("reading: " + what); };
    (await import("./screens/projects/projects.js")).forgetSession(); // none is read yet
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await wait();
    const rows = [...document.querySelectorAll(".pj-list:not(.away) .pj-row")].map((r) => r.dataset.id), main = $(".pj-main");
    no("too few rows to go through", rows.length > 2);
    const low = new CSSStyleSheet(); low.replaceSync(".pj-main { height: 500px !important; align-self: start; } .pj-main .pj-list { min-height: 1500px; }"); document.adoptedStyleSheets = [...document.adoptedStyleSheets, low];
    main.scrollTop = 40; const top = main.scrollTop; no("the list does not scroll", top === 40);
    // left at an issue that is gone when Projects is opened again: back where it was opened from; one pressed says that it is gone
    for (const at of [{ kind: "issue", id: "i9", from: { kind: "list", team: "T", scope: "" } }, { kind: "project", team: "T", project: "Z", from: { kind: "list", team: "T", scope: "" } }]) {
      window.__gone = at.id ?? at.project; m.go("projects", { place: at }); await wait(); no("a gone " + at.kind + " that was pressed is not said", $(".pj-broken") || $(".c-toast")); document.querySelectorAll(".c-toast").forEach((t) => t.remove());
      m.go("home"); await wait(); m.go("projects"); await wait(); no("Projects opens at a gone " + at.kind, !$(".pj-broken") && !$(".c-toast") && $(".pj-list:not(.away) .pj-row")); window.__gone = null; } $(".pj-main").scrollTop = top;
    { const view = () => $(".pj-peek"), name = () => view()?.querySelector("h3")?.textContent, title = (id) => [...document.querySelectorAll('.pj-list:not(.away) .pj-row')].find((r) => r.dataset.id === id)?.querySelector('.title .t')?.textContent, at = () => $(".pj-row.cursor")?.dataset.id;
      key("ArrowDown"); const first = at(), e = key(" ");
      no("Space shows no issue, or scrolls", view() && e.defaultPrevented && name() === title(first)); await wait(); no("its text and symbols are not in it", view()?.querySelector(".pj-written") && view().querySelectorAll(".pj-sym").length > 1);
      key("ArrowDown", {}, document.activeElement); no("an arrow does not go to the next in it", at() !== first && name() === title(at())); await wait();
      key(" ", {}, document.activeElement); await wait(); no("Space does not close it", !view() && $(".pj-list:not(.away)"));
      key(" "); await wait(); $(".c-popup-foot button")?.click(); await wait(); no("Open does not open it", !view() && $(".pj-issue-title")); (await import("./screens/projects/projects.js")).forgetSession();
      m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await wait(); $(".pj-main").scrollTop = 40; }
    document.querySelectorAll(".pj-list:not(.away) .pj-row")[0].click(); await wait();
    const asked = () => window.__sent.filter((a) => a.do === "issue").at(-1)?.id, n = () => $(".pj-walk .n")?.textContent;
    no("where it is in the list: " + n(), n() === "1 of " + rows.length && $(".pj-walk .before button").disabled);
    no("the next one is not read ahead", asked() === rows[1]);
    key("j"); no("J does not go on at once", n() === "2 of " + rows.length && !$(".pj-loading")); await wait();
    no("an arrow key is taken from the page", !key("ArrowDown").defaultPrevented && !key("Enter").defaultPrevented && n() === "2 of " + rows.length);
    key("k"); await wait(); key("k"); await wait(); no("K goes before the first", n() === "1 of " + rows.length);
    $(".pj-walk .before + c-iconbutton button").click(); await wait();
    key("Escape"); await wait();
    no("back is not at its row", $(".pj-row.cursor")?.dataset.id === rows[1]);
    no("the list is not where it was: " + $(".pj-main").scrollTop + " for " + top, Math.abs($(".pj-main").scrollTop - top) < 2);
    document.adoptedStyleSheets = document.adoptedStyleSheets.filter((x) => x !== low); m.go("projects", { place: { kind: "inbox" } }); await wait(); window.__sent.length = 0;
    for (const k of ["x", "i", "s", "Enter"]) key(k); await wait();
    no("a key acts on a list that is not there", !window.__sent.some((a) => a.do === "set") && !$(".c-picker, .pj-picked") && !$(".pj-issue"));
    return found; })()`);
}

// Ctrl+K and the header's search: one list. What is typed is matched in any
// order, issues come from the app and never move the row the keyboard is at,
// a late answer to what was typed before is left out
async function finding(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q);
    const no = (what, ok) => { if (!ok) found.push("finding: " + what); }, core = window.__TAURI__.core, was = core.invoke, waits = [];
    const rows = (await was("projects", { action: { do: "list", team: "T" } })).rows, two = Object.values(rows).slice(0, 2);
    core.invoke = (c, a) => (a?.action?.do === "search" ? new Promise((ok) => waits.push({ text: a.action.text, ok })) : was(c, a));
    const labels = () => [...document.querySelectorAll(".pj-find .pj-opt .words")].map((x) => x.textContent), at = () => $(".pj-find .pj-opt.at .words")?.textContent;
    const type = (t) => { $(".pj-pick-find").value = t; $(".pj-pick-find").dispatchEvent(new Event("input", { bubbles: true })); };
    const press = (k, more = {}) => ($(".pj-pick-find") ?? document).dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more }));
    m.go("projects", { place: { kind: "project", team: "T", project: "P" } }); await wait();
    m.go("projects", { place: { kind: "inbox" } }); await wait();
    press("k", { ctrlKey: true }); await wait();
    no("no key beside what has one", [...document.querySelectorAll(".pj-find .pj-opt")].some((o) => o.textContent.startsWith("New issue") && o.querySelector("kbd")?.textContent === "C"));
    no("the project just open is not among the recent", $(".pj-find .pj-find-head").textContent === "Recent");
    type("road go"); await wait();
    no("words in another order find nothing: " + labels(), at() === "Go to Roadmap");
    type("go to"); press("ArrowDown"); press("ArrowDown"); const kept = at();
    waits.find((x) => x.text === "road go").ok({ rows: two }); await wait();
    no("an answer to what was typed before is shown", !labels().some((l) => l.startsWith(two[0].key)));
    waits.at(-1).ok({ rows: two }); await wait();
    no("the answer moves the keyboard from " + kept + " to " + at(), at() === kept && labels().some((l) => l.startsWith(two[0].key)));
    type("qq"); press("Enter"); await wait();
    no("Enter did something before anything was found", $(".pj-find"));
    waits.at(-1).ok({ rows: two }); await wait();
    no("what was entered does not open once it is found", !$(".pj-find") && $(".pj-issue"));
    m.go("projects", { place: { kind: "inbox" } }); await wait();
    $("c-header input").value = "o"; $("c-header input").dispatchEvent(new Event("input", { bubbles: true })); $("c-header").dispatchEvent(new CustomEvent("search", { detail: "o" })); await wait();
    no("the header's search does not open the list, with what was typed", $(".pj-pick-find")?.value === "o" && !labels().length);
    waits.at(-1)?.ok({ rows: two }); await wait();
    no("a search does not start with the issues", labels()[0]?.startsWith(two[0].key) && labels().length > 2);
    press("Escape"); await wait(); core.invoke = was;
    return found; })()`);
}

// A project's page is a document: its name, summary and properties are changed
// where they stand, a web page is opened by its title, an update written there
async function document_(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q);
    const key = (k, to) => to.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    const no = (what, ok) => { if (!ok) found.push("project page: " + what + " " + JSON.stringify(window.__sent.at(-1))); };
    const sent = (want) => window.__sent.some((a) => Object.entries(want).every(([k, v]) => JSON.stringify(a[k]) === JSON.stringify(v)));
    m.go("projects", { place: { kind: "project", team: "T", project: "Q" } }); await wait(); window.__sent.length = 0;
    const order = ["h1", ".pj-summary", ".pj-doc-syms", ".pj-resources", ".pj-desc", ".pj-miles", ".pj-updates", ".pj-project-issues"].filter((q) => q !== ".pj-miles" || innerWidth < 1200).map((q) => $(".pj-doc " + q)?.getBoundingClientRect().top ?? NaN);
    no("is not in its order: " + order, order.every((t, i) => !i || t > order[i - 1]));
    const say = (q, t) => { const e = $(q); e.focus(); e.textContent = t; key("Enter", e); };
    say(".pj-doc h1", "The garden"); await wait(); no("the name is not saved", sent({ do: "setProject", field: "name", value: "The garden" }));
    const named = $(".pj-doc h1").textContent; window.__sent.length = 0; say(".pj-doc h1", " "); await wait(); no("an empty name is taken", $(".pj-doc h1").textContent === named && !window.__sent.length);
    say(".pj-summary", "Green by June"); await wait(); no("the summary is not saved", sent({ do: "setProject", field: "summary", value: "Green by June" }));
    const e = $(".pj-summary"); was = e.textContent; window.__sent.length = 0; e.focus(); e.textContent = "x"; key("Escape", e); no("Esc keeps what was typed", $(".pj-summary").textContent === was && !window.__sent.length);
    { const b = $(".pj-doc-syms [data-prop=Members]"); no("the members are not shown by their faces and named", b.querySelector(".pj-avatar") && !b.textContent.includes("member") && b.title.includes("Ann")); }
    { const bar = $(".pj-project .pj-bar"), kids = [...bar.children].map((x) => x.getBoundingClientRect()).filter((x) => x.width); no("the bar of a project's page is more than one line", Math.max(...kids.map((x) => x.top)) < Math.min(...kids.map((x) => x.bottom))); }
    { const g = $(".pj-doc-syms [data-prop=Health]"); no("the head does not say how the project goes", g?.textContent.includes("On track")); g?.click(); await wait(); no("a press on it does not begin an update", document.activeElement.closest(".pj-update-new")); document.activeElement.blur(); }
    for (const [name, digit, want] of [["State", "4", { field: "state", value: "completed" }], ["Lead", "0", { field: "lead", value: null }], ["Members", "1", { field: "member:ann", value: false }], ["Target", "0", { field: "target", value: null }]]) {
      const b = $('.pj-doc-syms [data-prop="' + name + '"]'); no(name + " is called " + b?.ariaLabel, b?.ariaLabel.startsWith(name + ": ") && b.title);
      b.click(); await wait(); key(digit, $(".c-picker input")); await wait(); no(name + " is not set", sent(want));
      if ($(".c-picker")) key("Escape", $(".c-picker input")); await wait();
    }
    document.querySelector('.pj-linkchip[data-kind="web"] .open').click(); no("a web page does not open", sent({ do: "openSite", url: "https://example.com/plan" }));
    const add = async () => { $(".pj-resources .pj-addline button").click(); await wait(); [...document.querySelectorAll(".pj-opt")].find((o) => o.textContent.includes("Web page")).click(); await wait(); };
    await add(); { const [u, t] = document.querySelectorAll(".c-popup input"); u.value = "example.org/a"; t.value = "Paint"; $(".pj-link-icon button").click(); await wait(); [...document.querySelectorAll(".c-picker [role=option]")].find((o) => o.textContent === "Folder").click(); await wait(); $(".c-popup-foot button").click(); } await wait();
    no("a web page is not kept", sent({ do: "resource", project: "Q", url: "https://example.org/a", title: "Paint", icon: "folder" }) && !$(".c-veil"));
    // a page, a file or a photo: found as it is typed, and called by its last name
    { const o = () => [...document.querySelectorAll(".pj-opt")]; $(".pj-resources .pj-addline button").click(); await wait(); o().find((x) => x.textContent.includes("Page, file or photo")).click(); await wait(); no("not offered: " + o().length, o().length === 3);
      const f = $(".pj-pick-find"); f.value = "zebra"; f.dispatchEvent(new Event("input")); await wait(); no("a word nothing has says nothing", !o().length && $(".pj-pick").textContent === "Nothing found");
      f.value = "deed"; f.dispatchEvent(new Event("input")); await wait(); no("it is not found by what is typed", sent({ do: "library", text: "deed" }) && o().length === 1); o()[0].click();
      const c = $('.pj-linkchip[data-kind="file"]'); no("a file is not linked, or not by its name", sent({ do: "link", from: { on: "project", id: "Q" }, to: { kind: "file", file: "7:1", photo: false } }) && c?.textContent.includes("deed.pdf") && !c.textContent.includes("Papers")); await wait(); }
    const box = () => $(".pj-update-new .etext").text.me; box().focus(); document.execCommand("insertText", false, "Dug over");
    $(".pj-update-new [data-prop=Health]").click(); await wait(); key("3", $(".c-picker input")); await wait();
    no("half an update is lost with its health", box().value === "Dug over" && $(".pj-update-new [data-prop=Health]").ariaLabel === "Health: Off track");
    $(".pj-update-new c-button button").click(); await wait(); no("the update is not posted", sent({ do: "postUpdate", project: "Q", health: "offTrack", text: "Dug over" }) && !box().value); await wait();
    // the project kept for new ones to start from: a name there is already is replaced, and said so
    { $(".pj-project-more button").click(); await wait(); [...document.querySelectorAll(".c-menu button")].find((b) => b.textContent.includes("Save as template"))?.click(); await wait();
      const n = $(".c-popup input"), b = () => $(".c-popup-foot c-button"); no("a template is not named after its project", n?.value && b().textContent.trim() === "Save template");
      n.value = "a move"; n.dispatchEvent(new Event("input", { bubbles: true })); await wait(); no("it is not said that one is replaced: " + b().textContent, b().textContent.trim() === "Replace template");
      b().querySelector("button").click(); await wait(); no("the template is not saved", sent({ do: "projectTemplate", team: "T", name: "a move", id: "pt", project: "Q" }) && !$(".c-popup")); }
    // one changed where it stands, answered, and taken away
    { const u = (id) => $('.pj-update[data-id="' + id + '"]'), put = (q, words) => { const t = $(q + " .etext").text.me; t.focus(); t.select?.(); document.execCommand("selectAll"); document.execCommand("insertText", false, words); }, press = (q) => $(q + " button").click();
      no("another's update can be changed", !u("v").querySelector(".pj-edit") && u("v").querySelector(".pj-drop-it")); { const tops = [...u("u").querySelectorAll(":scope > .who > c-iconbutton")].map((x) => Math.round(x.getBoundingClientRect().top)); no("an update's buttons are not on one line: " + tops, tops.length === 4 && new Set(tops).size === 1); }
      no("it is not said that one was changed", u("u").textContent.includes("edited"));
      { const own = () => u("u").querySelector(":scope > .pj-reacts button"); no("a reaction to an update is not shown", own()?.title === "Bo" && own().ariaPressed === "false"); own().click(); await wait();
        no("a reaction to an update is not given", sent({ do: "react", update: "u", id: "u", emoji: "🎉", on: true }) && own().ariaPressed === "true"); await wait();
        const chip = () => u("u").querySelector('.pj-comment[data-id="a"] > .pj-reacts button'); chip().click(); await wait(); no("a reaction to an answer is not taken back", sent({ do: "react", update: "u", id: "a", emoji: "👍", on: false }) && !chip()); await wait();
        u("v").querySelector(":scope > .who .pj-react button").click(); await wait(); no("no emoji can be chosen for an update", $(".icopick"));
        // the page drawn anew under it, as another device's change does: Esc closes it, and nothing else
        const was = u("v"), anew = async () => { (await import("./screens/projects/projects.js")).screens.projects.changed(["projects"]); await wait(); }, find = () => u("v").querySelector(":scope > .who .pj-react");
        key("ArrowDown", document.activeElement); await anew(); no("the page is not drawn anew", !was.isConnected && $(".icopick") && document.activeElement.matches(".ico"));
        document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await wait(); no("Esc does not close the emoji alone", !$(".icopick") && $(".pj-doc"));
        // drawn anew while the emoji are on their way: they open at the button that is there now
        const gone = was.querySelector(":scope > .who .pj-react"); await (await import("./shared/emoji/picker.js")).pickEmoji({ anchor: gone, find, used: () => [], choose: () => {} }); await wait(); no("no emoji open once the page was drawn anew", $(".icopick"));
        document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await wait(); }
      u("u").querySelector(".who > .pj-edit button").click(); await wait(); no("a change does not begin with what it says", $('.pj-update[data-id="u"] .pj-update-new .etext').text.me.value === "On the way");
      put('.pj-update[data-id="u"] .pj-update-new', "Half way"); u("u").querySelector("[data-prop=Health]").click(); await wait(); key("2", $(".c-picker input")); await wait();
      no("half a change is lost with its health", $('.pj-update[data-id="u"] .pj-update-new .etext').text.me.value === "Half way");
      [...u("u").querySelectorAll(".pj-update-new .foot c-button")].at(-1).querySelector("button").click(); await wait(); no("the change is not saved", sent({ do: "editUpdate", id: "u", health: "atRisk", text: "Half way" }) && !u("u").querySelector(".pj-update-new"));
      u("u").querySelector(".who > .pj-edit button").click(); await wait(); key("Escape", $('.pj-update[data-id="u"] .pj-update-new .etext')); await wait(); no("Esc does not leave a change", !u("u").querySelector(".pj-update-new"));
      u("v").querySelector(".pj-answer button").click(); await wait(); put('.pj-update[data-id="v"] .pj-comment-box', "How late?"); [...u("v").querySelectorAll(".pj-comment-box .foot c-button")].at(-1).querySelector("button").click(); await wait();
      no("an answer is not sent", sent({ do: "answerUpdate", id: "v", text: "How late?" }) && !u("v").querySelector(".pj-comment-box"));
      const mine = () => u("u").querySelector('.pj-comment[data-id="b"]'); no("another's answer can be changed", !u("u").querySelector('.pj-comment[data-id="a"] .pj-edit'));
      mine().querySelector(".pj-edit button").click(); await wait(); put('.pj-comment[data-id="b"]', "Tuesday"); [...mine().querySelectorAll(".pj-comment-box c-button")].at(-1).querySelector("button").click(); await wait(); no("an answer is not changed", sent({ do: "editComment", update: "u", id: "b", text: "Tuesday" }));
      mine().querySelector(".pj-drop-it button").click(); await wait(); no("an answer is not taken away", sent({ do: "deleteComment", update: "u", id: "b" })); await wait();
      u("v").querySelector(".pj-drop-it button").click(); await wait(); no("an update is not taken away", sent({ do: "deleteUpdate", id: "v" })); }
    return found; })()`);
}
// How a list is shown is behind one symbol: Shift V opens it, what is set there
// shows behind it while it stays open, and it is in the window on a phone too
async function displayed(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await wait();
    no("the bar has a list of its own", !$(".pj-bar select"));
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "V", bubbles: true })); await wait();
    const g = $('.pj-display-body [data-choice="Group"]'); if (!g) return [...found, "Shift V opens nothing"];
    const group = async (name) => { g.click(); await wait(); [...document.querySelectorAll(".c-picker [role=option]")].find((o) => o.textContent.startsWith(name))?.click(); await wait(); };
    const r = $(".c-popover").getBoundingClientRect(); no("it is not in the window", r.left >= 0 && r.right <= innerWidth);
    await group("Assignee"); no("the panel goes with the list it opened", $(".c-popover") && !$(".c-picker") && g.textContent === "Assignee");
    no("the group is not asked for", window.__sent.some((a) => a.do === "list" && a.group === "assignee"));
    no("a property in Display has no symbol", [...document.querySelectorAll(".pj-shown button")].every((b) => b.querySelector(".icon")));
    const chip = [...document.querySelectorAll(".pj-shown button")].find((b) => b.textContent === "Priority"); chip.click(); await wait();
    no("what a row has does not change", $(".c-popover") && chip.ariaPressed === "false" && getComputedStyle($(".pj-row .prio")).visibility === "hidden");
    chip.click(); await group("Status");
    $(".pj-display button").click(); await wait(); no("the symbol does not shut it", !$(".c-popover"));
    // F: the filter's list beside its symbol, a symbol on every line, then the
    // values, picked one after the other while the page behind is drawn anew
    const press = (k, at = document) => at.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })), list = () => $(".c-picker"), lines = () => [...document.querySelectorAll(".c-picker [role=option]")];
    const marked = () => lines().every((o) => [...o.children].some((c) => c.matches(".icon, .pj-avatar, .pj-swatch")));
    document.activeElement?.blur(); press("f"); await wait();
    no("F opens no list, or over the whole page", list()?.ariaLabel === "Filter by" && !$(".c-veil") && list().getBoundingClientRect().right <= innerWidth); no("a line of the filter has no symbol", lines().length > 5 && marked());
    press("Enter", $(".c-picker input")); await wait(); no("a status has no symbol", list()?.ariaLabel === "Status" && marked());
    for (const n of ["Todo", "Done"]) { lines().find((o) => o.textContent.includes(n)).click(); await wait(); }
    no("two values are not picked in one go", list() && $(".pj-by")?.textContent === "StatusisTodo or Done"); press("Escape", $(".c-picker input")); await wait();
    $(".pj-by .v").click(); await wait(); no("the values pressed do not open their list", list()?.ariaLabel === "Status" && document.querySelectorAll(".c-picker [aria-selected=true]").length === 2);
    press("Escape", $(".c-picker input")); await wait(); $(".pj-chips-clear button").click(); await wait(); no("the filter is not cleared", !$(".pj-chips"));
    // Find: a symbol on every line; a related issue shows its status; time is logged on an issue picked by its symbol
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "k", ctrlKey: true, bubbles: true })); await wait(); const all = [...document.querySelectorAll(".pj-find .pj-opt")];
    no("a line of Find has no symbol", all.length > 15 && all.every((o) => o.querySelector(".icon, .pj-avatar"))); $(".c-popup-x").click(); await wait();
    m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait(); no("a related issue shows no status", $(".pj-rel .pj-link .pj-dot"));
    m.go("projects", { place: { kind: "time", team: "T" } }); await wait(); [...document.querySelectorAll(".pj-tm c-button button")].find((b) => b.textContent === "Log time").click(); await wait();
    no("time asks with a browser's list", $('.c-popup [data-choice="Issue"] .pj-dot') && !$(".c-popup select")); $('.c-popup [data-choice="Issue"]').click(); await wait();
    const second = lines()[1], said = second?.querySelector(".pick-words").textContent; second?.click(); await wait(); no("the issue picked is not shown", said && $('.c-popup [data-choice="Issue"]')?.textContent === said); $(".c-popup-x").click(); await wait();
    m.go("projects", { place: { kind: "project", team: "T", project: "Q" } }); await wait(); { const r = $(".pj-pull"), at = (e) => e?.getBoundingClientRect(), [i, n, b] = [...(r?.children ?? [])].map(at);
      no("a pull request of a project is not one line", r && i.width <= 16 && n.left - i.right < 24 && b.top < n.bottom && b.width < 140 && at(r).height < 48); }
    // A text: a link has a symbol and no "https://", an issue's key its status and title; the line written in is as it is kept, and what is saved is what was written
    window.__said = "See [the plan](https://example.com/plan) and https://github.com/a/b/pull/12, it waits for HM-3 not XX-3 or \\x60HM-3\\x60"; m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait(); const line = $(".pj-desc .txt"), webs = () => [...line.querySelectorAll(".pj-web")], shows = (e) => Boolean(e?.getClientRects().length);
    no("a link in a text has no symbol", webs().length === 2 && webs().every((a) => shows(a.querySelector(".icon"))) && webs()[1].querySelector(".i-pull") && !shows(webs()[1].querySelector(".scheme")));
    no("an issue in a text is not shown by its status and title", line.querySelectorAll(".pj-named").length === 1 && line.querySelector(".pj-named .pj-dot") && line.querySelector(".pj-named").title);
    no("code in a line has no ground of its own", line.querySelector("code") && getComputedStyle(line.querySelector("code")).backgroundColor !== "rgba(0, 0, 0, 0)");
    line.focus(); await wait(); no("the line written in is not as it is kept", shows(webs()[1].querySelector(".scheme")) && !shows(webs()[0].querySelector(".icon")) && !shows(line.querySelector(".pj-named .icon")));
    window.__sent.length = 0; getSelection().selectAllChildren(line); getSelection().collapseToEnd(); document.execCommand("insertText", false, " now"); await wait(); line.blur(); await wait();
    no("a text saved is not what was written: " + JSON.stringify(window.__sent.find((a) => a.field === "description")?.value), window.__sent.some((a) => a.do === "set" && a.field === "description" && a.value === window.__said + " now"));
    no("a line left has no symbols again", shows($(".pj-desc .pj-web .icon")) && $(".pj-desc .pj-named .pj-dot"));
    m.go("projects", { place: { kind: "project", team: "T", project: "Q" } }); await wait(); const named = $(".pj-update .pj-named.known"); no("an issue in an update is not shown, or not reached by keyboard", named?.tabIndex === 0 && named.role === "link");
    $(".pj-linkchip .x").click(); await wait(); no("a resource's symbol does not offer Change and Remove", [...document.querySelectorAll(".c-menu button")].map((b) => b.textContent).join() === "Change,Remove"); document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await wait();
    getSelection().removeAllRanges(); named?.click(); await wait(); no("an issue in a text does not open", $(".pj-issue")); delete window.__said;
    // the keys where no list is: a calendar's and a chart's issues, the inbox; Caps Lock; Ctrl K over a menu and pressed again; a comment keeps its letters
    { const press = async (k, more = {}) => { document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more })); await wait(); }, menu = () => $(".c-picker")?.ariaLabel, to = async (place) => { m.go("projects", { place }); await wait(); document.activeElement?.blur?.(); };
      await to({ kind: "list", team: "T", scope: "" }); await press("S", { modifierCapsLock: true }); no("S with Caps Lock on opens nothing", menu() === "Status"); await press("k", { ctrlKey: true }); await wait(); no("Ctrl K over a menu is not Find", !menu() && $(".c-veil .pj-find")); await press("k", { metaKey: true }); no("Ctrl K again leaves Find", !$(".c-veil"));
      await press("c"); await press("k", { ctrlKey: true }); no("Ctrl K takes a new issue away", $(".pj-create") && !$(".pj-find")); await press("Escape"); no("Esc leaves New issue open", !$(".c-veil"));
      $('.pj-layout button:nth-of-type(3)').click(); await wait(); await press("ArrowDown"); const day = document.activeElement; no("an arrow goes to no issue of the calendar", day.matches(".pj-day-issue"));
      for (const [k, name] of [["s", "Status"], ["p", "Priority"], ["a", "Assignee"], ["l", "Labels"]]) { await press(k); no(k + " sets nothing in the calendar", menu() === name); await press("Escape"); no("Esc does not go back to the calendar's issue after " + k, !menu() && document.activeElement.dataset.id === day.dataset.id); }
      day.isConnected ? day.click() : document.activeElement.click(); await wait(); no("a day's issue does not open", $(".pj-issue")); document.activeElement?.blur?.(); await press("Escape"); await wait(); no("Esc from an issue is not back at it in the calendar", $(".pj-cal") && document.activeElement.dataset.id === day.dataset.id);
      $('.pj-layout button').click(); await wait(); await to({ kind: "gantt", team: "T" }); await press("ArrowDown"); await press("s"); no("s sets nothing in the Gantt chart", menu() === "Status"); await press("Escape");
      await to({ kind: "inbox" }); await press("ArrowDown"); no("an arrow in the inbox opens nothing", $(".pj-issue") && (innerWidth < 900 || $(".pj-note-row.on"))); await press("Escape"); no("Esc does not go back to the inbox", $(".pj-title")?.textContent === "Inbox");
      await to({ kind: "issue", id: "i2" }); const said = $(".pj-comment-in .txt"); said.focus(); for (const k of ["s", "c", "x", "ArrowDown"]) await press(k); no("a key in a comment is taken for the page's", !menu() && !$(".c-veil") && $(".pj-issue") && document.activeElement === said); said.blur(); }
    // the find field: a symbol, a field once it is pressed, also while issues are picked in a narrow window
    { m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); const f = $(".pj-filter"), wide = () => f.getBoundingClientRect().width; no("the find field is no symbol", wide() === 32 && getComputedStyle(f).backgroundImage.includes("search.svg") && f.title); f.focus(); await wait(); no("the find field is too small to write in", wide() >= 200); f.blur(); f.value = "door"; no("the find field hides what it finds by", wide() >= 200); f.value = ""; const c = $(".pj-row .cycle, .pj-card .cycle"); no("a row says Cycle in words", !c || (c.textContent === "2" && c.title === "Cycle: Cycle 2")); }
    if (innerWidth > 860 && innerWidth <= 1000) { m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); $(".pj-row .pj-pick-box").click(); await wait(); const f = $(".pj-filter"), wide = () => f.getBoundingClientRect().width; no("the find field goes away", wide() === 32 && getComputedStyle(f).backgroundImage.includes("search.svg")); f.focus(); await wait(); no("the find field stays a symbol when it is written in", wide() >= 60); f.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true })); await wait(); }
    // the parts of a team's issues a press away, shown as the list was; the bar on one line; the layouts symbols with their names
    { const all = (q) => [...document.querySelectorAll(q)]; m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); const part = async (word) => { all(".pj-which button").find((b) => b.textContent === word).click(); await wait(); }, layout = async (word) => { all(".pj-layout button").find((b) => b.textContent === word).click(); await wait(); }, keys = () => all(".pj-list:not(.away) .pj-row, .pj-board:not(.away) .pj-card").map((r) => r.dataset.id).sort().join();
      no("a layout is a word", all(".pj-layout button").every((b) => b.title && b.querySelector(".icon") && b.getBoundingClientRect().width < 40));
      if (innerWidth > 720) no("the list's bar takes two lines", $(".pj-bar").getBoundingClientRect().height < 70);
      const whole = keys(); await layout("Board"); await part("Active"); no("Active is not the board it was pressed on", $(".pj-board:not(.away)") && keys() === whole && $(".pj-which [aria-selected=true]").textContent === "Active");
      no("the sidebar loses the place in a part of the issues", $(".pj-nav-item.on")?.textContent === "Issues");
      await part("Backlog"); no("Backlog shows what is begun", keys() === ""); await part("All"); await layout("List"); no("All is not all", keys() === whole); no("what the other parts show stays hidden in the page", all(".pj-main .pj-list, .pj-main .pj-board").length <= 2); }
    // a group folds to its head and opens again, by a press or T, and the arrows pass it by
    { const list = () => $(".pj-list:not(.away)"), head = (w) => [...list().querySelectorAll(".pj-group")].find((g) => g.querySelector(".name").textContent === w), rows = () => list().querySelectorAll(".pj-row").length, press = async (k) => { document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); await wait(); };
      m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); const had = rows(), todo = Number(head("Todo").querySelector(".n").textContent);
      head("Todo").click(); await wait(); no("a press on a group's head does not fold it", rows() === had - todo && head("Todo").querySelector(".pj-fold").ariaExpanded === "false" && head("Todo").querySelector(".n").textContent === String(todo));
      no("the keyboard is not at the folded group", document.activeElement === head("Todo").querySelector(".pj-fold")); await press("t"); no("T does not unfold it", rows() === had);
      document.activeElement.blur(); await press("ArrowDown"); const g = list().querySelector(".cursor").dataset.of; await press("t"); no("T folds no group", rows() < had && ![...list().querySelectorAll(".pj-row")].some((r) => r.dataset.of === g)); await press("t");
      head("Todo").querySelector(".pj-add").click(); await wait(); no("a group's + folds it", rows() === had && $(".pj-create")); $(".c-popup-x").click(); await wait(); }
    // an issue's menus: every line with a symbol, in the window; its key, a list of keys and another like it
    { const list = () => $(".pj-list:not(.away)"), took = [], was = Object.getOwnPropertyDescriptor(navigator, "clipboard"); Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: async (t) => { took.push(t); } } });
      const menu = async (row) => { row.dispatchEvent(new MouseEvent("contextmenu", { button: 2, clientX: innerWidth / 2, clientY: 300, bubbles: true, cancelable: true })); await wait(); }, line = async (w) => { [...document.querySelectorAll(".c-menu button")].find((b) => b.querySelector(".words").textContent === w)?.click(); await wait(); }, press = async (k, o = {}) => { document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...o })); await wait(); };
      m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); const row = list().querySelector('.pj-row[data-id="i2"]'); await menu(row);
      const box = $(".c-menu")?.getBoundingClientRect(); no("a line of an issue's menu has no symbol", box && [...document.querySelectorAll(".c-menu button")].every((b) => b.querySelector(".icon"))); no("an issue's menu leaves the window", box && box.top >= 0 && box.bottom <= innerHeight + 1);
      await line("Copy key"); no("its key is not copied", took.at(-1) === "HM-2");
      await menu(list().querySelector('.pj-row[data-id="i2"]')); await line("Make a copy"); no("a copy is not filled in as the issue is", $(".pj-in-title")?.value === row.querySelector(".title").textContent && $(".pj-create [data-prop=Status]")?.ariaLabel.includes("In progress") && $(".pj-create [data-prop=Priority]")); $(".c-popup-x").click(); await wait();
      await press("c"); no("a copy that was not made comes back in a new issue", $(".pj-in-title")?.value === ""); $(".c-popup-x").click(); await wait();
      list().querySelector('.pj-row[data-id="i1"] .pj-pick-box').click(); list().querySelector('.pj-row[data-id="i3"] .pj-pick-box').click(); await wait(); await press(".", { ctrlKey: true }); no("picked issues are not copied as a list", /^- HM-1 .+\\n- HM-3 .+$/.test(took.at(-1))); await press("Escape");
      m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait(); $(".pj-issue-more button").click(); await wait(); no("an issue's page cannot delete it", [...document.querySelectorAll(".c-menu button")].some((b) => b.textContent.includes("Delete"))); await line("Copy key"); no("its page copies no key", took.at(-1) === "HM-2");
      if (was) Object.defineProperty(navigator, "clipboard", was); else delete navigator.clipboard; }
    // sub-issues written one after another under their parent, or pasted, one a line
    { m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait(); const rows = () => document.querySelectorAll(".pj-kids .pj-row").length, field = () => $(".pj-sub-in"), press = async (k) => { document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); }, had = rows();
      $(".pj-kids .pj-addline button").click(); await wait(); no("a sub-issue is not written where it stands", field() && document.activeElement === field());
      field().value = "Oil the hinge"; field().dispatchEvent(new Event("input", { bubbles: true })); await press("Enter"); no("a sub-issue is not there at once", rows() === had + 1 && [...document.querySelectorAll(".pj-kids .title")].at(-1).textContent === "Oil the hinge");
      await wait(); no("the next cannot be begun", document.activeElement === field() && field().value === ""); field().value = "Tighten"; field().dispatchEvent(new Event("input", { bubbles: true })); await wait(); no("what is being written is lost as the page is drawn", field()?.value === "Tighten" && document.activeElement === field());
      const now = rows(), d = new DataTransfer(); d.setData("text/plain", "- [ ] Sand it\\n2. Prime it\\n\\n* Paint it"); field().dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true }));
      no("pasted lines do not make one each", rows() === now + 3 && [...document.querySelectorAll(".pj-kids .title")].slice(-3).map((t) => t.textContent).join() === "Sand it,Prime it,Paint it"); await wait();
      const r = $(".pj-sub-new").getBoundingClientRect(); no("the line for a sub-issue leaves the page", r.left >= 0 && r.right <= innerWidth); await press("Escape"); await wait(); no("Esc does not end it, or leaves the page", !field() && $(".pj-issue")); }
    // a saved view: its name changed alone, and what is shown otherwise saved or put back
    { window.__views = [{ id: "v1", name: "Mine to do", mine: true, filter: "", group: "status", swimlane: "", order: "manual", layout: "list", hide: [] }]; window.__sent = []; const sent = () => window.__sent.filter((a) => a.do === "saveView"), oneLine = () => { const t = [...$(".pj-bar").children].map((x) => x.getBoundingClientRect()).filter((r) => r.width); return Math.max(...t.map((r) => r.top)) < Math.min(...t.map((r) => r.bottom)); };
      m.go("projects"); await wait(); m.go("projects", { place: { kind: "list", team: "T", scope: "", view: "v1" } }); await wait(); no("a view as it is saved says it is changed", !$(".pj-view-changed") && $(".pj-view-more"));
      $(".pj-layout button:nth-child(2)").click(); await wait(); no("a view shown otherwise does not say so", $(".pj-view-changed")); no("the bar of a changed view takes more than a line", innerWidth < 900 || oneLine());
      $(".pj-view-back button").click(); await wait(); no("a view is not put back", !$(".pj-view-changed") && $(".pj-list:not(.away) .pj-row") && !sent().length);
      $(".pj-layout button:nth-child(2)").click(); await wait(); $(".pj-view-more button").click(); await wait(); [...document.querySelectorAll(".c-menu button")].find((b) => b.textContent === "Rename").click(); await wait(); $(".c-veil input").value = "To do"; [...document.querySelectorAll(".c-veil c-button button")].find((b) => b.textContent === "Rename").click(); await wait();
      no("a view renamed is saved as it is shown", sent().at(-1)?.name === "To do" && sent().at(-1).layout === "list" && sent().at(-1).mine === true && $(".pj-view-changed"));
      $(".pj-view-save button").click(); await wait(); no("a view is not saved as it is shown", sent().at(-1)?.layout === "board" && sent().at(-1).id === "v1" && !$(".pj-view-changed")); delete window.__views; m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); }
    // a cycle's page says how it goes, and shows one person's part
    { m.go("projects", { place: { kind: "list", team: "T", scope: "cycle:c2" } }); await wait(); const h = $(".pj-cycle-head"), within = () => [...h.querySelectorAll(".who button, .pj-progress")].every((x) => x.getBoundingClientRect().right <= innerWidth), who = () => [...document.querySelectorAll(".pj-cycle-head .who button")];
      no("a cycle's page does not say how it goes", h?.querySelector(".left")?.textContent === "1 day left" && h.querySelector(".pj-progress").title === "2 of 6 done" && who().length === 3);
      no("what a cycle's page says takes more than a line", innerWidth < 721 || h.getBoundingClientRect().height < 60); no("a part of what it says is out of sight", within()); no("the cycle after the last can be gone to", h.querySelectorAll("c-iconbutton")[1].disabled && !h.querySelectorAll("c-iconbutton")[0].disabled);
      who()[2].click(); await wait(); no("a press does not show what nobody has", $(".pj-chips")?.textContent.includes("No assignee") && who()[2].ariaPressed === "true"); who()[2].click(); await wait(); no("a second press does not show all again", !$(".pj-chips") && who()[2].ariaPressed === "false");
      $(".pj-cycle-head c-iconbutton button").click(); await wait(); no("the cycle before is not gone to", $(".pj-title").textContent.endsWith("Cycle 1") && $(".pj-cycle-head .left").textContent === "Ended"); }
    // triage by the digit keys: at a row, and nowhere else
    { const press = async (k) => { document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); await wait(); }, shut = async () => { $(".c-popup-x")?.click(); await wait(); };
      m.go("projects", { place: { kind: "list", team: "T", scope: "triage" } }); await wait(); document.activeElement.blur(); window.__sent = [];
      await press("1"); no("1 does not ask what to accept it to", $(".c-veil")?.textContent.includes("Accept to")); await shut(); await press("2"); no("2 does not ask why it is declined", $(".c-veil")?.textContent.includes("Decline HM-")); await shut();
      await press("4"); no("4 does not snooze it", window.__sent.some((a) => a.do === "triage" && a.action === "snooze")); no("a triage symbol does not name its key", [...document.querySelectorAll(".pj-row.cursor .acts button")].every((b, i) => b.dataset.tip === b.ariaLabel && b.dataset.keys === String(i + 1) && b.ariaKeyShortcuts === String(i + 1)));
      m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait(); window.__sent = []; await press("1"); no("a digit does something outside triage", !$(".c-veil") && !window.__sent.length); }
    // a team's projects by how far they are, each group folding to its head
    { m.go("projects", { place: { kind: "projects", team: "T" } }); await wait(); const rows = () => document.querySelectorAll(".pj-project-row").length, heads = () => [...document.querySelectorAll(".pj-projects .pj-group")], had = rows();
      no("projects are not counted by how far they are", heads().length && heads().reduce((n, h) => n + Number(h.querySelector(".n").textContent), 0) === had && heads().every((h) => h.querySelector(".icon, svg") && h.querySelector(".name").textContent));
      const n = Number(heads()[0].querySelector(".n").textContent); heads()[0].click(); await wait(); no("a group of projects does not fold", rows() === had - n && document.activeElement === heads()[0].querySelector(".pj-fold")); document.activeElement.click(); await wait(); no("a group of projects does not open again", rows() === had); }
    // Settings: what a thing of a list has done to it is a symbol, a label wears its colour, and taking one away asks first
    m.go("projects", { place: { kind: "settings", team: "T" } }); await wait(); const things = [...document.querySelectorAll(".pj-settings .pj-item")], home1 = things.find((x) => x.querySelector(".title").textContent === "home");
    no("a thing in settings has words for buttons", things.length > 3 && things.every((x) => !x.querySelector("button")?.textContent) && !$(".pj-settings c-row") && !$('.pj-settings .pj-set-row c-button:not(.pj-addline)'));
    no("a label in settings does not wear its colour", home1?.querySelector(".pj-swatch")); window.__sent.length = 0; home1.querySelector("[aria-label^=Remove]").click(); await wait();
    no("a label goes without being asked", !window.__sent.length && $(".c-popup-text")?.textContent.includes("every issue")); document.querySelector(".c-popup-foot .danger").click(); await wait(); no("a label is not taken away", window.__sent.some((a) => a.do === "setTeam" && a.field === "removeLabel") && !$(".c-popup"));
    [...document.querySelectorAll(".pj-settings .pj-addline button")].find((b) => b.textContent === "New label").click(); await wait(); window.__sent.length = 0; { const f = $(".c-popup input"); f.value = "roof"; f.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); } await wait();
    { const press = (q, w) => [...document.querySelectorAll(q)].find((b) => b.textContent.trim() === w || b.ariaLabel === w), menu = async (w, l) => { press(".pj-status-set button", w).click(); await wait(); const b = press(".c-menu button", l); if (b) b.click(); await wait(); return b; }, last = () => window.__sent.at(-1) ?? {}, had = window.__sent.length;
      press(".pj-settings .pj-item button", "Change " + document.querySelector(".pj-settings .pj-item:has(.pj-swatch) .title").textContent).click(); await wait(); no("a label's colour is not shown as it is", document.querySelectorAll(".pj-colour").length >= 10 && document.querySelectorAll(".pj-colour[aria-checked=true]").length === 1);
      press(".pj-colour", "Teal").click(); press(".c-popup-foot button", "Save").click(); await wait(); no("a label's colour is not changed", last().field === "labelColor" && last().value === "#0F766E" && window.__sent.filter((a) => a.field === "labelName").length === 0);
      await menu("Change Todo", "Rename"); $(".c-popup input").value = "To do"; press(".c-popup-foot button", "Rename").click(); await wait(); no("a status is not renamed", last().field === "statusName" && last().value === "To do");
      press(".pj-settings .pj-addline button", "New status").click(); await wait(); $(".c-popup input").value = "Waiting"; press(".c-popup-foot button", "Add").click(); await wait(); no("a status is not added", last().field === "addStatus" && last().kind === "started" && last().value === "Waiting"); window.__sent.length = had; }
    no("a new label is not made by Enter", window.__sent.some((a) => a.do === "addLabel" && a.name === "roof") && !$(".c-popup"));
    // Settings: no list of the browser's own, one picked is sent and shown
    for (const place of [{ kind: "settings" }, { kind: "settings", team: "T" }]) { m.go("projects", { place }); await wait(); no("settings have a browser's list", $("[data-choice]") && !$(".pj-settings-page select")); }
    window.__sent.length = 0; const size = $('[data-choice="Estimates"]'); size.click(); await wait(); lines().find((o) => o.textContent.startsWith("Hours")).click(); await wait();
    no("what is picked in settings is not sent", window.__sent.some((a) => a.do === "setTeam" && a.field === "estimates" && a.value === "hours"));
    const add = (label) => [...document.querySelectorAll(".pj-settings .pj-addline button")].find((b) => b.textContent === label).click();
    no("settings have a form standing open", !$(".pj-settings :is(.pj-rec, input[type=date])")); add("New recurring issue"); await wait(); const every = $('.c-popup [data-choice="Repeats"]'); every.click(); await wait(); lines().at(-1).click(); await wait(); no("a day of the month asks for a weekday", $('[data-choice="Weekday"]').hidden); $(".c-popup-x").click(); await wait();
    add("New field"); await wait(); no("a text field asks for options", $('.c-popup [data-choice="Kind"]').textContent === "Text" && [...document.querySelectorAll(".c-popup c-field")].filter((f) => !f.hidden).length === 1); $(".c-popup-x").click(); await wait();
    add("Holiday"); await wait(); $(".c-popup input[type=date]").value = "2027-01-06"; $(".c-popup input[type=date]").dispatchEvent(new Event("input", { bubbles: true })); $(".c-popup-foot button").click(); await wait(); no("a holiday is not sent", window.__sent.some((a) => a.do === "setCalendar" && a.holidays?.includes("2027-01-06")));
    return found; })()`);
}
// The inbox and the issue open beside it: J and K go on through the inbox, what
// is opened is read, and Backspace archives it and opens the next
async function beside(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    const key = async (k) => { document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); await wait(); };
    const seen = (q) => Boolean($(q)?.getClientRects().length), sent = (action, ids) => window.__sent.some((a) => a.do === "note" && a.action === action && a.ids.join() === ids), wide = ${width} > 1000;
    const note = (id, issue, what) => ({ id, issue, key: "HM-9", title: "Hang the lamp", kind: what, teamName: "House", what, detail: "", byName: "Bo", at: Date.now() / 1000 - 9, read: false, status: { name: "In progress", kind: "started" } });
    window.__more = [note("a", "i9", "assigned"), note("b", "i9", "mentioned")];
    m.go("projects", { place: { kind: "inbox" } }); await wait();
    no("an issue has a row for each thing said of it", document.querySelectorAll('.pj-note-row[title*="HM-9"]').length === 1 && $('.pj-note-row[data-note="a"] .more')?.textContent === "2");
    no("a row does not show how the issue stands", $('.pj-note-row[data-note="a"] .pj-dot.k-started') && $(".pj-due-row .pj-dot"));
    no("the inbox is not one page with the open issue's place", seen(".pj-inbox") && seen(".pj-split-open") === wide && !$(".pj-issue"));
    { const mid = [...$(".pj-inbox > .pj-bar").children].map((e) => e.getBoundingClientRect()).filter((r) => r.width && r.height).map((r) => r.top + r.height / 2); no("the inbox's head takes two lines", Math.max(...mid) - Math.min(...mid) < 12); }
    // filtered as a list is: by what was said, and what is done is done to that
    const pick = async (t) => { const o = [...document.querySelectorAll(".c-picker [role=option]")].find((x) => x.textContent.trim() === t); o?.click(); await wait(); return Boolean(o); };
    await key("f"); no("the inbox has no filter", await pick("Type") && await pick("Mentions")); await key("Escape"); await wait();
    const ids = () => [...document.querySelectorAll(".pj-note-row[data-note]")].map((r) => r.dataset.note).join();
    no("the filter does not keep to mentions", ids() === "b" && !$(".pj-due-row") && $(".pj-by .v")?.textContent === "Mentions");
    no("the inbox's filter is not kept", window.__sent.some((a) => a.do === "shape" && a.place === "inbox" && a.shape.filter === "type:mentioned"));
    $(".pj-inbox .all-read button")?.click(); await wait(); no("all read reads what the filter hides", sent("read", "b"));
    $(".pj-chips-clear button")?.click(); await wait(); no("Clear does not bring all back", ids() === "a,n" && $(".pj-due-row"));
    // the unread first, where one read stays until the inbox is left; the snoozed under their own head
    window.__more.unshift({ ...note("r", "i8", "assigned"), key: "HM-8", read: true }); window.__later = [{ ...note("z", "i7", "assigned"), key: "HM-7", snoozed: Date.now() / 1000 + 9e4 }];
    m.go("projects", { place: { kind: "mine" } }); await wait(); m.go("projects", { place: { kind: "inbox" } }); await wait();
    const rows = () => [...document.querySelectorAll(".pj-note-row[data-note]")].map((r) => r.dataset.note).join(), open = async () => { $(".pj-inbox .pj-display button").click(); await wait(); }, shut = async () => { document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await wait(); };
    no("the newest are not first", rows() === "r,a,n");
    await open(); $(".pj-display-panel [data-choice=Order]")?.click(); await wait(); no("no unread first", await pick("Unread first")); await shut();
    no("the unread are not first", rows() === "a,n,r");
    const read = (on) => window.__more.forEach((n) => { if (n.issue === "i9") n.read = on; });
    read(true); $('.pj-note-row[data-note="a"] .read button')?.click(); await wait(); no("one read goes from under the reader", rows() === "a,n,r" && !$('.pj-note-row[data-note="a"].unread'));
    if (!$(".pj-display-panel")) await open(); $(".pj-display-panel c-toggle button")?.click(); await wait(); await shut();
    no("the snoozed are not shown", rows() === "a,n,r,z"); $('.pj-note-row[data-note="z"] .back button')?.click(); await wait(); no("a snoozed one does not come back", sent("unsnooze", "z"));
    read(false); window.__later = []; window.__more = window.__more.filter((n) => n.id !== "r"); m.go("projects", { place: { kind: "mine" } }); await wait(); m.go("projects", { place: { kind: "inbox" } }); await wait();
    await key("j"); await key("j");
    no("J opens nothing beside the inbox", seen(".pj-issue") && seen(".pj-inbox") === wide && $(".pj-note-row.on"));
    no("what is opened is not read", sent("read", "a,b"));
    if (wide) no("the page scrolls beside what scrolls in it", $(".pj-main").scrollHeight <= $(".pj-main").clientHeight);
    { const c = $(".pj-issue-head > .pj-crumb"), k = $(".pj-issue-head .pj-crumb .key"); no("the key of the open issue is cut", c.scrollWidth <= c.clientWidth && (k ?? c).getBoundingClientRect().right <= c.getBoundingClientRect().right + 1); }
    const at = () => $(".pj-note-row.on")?.dataset.note;
    if (at() === "n") await key("k"); no("K does not go back", at() === "a" || $(".pj-due-row.on"));
    while (at() !== "a" && !found.length) { await key("j"); if (!at()) break; }
    window.__more = []; await key("Backspace");
    no("Backspace does not archive all of the issue", sent("archive", "a,b") && !$('.pj-note-row[data-note="a"]'));
    no("the next is not opened", at() === "n" && seen(".pj-issue"));
    await key("Escape"); no("Esc does not shut the issue", !$(".pj-issue") && seen(".pj-inbox"));
    return found; })()`);
}
// A project's properties open their lists where projects are listed, and the
// rest of the row opens the project; Triage's four answers are symbols, on the
// issue's own page too
async function rowsOfProjects(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    for (const place of [{ kind: "projects", team: "T" }, { kind: "initiatives" }]) {
      m.go("projects", { place }); await wait();
      const row = '.pj-project-row[data-id="P"] ', state = $(row + "[data-prop=State]");
      state?.click(); await wait();
      const paused = [...document.querySelectorAll(".pj-opt, .c-picker [role=option]")].find((o) => o.textContent.includes("Paused"));
      no(place.kind + ": the state opens no list", paused); if (!paused) continue;
      paused.click(); await wait();
      no(place.kind + ": the state is not set where it was opened", window.__sent.some((a) => a.do === "setProject" && a.id === "P" && a.value === "paused") && $(row));
      no(place.kind + ": the lead is not a symbol with a name", $(row + "[data-prop=Lead]")?.ariaLabel.startsWith("Lead: "));
      $(row + ".name").click(); await wait(); no(place.kind + ": the row does not open the project", $(".pj-project"));
    }
    m.go("projects", { place: { kind: "list", team: "T", scope: "triage" } }); await wait();
    const acts = [...document.querySelectorAll(".pj-row .acts")][0]?.querySelectorAll("button") ?? [];
    no("Triage's answers have no names", [...acts].map((b) => b.ariaLabel).join() === "Accept,Decline,Duplicate,Snooze");
    m.go("projects", { place: { kind: "mine" } }); await wait();
    for (const [name, scope] of [["Created", "created"], ["Subscribed", "subscribed"], ["Assigned", "mine"]]) {
      [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === name)?.click(); await wait();
      no("My issues: " + name + " is not asked for", window.__sent.findLast((a) => a.do === "list")?.scope === scope && $(".pj-nav-item.on .label")?.textContent === "My issues");
    }
    no("My issues shows groups of nothing", ![...document.querySelectorAll(".pj-group .n")].some((n) => n.textContent === "0"));
    return found; })()`);
}
// one issue changed: its row is made anew, every other one is left as it is
async function oneRow(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); };
    const rows = () => Object.fromEntries([...document.querySelectorAll(".pj-row")].map((r) => [r.dataset.id, r]));
    const dot = (id) => rows()[id].querySelector(".status").ariaLabel;
    const set = async (word) => { document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: "s", bubbles: true, cancelable: true })); await wait();
      const o = [...document.querySelectorAll("[role=option]")].find((x) => x.textContent.includes(word)); const was = rows(), said = was.i1 && dot("i1"); o?.click(); return { was, said, picked: Boolean(o) }; };
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await wait();
    rows().i1.querySelector(".pj-pick-box").click(); await wait();
    const { was, said, picked } = await set("In progress"), now = rows();
    no("no status to pick", picked); no("the changed row says the old status", dot("i1") !== said && dot("i1").includes("In progress"));
    no("a row that did not change was made anew", now.i2 === was.i2 && now.i3 === was.i3 && now.i1 !== was.i1);
    no("the changed row is not picked any more", now.i1.classList.contains("picked") && now.i1.draggable && now.i1.dataset.g === was.i1.dataset.g);
    document.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await wait();
    return found; })()`);
}
// M relates the issue at hand and Shift P gives it a parent, from the list as
// from its page; what waits for another says so in its row
async function related(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    const key = async (k) => { document.activeElement?.blur(); document.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true })); await wait(); };
    const pick = async (words) => { const o = [...document.querySelectorAll("[role=option]")].find((x) => x.textContent.includes(words)); o?.click(); await wait(); return Boolean(o); };
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await wait();
    no("a blocked issue does not say so", document.querySelectorAll('.pj-row [aria-label="Blocked"]').length === 1);
    await key("m"); no("M has no Blocked by", await pick("Blocked by")); no("no issue to pick", await pick("HM-"));
    const rel = window.__sent.findLast((a) => a.do === "relate"); no("the other one does not block this", rel?.kind === "blocks" && rel.to !== rel.from && rel.from);
    m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait();
    await key("P"); no("Shift P has no issue to pick", await pick("HM-"));
    const set = window.__sent.findLast((a) => a.do === "set"); no("the parent is not set", set?.field === "parent" && set.ids.join() === "i2" && /^i[13]$/.test(set.value));
    return found; })()`);
}
// Gantt and Reports say which project and cycle they are of with a symbol
// that opens its list
async function choosers(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q);
    for (const [kind, name, to] of [["gantt", "Project", "longer than most"], ["reports", "Project", "longer than most"], ["reports", "Cycle", "Cycle 1"]]) {
      m.go("projects", { place: { kind, team: "T" } }); await wait();
      if ($(".pj-bar select")) found.push(kind + " has a list of the browser's own");
      $(".pj-chooser[data-prop=" + name + "]")?.click(); await wait();
      const o = [...document.querySelectorAll("[role=option]")].find((x) => x.textContent.includes(to)); o?.click(); await wait();
      if (!o || !$(".pj-chooser[data-prop=" + name + "]")?.textContent.includes(to)) found.push(kind + ": another " + name + " is not chosen");
    }
    return found; })()`);
}
// "@" in a comment offers the team's people; the one picked stands there by
// their account, and is read by their name
async function named(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait();
    const box = $(".pj-comment-box .etext")?.text.me; if (!box) return ["no comment to write"];
    box.focus(); document.execCommand("insertText", false, "Ask @an"); await wait();
    const list = $(".pj-comment-box .slash"); no("@ offers nobody", list?.textContent.includes("@ann"));
    if (list) { const r = list.getBoundingClientRect(); no("the list of people is not in the window", r.left >= 0 && r.right <= innerWidth); }
    document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true, cancelable: true })); await wait();
    no("the one picked is not named: " + box.value, box.value.trim() === "Ask @ann" && !$(".pj-comment-box .slash"));
    box.value = ""; return found; })()`);
}
// An answer stands inside the comment it answers, and is written there; a
// press on an emoji under a comment gives one's own or takes it back
async function answered(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q);
    m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait();
    const c = () => $('.pj-comment[data-id="c"]'), chip = (e) => [...c().querySelectorAll(":scope > .pj-reacts button")].find((b) => b.textContent.startsWith(e));
    no("the answer is not under its comment", c().querySelector('.pj-answers .pj-comment[data-id="c2"]'));
    chip("👍").click(); await wait();
    no("a reaction is not shown at once: " + chip("👍")?.textContent, chip("👍")?.textContent === "👍2" && chip("👍").ariaPressed === "true");
    chip("🎉").click(); await wait();
    no("the last one taken back is still there", !chip("🎉"));
    c().querySelector(".pj-answer").click(); await wait();
    const box = c().querySelector(".pj-comment-box .etext"); no("no answer to write, or not in it", box?.contains(document.activeElement));
    if (box) {
      const r = c().querySelector(".pj-comment-box").getBoundingClientRect(); no("the answer's field leaves the page", r.left >= 0 && r.right <= innerWidth);
      document.execCommand("insertText", false, "Blue"); await wait();
      [...c().querySelectorAll(".pj-comment-box c-button")].at(-1).querySelector("button").click(); await wait();
      no("an answer is not shown at once", c().querySelector(".pj-answers").textContent.includes("Blue") && !c().querySelector(".pj-comment-box"));
    }
    c().querySelector(":scope > .who .pj-react").click(); await wait();
    const pick = $(".icopick"), at = pick?.getBoundingClientRect(); no("the emoji to pick are not in the window", at && at.left >= 0 && at.right <= innerWidth && at.top >= 0 && at.bottom <= innerHeight);
    document.activeElement.dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true, cancelable: true }));
    return found; })()`);
}
// A picture pasted into a comment stands in it, and in the comment once sent;
// "/" offers pictures and no other file
async function pictured(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); }, $ = (q) => document.querySelector(q), all = (q) => [...document.querySelectorAll(q)];
    m.go("projects", { place: { kind: "issue", id: "i1" } }); await wait();
    const c = Object.assign(document.createElement("canvas"), { width: 1600, height: 900 }); c.getContext("2d").fillRect(0, 0, 1600, 900);
    const png = await new Promise((r) => c.toBlob(r));
    const box = ".pj-thread > .pj-comment-box", t = $(box + " .etext").text.me; t.focus();
    const paste = (file) => { const d = new DataTransfer(); d.items.add(file); document.activeElement.dispatchEvent(new ClipboardEvent("paste", { clipboardData: d, bubbles: true, cancelable: true })); };
    paste(new File([png], "floor plan.png", { type: "image/png" })); await wait();
    const img = $(box + " .epic img"), r = img?.getBoundingClientRect();
    no("the picture is not in the text: " + t.value, img?.naturalWidth === 1600 && t.value.includes("![floor plan](.commonty/projects/T/f/"));
    no("the picture leaves the page", r && r.left >= 0 && r.right <= innerWidth);
    all(box + " c-button").at(-1).querySelector("button").click(); await wait();
    no("the picture is not in the comment", $(".pj-comment .pj-written .epic img")?.naturalWidth === 1600);
    t.empty?.(); $(box + " .etext").text.me.focus(); document.execCommand("insertText", false, "/"); await wait();
    const offered = $(box + " .slash")?.textContent ?? ""; no("what / offers: " + offered, offered.includes("Photo from this device") && !/Video|PDF|File from/.test(offered));
    return found; })()`);
}
// a project's page fills the window as an issue's does; on a phone a page
// begins with its title, a list has one symbol to make something, and a name
// has room; a section's heading looks the same on every page
async function shaped(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("shape: " + what); };
    const go = async (place) => { m.go("projects", { place }); await wait(); }, box = (q) => $(q).getBoundingClientRect(), phone = innerWidth <= 720;
    const looks = (q) => { const c = getComputedStyle($(q)); return [c.fontSize, c.fontWeight, c.textTransform, c.color].join(); };
    await go({ kind: "project", team: "T", project: "Q" }); const main = box(".pj-main"), of = main.width - 2 * parseFloat(getComputedStyle($(".pj-doc")).paddingLeft);
    no("a project's page leaves its sides empty: " + Math.round(box(".pj-project-issues").width) + " of " + main.width, box(".pj-project-issues").width > of - 24);
    no("a project's milestones are not beside its text", innerWidth < 1200 || (box(".pj-miles").left > box(".pj-updates").right && box(".pj-miles").top < box(".pj-updates").top));
    const head = looks(".pj-updates h2"); no("its headings differ", looks(".pj-miles h2") === head && looks(".pj-resources h2") === head);
    await go({ kind: "issue", id: "i2" }); no("an issue's headings are not a project's: " + looks(".pj-subs h3") + " and " + head, looks(".pj-subs h3") === head);
    if (phone) no("an issue's properties stand over its title", box(".pj-issue-title").bottom <= box(".pj-props").top + 1 && box(".pj-props").bottom <= box(".pj-issue .pj-desc").top + 1);
    if (phone) for (const kind of ["projects", "initiatives"]) { await go({ kind, team: "T" }); no(kind + ": more than one plus in its bar", [...document.querySelectorAll(".pj-bar.first c-button, .pj-bar.first c-iconbutton")].filter((e) => e.checkVisibility() && (e.icon ?? e.getAttribute("icon")) === "plus").length === 1); }
    if (phone) { await go({ kind: "projects", team: "T" }); const n = [...document.querySelectorAll(".pj-project-row .name")].at(-1).getBoundingClientRect(); no("a project's name has " + Math.round(n.width) + " px, " + Math.round(n.height) + " high", n.width > 220 && n.height < 48); }
    return found; })()`);
}
// A team's settings reach from one side of the page to the other, in two
// columns that hold as much on a wide window and in one on a narrow one
async function wideSettings(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"); m.go("projects", { place: { kind: "settings", team: "T" } }); await window.__settled();
    const page = document.querySelector(".pj-main"), left = page.getBoundingClientRect().left, all = [...document.querySelectorAll(".pj-settings .pj-set")].map((e) => e.getBoundingClientRect()), found = [];
    const gap = Math.round(left + page.clientWidth - Math.max(...all.map((r) => r.right)));
    if (gap > 40) found.push("Settings leaves " + gap + " px of the page unused");
    const columns = new Set(all.map((r) => Math.round(r.left))).size;
    if (columns !== (${width} > 1100 ? 2 : 1)) found.push("Settings has " + columns + " columns");
    return found; })()`);
}
// What has a symbol is shown by it, and a page uses the room it has
async function polished(p, width) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), all = (q) => [...document.querySelectorAll(q)], no = (what, ok) => { if (!ok) found.push(what); };
    const go = async (place) => { m.go("projects", { place }); await wait(); };
    await go({ kind: "issue", id: "i2" });
    no("activity has no symbols", all(".pj-act-line").length === 2 && all(".pj-act-line .mark > :first-child").length === 2);
    no("a comment is changed or deleted by a word", all(".pj-edit button, .pj-drop-it button").length === 2 && all(".pj-edit button, .pj-drop-it button").every((b) => b.ariaLabel && !b.textContent));
    const box = $(".pj-thread > .pj-comment-box").getBoundingClientRect(), send = $(".pj-thread > .pj-comment-box .foot c-button").getBoundingClientRect(); no("Comment is outside its box", send.right < box.right && send.bottom < box.bottom);
    await go({ kind: "list", team: "T", scope: "" }); const layout = async (word) => { all(".pj-bar .pj-seg button").find((b) => b.textContent === word).click(); await wait(); };
    await layout("List"); const row = $(".pj-list:not(.away) .pj-row"), key = row.querySelector(".key"), words = document.createRange(); words.selectNodeContents(key);
    if (${width} > 720) no("a hole after an issue's key", row.querySelector(".status").getBoundingClientRect().left - words.getBoundingClientRect().right < 40); no("a key is cut off", key.scrollWidth <= key.clientWidth);
    await layout("Calendar"); no("the calendar's arrows are words", all(".pj-cal-bar c-iconbutton button").map((b) => b.ariaLabel).join() === "Earlier,Later");
    const month = $(".pj-cal-bar h2").textContent; $(".pj-cal-bar .after button").click(); await wait(); no("Later stays in the month", $(".pj-cal-bar h2").textContent !== month); $(".pj-cal-bar .before button").click(); await wait(); no("Earlier does not come back", $(".pj-cal-bar h2").textContent === month);
    if (${width} > 720) no("the month leaves the window half empty", $(".pj-cal-grid").getBoundingClientRect().bottom > innerHeight - 100);
    await layout("List");
    await go({ kind: "cycles", team: "T" }); no("a cycle does not show whether it is under way", all(".pj-cycle .mark").map((x) => x.ariaLabel).includes("Current"));
    await go({ kind: "roadmap" }); no("the roadmap ends before its page does", $(".pj-tl-body").offsetWidth >= $(".pj-tl-scroll").clientWidth); no("the roadmap's projects have no symbols", all(".pj-tl-name").every((b) => b.querySelector(".icon")));
    await go({ kind: "gantt", team: "T" }); no("the Gantt chart's notes are banners", all(".pj-gt-notes .pj-slim").length > 1 && all(".pj-gt-notes > *").every((x) => x.offsetHeight < (${width} > 720 ? 40 : 90)));
    await go({ kind: "time", team: "T" }); no("hours are grouped by a browser's list", !$(".pj-tm select") && $(".pj-tm .pj-chooser")?.textContent === "Person");
    await go({ kind: "time", team: "T", tab: "money" }); no("money has forms standing open", !$(".pj-tm :is(input, select)")); no("a cost is cut off", all(".pj-tm .pj-tile").every((t) => t.scrollWidth <= t.clientWidth));
    $('.pj-tm [aria-label="New cost"]').click(); await wait(); no("a cost has nothing to write in", all(".c-popup input").length >= 2); all(".c-popup-foot button").at(-1).click(); await wait(); no("a cost of nothing is sent", $(".c-popup"));
    all(".c-popup input")[0].value = "12"; window.__sent.length = 0; all(".c-popup-foot button").at(-1).click(); await wait(); no("a cost is not sent: " + JSON.stringify(window.__sent), window.__sent.find((a) => a.do === "addCost")?.amount === 12);
    await go({ kind: "inbox" }); no("the inbox has a raw date", all(".pj-due-row time").length && all(".pj-due-row time").every((t) => !/\\d{4}-/.test(t.textContent)));
    await go({ kind: "projects", team: "T" }); $(".pj-make button").click(); await wait();
    no("New project is a form: " + all(".c-popup .pj-sym").map((b) => b.dataset.prop), !$('.c-popup input[type="date"]') && all(".c-popup .pj-sym").map((b) => b.dataset.prop).join() === "Lead,Start,Target,Template");
    $(".c-popup input").value = "Shed"; $('.c-popup [data-prop="Target"]').click(); await wait(); all(".pj-opt, [role=option]").find((o) => o.textContent.includes("Tomorrow"))?.click(); await wait();
    $('.c-popup [data-prop="Template"]').click(); await wait(); all("[role=option]").find((o) => o.textContent.includes("A move"))?.click(); await wait(); no("the template chosen is not said", $('.c-popup [data-prop="Template"]').textContent.includes("A move"));
    window.__sent.length = 0; all(".c-popup-foot button").at(-1).click(); await wait(); const made = window.__sent.find((a) => a.do === "newProject");
    no("a new project is sent as " + JSON.stringify(made), made?.name === "Shed" && made.lead === "ann" && made.start === "" && /^\\d{4}-/.test(made.target) && made.template === "pt");
    // Settings: a project's template says what it holds, and is renamed
    await go({ kind: "settings", team: "T" }); { const c = $('[data-choice="Archive closed issues after"]'); no("a team's own months are not said", c?.textContent.includes("4 months")); c?.click(); await wait();
      all("[role=option]").find((o) => o.textContent.trim() === "6 months")?.click(); await wait(); no("how long closed issues stay out is not saved", window.__sent.some((a) => a.do === "setTeam" && a.field === "archiveMonths" && a.value === 6)); }
    no("what a template holds is not said", $(".pj-settings").textContent.includes("12 issues, 1 milestone"));
    $('.pj-settings [aria-label="Rename A move"], .pj-settings [label="Rename A move"] button')?.click(); await wait(); const word = $(".c-popup input"); if (!word) return [...found, "a template is not renamed"];
    word.value = "Moving"; all(".c-popup-foot button").at(-1).click(); await wait(); no("a template's new name is not saved", window.__sent.some((a) => a.do === "projectTemplate" && a.id === "pt" && a.name === "Moving" && !a.project));
    return found; })()`);
}
// A team for a family: asked who sees it only where there is one, and in it
// everyone is named by their account's key
async function together(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), space = await import("./space.js"), found = [], wait = () => window.__settled(), $ = (s) => document.querySelector(s), all = (s) => [...document.querySelectorAll(s)];
    const no = (what, ok) => { if (!ok) found.push(what); }, go = async (place) => { m.go("projects", { place }); await wait(); };
    const asked = async () => { all(".pj-nav-item").find((b) => b.textContent === "New team").click(); await wait(); return $(".c-popup c-select"); };
    await go({ kind: "list", team: "T", scope: "" });
    no("asked who sees a team with nobody to share it with", !(await asked())); $(".c-popup").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await wait();
    const family = "f0".repeat(32), ravi = "a1".repeat(32), me = "b2".repeat(32);
    window.__spaces = { current: null, spaces: [{ id: null, name: "ann", title: "ann", kind: "person", sections: ["files"] }, { id: family, name: "family", title: "Our family", kind: "family", sections: ["files"] }] };
    await space.loadSpaces(); await wait();
    const where = await asked(); no("not asked who sees it", where && where.value === "");
    if (where) { where.value = family; const n = $(".c-popup input"); n.value = "Garden"; n.dispatchEvent(new Event("input", { bubbles: true })); }
    window.__sent.length = 0; all(".c-popup-foot button").at(-1).click(); await wait();
    const made = window.__sent.find((a) => a.do === "newTeam"); no("the team is sent as " + JSON.stringify(made), made?.space === family && made.name === "Garden");
    // the team there is, shared from its settings: asked first, and sent once
    await go({ kind: "settings", team: "T" }); await wait();
    const alone = () => all(".pj-set").find((s) => s.querySelector("h2").textContent === "People")?.querySelector(".name").textContent.endsWith("Only you"), sees = () => $(".pj-add-people button"); no("a team of one's own does not say who sees it", alone() && sees());
    if (sees()) {
      window.__sent.length = 0; sees().click(); await wait();
      all("[role=option]").find((o) => o.textContent.includes("Our family"))?.click(); await wait();
      no("sharing a team is not asked first", $(".c-popup-text")?.textContent.includes("Everyone in Our family") && !window.__sent.some((a) => a.do === "moveTeam") && alone());
      all(".c-popup-foot button").at(-1)?.click(); await wait();
      const sent = window.__sent.filter((a) => a.do === "moveTeam"); no("a team is shared as " + JSON.stringify(sent), sent.length === 1 && sent[0].team === "T" && sent[0].space === family && !$(".c-popup"));
    }
    window.__shared = { space: family, me, people: [{ account: me, name: "ann", kind: "person" }, { account: ravi, name: "ravi", kind: "person" }] };
    await go({ kind: "projects", team: "T" }); await go({ kind: "settings", team: "T" }); await wait();
    no("the people are not in the settings: " + all(".pj-set h2").map((h) => h.textContent), all(".pj-set").find((s) => s.querySelector("h2").textContent === "People")?.textContent.includes("ravi"));
    const { whom } = await import("./screens/projects/written.js");
    no("@ names a key", whom(window.__shared.people, "@ra", 3)?.hits[0]?.link === "ravi");
    await go({ kind: "list", team: "T", scope: "" });
    window.__sent.length = 0; document.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true })); document.dispatchEvent(new KeyboardEvent("keydown", { key: "i", bubbles: true })); await wait();
    no("I gives it to " + JSON.stringify(window.__sent.find((a) => a.do === "set")), window.__sent.find((a) => a.do === "set" && a.field === "assignee")?.value === me);
    // a guest on one project: added to its own place, by whoever manages the team, and taken out again
    const bo = "c3".repeat(32), at = { thing: ["files", "d4".repeat(32)] }, orgs = [], place = { kind: "project", team: "T", project: "Q" };
    window.__guests = { guests: [{ key: bo, name: "bo" }], space: family, at, can: true };
    window.__org = (a) => { if (a.do === "spaces" || a.do === "list") return null; orgs.push(a); return { id: family, people: [{ key: me, username: "ann", role: "owner" }, { key: bo, username: "bo", role: null }] }; };
    await go(place); await wait();
    const button = $(".pj-guests"); no("a project's guests are not on its page", button?.ariaLabel === "Guests: bo" && button.querySelector(".pj-avatar"));
    if (button) {
      button.click(); await wait();
      const field = $(".c-popup c-field"), type = async (v) => { field.value = v; $(".c-popup form").requestSubmit(); await wait(); };
      no("the guests' popup lists " + $(".pj-guest-list")?.textContent, all(".pj-guest").length === 1);
      await type("ann"); no("someone of the space is made a guest", !orgs.some((a) => a.do !== "read"));
      await type("Cleo"); const put = orgs.find((a) => a.do === "add");
      no("a guest is added as " + JSON.stringify(put), put?.username === "cleo" && put.rung === "write" && put.id === family && JSON.stringify(put.at) === JSON.stringify(at) && !("role" in put));
      no("the guest added is not shown", all(".pj-guest").length === 2 && $(".pj-guests").ariaLabel === "Guests: bo, cleo");
      all(".pj-guest c-iconbutton")[0].click(); await wait(); const out = orgs.find((a) => a.do === "ungrant");
      no("a guest is taken out as " + JSON.stringify(out), out?.who.person === bo && JSON.stringify(out.at) === JSON.stringify(at) && $(".pj-guests").ariaLabel === "Guests: cleo");
      $(".c-popup").dispatchEvent(new KeyboardEvent("keydown", { key: "Escape", bubbles: true })); await wait();
    }
    delete window.__spaces; delete window.__shared; delete window.__guests; delete window.__org; await space.loadSpaces(); await go({ kind: "list", team: "T", scope: "" });
    no("a team of one's own offers guests", (await go(place), !$(".pj-guests")));
    return found; })()`);
}
// Every long text says that "/" has commands, and has them: an update, a
// comment, one changed, an initiative's description, which reads as written
async function commands(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q);
    const go = async (place) => { m.go("projects", { place }); await wait(); }, press = async (q, words = "") => { [...document.querySelectorAll(q)].find((b) => (b.textContent + " " + (b.ariaLabel ?? "")).includes(words))?.click(); await wait(); };
    const look = async (what, q) => {
      const e = $(q), hint = e?.querySelector("[data-placeholder]")?.dataset.placeholder ?? ""; if (!e?.text) { found.push(what + " is not written in the editor"); return; }
      const was = e.text.me.value; e.text.me.value = ""; await wait();
      const said = e.querySelector("[data-placeholder]")?.dataset.placeholder ?? hint; if (!said.includes("press / for commands") && !said.includes("Press / for commands")) found.push(what + " does not say what / does: " + said);
      e.text.me.focus(); document.execCommand("insertText", false, "/"); await wait();
      const l = e.querySelector(".slash"), r = l?.getBoundingClientRect(); if (!l?.textContent.includes("Heading 1")) found.push(what + ": / opens nothing");
      else if (r.left < 0 || r.right > innerWidth || r.top < 0 || r.bottom > innerHeight || !l.contains(document.elementFromPoint((r.left + r.right) / 2, r.bottom - 12))) found.push(what + ": the commands are cut off");
      document.execCommand("delete"); await wait(); e.text.me.value = was; await wait();
    };
    await go({ kind: "project", team: "T", project: "Q" }); await look("an update", ".pj-update-new .etext");
    await go({ kind: "issue", id: "i2" }); await look("a comment", ".pj-thread > .pj-comment-box .etext");
    await press(".pj-comment button", "Edit"); await look("a comment changed", ".pj-comment .etext");
    await go({ kind: "initiatives" }); await press(".pj-bar button", "New initiative"); await look("an initiative", ".pj-what");
    $(".c-popup input").value = "Garden"; $(".pj-what").text.me.value = "## Beds\\n- first"; window.__sent.length = 0; await press(".c-popup-foot button", "Create");
    if (window.__sent.find((a) => a.do === "initiative")?.description !== "## Beds\\n- first") found.push("an initiative's text is sent as " + JSON.stringify(window.__sent));
    return found; })()`);
}
// The picked issues' panel covers no row at any width: at the right of the
// list, under it, or on a phone over its end with the last row clear of it
async function uncovered(p, width) {
  if (width !== 1280) return [];
  const found = [];
  await p.run(`(async () => { window.__many = 60; const m = await import("./app.js"); m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await window.__settled(); [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List").click(); await window.__settled(); })()`);
  for (const w of [1000, 861, 860, 721, 720, 360]) {
    await p.resize(w, 800);
    const said = await p.run(`(async () => { const wait = () => window.__settled(), key = (k) => document.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
      document.activeElement?.blur(); await wait(); key("ArrowDown"); key("x"); await wait(); for (let i = 0; i < 60; i++) key("ArrowDown"); await wait();
      const s = document.querySelector(".pj-picked")?.getBoundingClientRect(), r = document.querySelector(".pj-list:not(.away) .pj-row.cursor")?.getBoundingClientRect(); key("Escape"); await wait();
      if (!s || !r) return "no panel or no row"; const side = innerWidth > 860;
      if (side ? s.left < r.right - 1 || s.right !== innerWidth : s.top < r.bottom - 1 || s.bottom !== innerHeight) return "the row at " + [r.left, r.top, r.right, r.bottom].map(Math.round) + " and the panel at " + [s.left, s.top, s.right, s.bottom].map(Math.round);
      if (innerWidth > 720) return "";
      // on a phone: the last row, pressed where the sheet comes, stays; and the page's end scrolls to just above the sheet
      const rows = [...document.querySelectorAll(".pj-list:not(.away) .pj-row")], last = rows.at(-1), end = () => { for (let e = last; e; e = e.parentElement) if (/auto|scroll/.test(getComputedStyle(e).overflowY) || e === document.documentElement) e.scrollTop = 1e6; };
      end(); await wait(); const top = last.getBoundingClientRect().top; last.querySelector(".pj-pick-box").click(); await wait();
      const moved = document.querySelector('.pj-list:not(.away) .pj-row[data-id="' + last.dataset.id + '"]').getBoundingClientRect().top - top; end(); await wait();
      const low = document.querySelector('.pj-list:not(.away) .pj-row[data-id="' + last.dataset.id + '"]').getBoundingClientRect().bottom, sheet = document.querySelector(".pj-picked").getBoundingClientRect().top; key("Escape"); await wait();
      if (Math.abs(moved) > 1) return "the pressed row moves " + moved; if (low > sheet + 1 || sheet - low > 120) return "the last row ends at " + low + ", the sheet begins at " + sheet;
      return ""; })()`);
    if (said) found.push(`picked, ${w} wide: ${said}`);
  }
  await p.resize(1280, 720); await p.run("window.__many = 0; window.__settled()");
  return found;
}
// By the keyboard alone: Shift and an arrow pick on and back, Ctrl A picks all,
// left and right go between a board's columns, up and down between projects
async function keyed(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("keys: " + what); };
    const key = async (k, more = {}) => { const e = new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more }); (document.activeElement ?? document).dispatchEvent(e); await wait(); return e; };
    const go = async (place) => { m.go("projects", { place }); await wait(); document.activeElement?.blur(); }, seg = async (t) => { [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === t).click(); await wait(); document.activeElement?.blur(); };
    const picked = () => [...document.querySelectorAll(".pj-list:not(.away) .pj-row.picked")].map((r) => r.dataset.id).join();
    await go({ kind: "list", team: "T", scope: "" }); await seg("List");
    const ids = [...document.querySelectorAll(".pj-list:not(.away) .pj-row")].map((r) => r.dataset.id);
    for (let i = 0; i < 4; i++) await key("ArrowUp");
    await key("ArrowDown", { shiftKey: true }); await key("ArrowDown", { shiftKey: true }); no("Shift Down picks " + picked(), picked() === ids.slice(0, 3).join());
    await key("ArrowUp", { shiftKey: true }); no("Shift Up leaves " + picked(), picked() === ids.slice(0, 2).join() && $(".pj-row.cursor").dataset.id === ids[1]);
    await key("Escape"); const all = await key("a", { ctrlKey: true }); no("Ctrl A picks " + picked(), picked() === ids.join() && all.defaultPrevented); await key("Escape"); no("Esc keeps them", !picked());
    await seg("Board"); await key("ArrowUp"); await key("ArrowUp"); await key("ArrowUp");
    const col = () => $(".pj-card.cursor")?.closest(".pj-cell-col").dataset.key, from = col();
    await key("ArrowRight"); no("Right stays in " + col(), col() && col() !== from); await key("ArrowRight"); const last = col(); await key("ArrowLeft"); no("Left does not go back from " + last, col() === from);
    await seg("List");
    for (const place of [{ kind: "projects", team: "T" }, { kind: "initiatives" }]) {
      await go(place); await key("ArrowDown"); const one = document.activeElement.closest(".pj-project-row")?.dataset.id; await key("ArrowDown"); const row = document.activeElement.closest(".pj-project-row");
      no(place.kind + ": down goes nowhere", one && row && row.dataset.id !== one); if (!row) continue;
      document.activeElement.click(); await wait(); no(place.kind + ": Enter opens no project", $(".pj-project")); document.activeElement?.blur(); await key("Escape"); await wait();
      no(place.kind + ": Esc does not come back to it", document.activeElement.closest(".pj-project-row")?.dataset.id === row.dataset.id);
    }
    await go({ kind: "cycles", team: "T" }); await key("ArrowDown"); await key("ArrowDown"); no("cycles: down goes nowhere", document.activeElement.dataset.id === "c2");
    await go({ kind: "roadmap" }); await key("ArrowDown"); no("the roadmap: down goes nowhere", document.activeElement.matches(".pj-tl-name"));
    return found; })()`);
}
// a line's handle in a long text stays inside the page
async function handles(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"); m.go("projects", { place: { kind: "issue", id: "i2" } });
    await window.__settled();
    const all = [...document.querySelectorAll(".pj-desc .pgrip")], side = document.querySelector(".pj-main").getBoundingClientRect().right;
    return !all.length ? ["a text's lines have no handle"] : all.some((e) => e.getBoundingClientRect().right > side) ? ["a line's handle is past the page's side"] : []; })()`);
}
// How a list is shown is stored as it is chosen, and taken from there when its
// page is opened: not while it is open, and never an older one
async function remembered(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push(what); };
    const go = async (place) => { m.go("projects", { place }); await wait(); }, list = { kind: "list", team: "T", scope: "all" }, by = "list T all";
    const seg = (name) => [...document.querySelectorAll('.pj-bar [role="radio"], .pj-bar [role="tab"], .pj-bar button')].find((b) => b.textContent === name);
    const board = () => Boolean(document.querySelector(".pj-board")), sent = () => window.__sent.filter((a) => a.do === "shape" && a.place === by);
    const shape = (layout) => ({ layout, group: "status", lanes: "", order: "manual", filter: "", hide: [] });
    await go(list); no("a list shown as it always is was stored", !sent().length && !board());
    seg("Board")?.click(); await wait();
    no("the chosen layout is not stored", sent().length === 1 && sent()[0].shape.layout === "board" && board());
    window.__shapes = { [by]: [5, shape("list")] };
    await go({ kind: "mine" }); await go(list); no("an older choice took the place of this one", board());
    window.__shapes = { [by]: [9e9, shape("list")] };
    m.go("projects", { place: list }); await wait();
    await go({ kind: "mine" }); await go(list); no("a later choice made elsewhere is not taken", !board());
    no("what was only taken was stored again", sent().length === 1);
    // the groups folded are kept with it: after a lock, and as another device has them; a team's projects too
    const head = (key) => document.querySelector('.pj-list:not(.away) .pj-group[data-key="' + key + '"], .pj-projects .pj-group[data-key="' + key + '"]'), shut = (key) => head(key)?.querySelector(".pj-fold").ariaExpanded === "false";
    head("s2")?.click(); await wait(); no("a folded group is not stored", JSON.stringify(sent().at(-1).shape.folded) === '{"status":["s2"]}');
    const said = sent().length; window.__shapes = { [by]: [9.1e9, { ...shape("list"), folded: { status: ["s3"] } }], "projects T": [9e9, { layout: "", group: "", lanes: "", order: "", filter: "", hide: [], folded: { state: ["started"] } }] };
    m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); await go(list); await wait(); no("after a lock the groups are not as they were kept", shut("s3") && !shut("s2")); no("folds only taken were stored again", sent().length === said);
    await go({ kind: "projects", team: "T" }); await wait(); no("a team's projects are not folded as they were kept", shut("started")); head("started")?.click(); await wait();
    no("a team's projects opened again are not stored", JSON.stringify(window.__sent.findLast((a) => a.do === "shape" && a.place === "projects T")?.shape.folded) === "{}");
    window.__shapes = {}; m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); await go(list);
    return found; })()`);
}
// On a phone every page has the window to itself, the menu is one of them, and
// the phone's own back goes one page back, not out of Projects
async function onPhone(p, width) {
  if (width > 720) return [];
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), no = (what, ok) => { if (!ok) found.push("on a phone, " + what); };
    const $ = (q) => document.querySelector(q), seen = (q) => Boolean($(q)?.offsetHeight), header = () => $("c-header").sub;
    m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); window.__shapes = {};
    // a page's name is read whole beside its symbols, what it is of under it, and no symbol on a line of its own
    for (const kind of ["reports", "time", "gantt"]) { m.go("projects", { place: { kind, team: "T" } }); await wait(); const t = $(".pj-bar .pj-title"), one = $(".pj-create-one").getBoundingClientRect(), at = t.getBoundingClientRect(), of = $(".pj-bar > .pj-chooser");
      no("the name of " + kind + " is cut", t.scrollWidth <= t.clientWidth + 1); no("New issue is not beside the name of " + kind, one.top < at.bottom && one.bottom > at.top); no("what " + kind + " is of is not under its name", !of || of.getBoundingClientRect().top >= at.bottom - 1); }
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    document.querySelectorAll('.pj-layout button')[0]?.click(); await wait();
    no("the menu stands over a list", !seen(".pj-nav") && seen(".pj-list"));
    no("a list's first row starts at " + Math.round($(".pj-row").getBoundingClientRect().top) + " px", $(".pj-row").getBoundingClientRect().top < 230);
    no("the first group stands over its first row", [...document.querySelectorAll(".pj-group")].every((g) => { const r = g.getBoundingClientRect(), n = g.nextElementSibling?.getBoundingClientRect(); return !n || n.top >= r.bottom - 1; }));
    no("the page's end shows what is behind it", $(".pj-page").getBoundingClientRect().bottom >= innerHeight - 1);
    ($(".pj-menu button") ?? $(".pj-menu")).click(); await wait();
    no("the menu does not take the window", seen(".pj-nav") && !seen(".pj-main") && header());
    no("a team is not named in the menu", [...document.querySelectorAll(".pj-nav .pj-team")].some((e) => e.offsetHeight && e.textContent === "House"));
    no("back from the menu does not close it", window.__back() && !seen(".pj-nav") && seen(".pj-list") && !header());
    ($(".pj-menu button") ?? $(".pj-menu")).click(); await wait();
    [...document.querySelectorAll(".pj-nav-item")].find((b) => b.textContent.startsWith("My issues")).click(); await wait();
    no("the menu stays after a press", !seen(".pj-nav") && $(".pj-title")?.textContent === "My issues");
    m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    $('.pj-row[data-id="i2"] .title, .pj-row[data-id="i2"]').click(); await wait();
    no("an issue does not have the window", seen(".pj-issue-title") && !seen(".pj-nav") && header());
    const kids = [...$(".pj-issue-head").children].filter((e) => e.offsetHeight).map((e) => { const r = e.getBoundingClientRect(); return (r.top + r.bottom) / 2; });
    no("an issue's head is on two lines", Math.max(...kids) - Math.min(...kids) < 6);
    no("back from an issue does not show its list", window.__back() && await wait().then(() => seen(".pj-list") && !header()));
    no("back from a list does not leave Projects", !window.__back());
    ($(".pj-create-one button") ?? $(".pj-create-one")).click(); await wait();
    no("+ makes no issue", seen(".pj-create")); window.__back(); await wait();
    // a long page goes down to its end, clear of Monty
    window.__many = 60; m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await wait();
    const view = $("#view"), last = [...document.querySelectorAll(".pj-list .pj-row, .pj-list .pj-group")].at(-1); view.scrollTop = 1e6; await wait();
    const end = last.getBoundingClientRect(); no("a list of 60 does not go down to its end: " + [view.scrollHeight, Math.round(end.bottom)], view.scrollHeight > 2000 && end.bottom <= innerHeight - 80 && end.bottom > 200);
    window.__many = 0; (await import("./screens/projects/projects.js")).forgetSession();
    return found; })()`);
}
// What is begun and not sent is stored: at a pause, and with a key pressed just
// before a lock too; it is there again afterwards, as is what another device
// has, and nothing of it is once it is sent
async function begun(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("begun: " + what); };
    const go = async (place) => { m.go("projects", { place }); await wait(); }, issue = { kind: "issue", id: "i2" }, list = { kind: "list", team: "T", scope: "" }, project = { kind: "project", team: "T", project: "Q" };
    const sent = () => window.__sent.filter((a) => a.do === "draft"), last = () => JSON.stringify(sent().at(-1)?.words ?? null);
    const key = (k, on = document.body) => on.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true }));
    // the app asks for the last words, and then forgets all of it
    const lock = async () => { const d = []; dispatchEvent(new CustomEvent("commonty-finish", { detail: d })); await Promise.all(d); m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); await wait(); };
    const put = async (q, words) => { const e = $(q + " .etext") ?? $(q); if (e.text) { e.text.me.focus(); document.execCommand("selectAll"); document.execCommand("insertText", false, words); } else { e.focus(); e.value = words; e.dispatchEvent(new Event("input", { bubbles: true })); } await Promise.resolve(); };
    const box = ".pj-thread > .pj-comment-box", says = (q) => ($(q + " .etext") ?? $(q))?.text?.me.value;
    window.__drafts = {}; await lock(); await go(issue);
    await put(box, "Both hin"); await put(box, "Both hinges"); await lock();
    no("a comment's last words before a lock are not stored: " + last(), last() === '"Both hinges"');
    await go(issue); no("a comment begun is gone after a lock: " + says(box), says(box) === "Both hinges");
    // a pause stores it, once
    const n = sent().length; await put(box, "Both hinges, oiled"); no("each key is stored", sent().length === n);
    await new Promise((ok) => setTimeout(ok, 1100)); await wait(); no("a pause stores nothing", sent().length === n + 1 && last() === '"Both hinges, oiled"');
    [...$(box).querySelectorAll(".foot c-button")].at(-1).querySelector("button").click(); await wait(); await lock(); await go(issue);
    no("a comment that was sent is there again: " + says(box), !says(box) && window.__drafts["say i2"][1] === null);
    // refused, it is there again and stored
    await put(box, "Not yet"); window.__gone = "i2"; [...$(box).querySelectorAll(".foot c-button")].at(-1).querySelector("button").click(); await wait(); window.__gone = null; await lock();
    no("a comment that was refused is lost", window.__drafts["say i2"][1] === "Not yet");
    // a new issue, with its properties; its team gone meanwhile it goes to this one
    await go(list); key("c"); await wait(); await put(".pj-in-title", "Hang the door"); await put(".pj-create .pj-in-desc", "Two people"); await lock();
    no("a new issue begun is not stored: " + last(), sent().at(-1)?.of === "new " && sent().at(-1).words.title === "Hang the door" && sent().at(-1).words.description === "Two people");
    window.__drafts["new "] = [900, { ...window.__drafts["new "][1], title: "Hang both doors", team: "gone" }];
    await go(list); key("c"); await wait(); no("a new issue begun is gone after a lock", $(".pj-in-title")?.value === "Hang both doors" && says(".pj-create .pj-in-desc") === "Two people");
    // another device's words never come under the hands of somebody who writes
    $(".pj-in-title").focus(); window.__drafts["new "] = [901, null]; dispatchEvent(new CustomEvent("commonty-changed", { detail: { services: ["projects"] } })); await wait();
    no("another device's change takes what is being written", $(".pj-in-title")?.value === "Hang both doors"); window.__back(); await wait();
    // an answer and an update stand where they were begun
    window.__drafts = { "say u": [950, "Which one?"], "update Q": [951, { health: "atRisk", text: "Two rooms left" }] }; await lock(); await go(project);
    no("an answer begun is not shown", says('.pj-update[data-id="u"] > .pj-comment-box') === "Which one?"); no("an update begun is not shown", says(".pj-updates > .pj-update-new") === "Two rooms left");
    window.__drafts = {}; await lock();
    return found; })()`);
}
// A team that fell out of the list is offered with a way back, and nothing is
// put back before the person says so
async function putBack(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), space = await import("./space.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("put back: " + what); };
    const go = async () => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place: { kind: "mine" } }); await wait(); };
    const id = "ab".repeat(32), said = () => window.__sent.filter((a) => a.do === "putBack");
    await go(); no("offered with none", !$(".pj-aside"));
    window.__spaces = { current: null, spaces: [{ id: null, name: "ann", title: "ann", kind: "person", sections: ["files"] }, { id, name: "lakehouse", title: "lakehouse", kind: "family", sections: ["files"] }] }; await space.loadSpaces();
    window.__aside = [{ id: "B", name: "A boat with a name that is a good deal longer than a menu is wide", space: id }, { id: "S", name: "Shed", space: id }]; await go();
    const nav = $(".pj-nav"), rows = [...document.querySelectorAll(".pj-aside")];
    no("not offered: " + nav.textContent, nav.textContent.includes("Teams not in your list") && rows.length === 2);
    const wide = nav.getBoundingClientRect(), b = rows[0].querySelector("c-button").getBoundingClientRect(); no("its button is cut off", nav.scrollWidth <= nav.clientWidth && b.right <= wide.right + 1);
    rows[0].querySelector("c-button button").click(); await wait();
    const veil = $(".c-veil"); no("it does not say who will see it: " + veil?.textContent, veil?.textContent.includes("Everyone in lakehouse will see")); no("put back unasked", !said().length);
    [...veil.querySelectorAll("button")].find((x) => x.textContent.trim() === "Put back").click(); await wait();
    no("not put back", said().length === 1 && said()[0].team === "B" && document.querySelectorAll(".pj-aside").length === 1 && !$(".c-veil"));
    delete window.__aside; delete window.__spaces; await space.loadSpaces(); await go(); return found; })()`);
}
// An issue opened from the inbox is opened at what was said there, which is
// marked; opened again there is nothing new. An issue handed back says so
async function told(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("told: " + what); };
    const go = async (place) => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place }); await wait(); }, at = Math.floor(Date.now() / 1000) - 3600, was = window.__said;
    window.__said = "A line\\n\\n".repeat(40);
    const settle = async () => { $('.pj-comment[data-id="c"] .pj-settle').click(); await wait(); }; await go({ kind: "issue", id: "i2" }); await settle(); // (its thread is resolved: opened too)
    window.__more = [{ id: "t1", issue: "i2", key: "HM-2", title: "Hang it", kind: "status", what: "passed", teamName: "House", detail: "", byName: "Bo", at: at + 3700, read: false }, { id: "t2", issue: "i2", key: "HM-2", title: "Hang it", kind: "comments", what: "comment", teamName: "House", detail: "Which", byName: "Bo", at, read: false }]; await go({ kind: "inbox" });
    const row = $('.pj-note-row[data-note="t1"]'); no("handed back is not said: " + row?.textContent, row?.textContent.includes("Bo handed it back"));
    row.click(); await wait();
    const c = $('.pj-comment.new'), r = c?.getBoundingClientRect(); no("the new answer is not marked", c?.dataset.id === "c2" && document.querySelectorAll(".pj-comment.new").length === 1); no("it is not opened there: " + r?.top, r?.top > 0 && r?.bottom <= innerHeight);
    window.__more = undefined; window.__said = was; await go({ kind: "issue", id: "i2" }); no("marked with nothing new", !$(".pj-comment.new")); await settle();
    await go({ kind: "mine" }); return found; })()`);
}
// A thread is settled to one line that opens, and is open again by a press or
// an answer; an answer has no such button of its own
async function settled(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), no = (what, ok) => { if (!ok) found.push("settled: " + what); };
    const press = async (q) => { $(q).querySelector("button").click(); await wait(); }, c = '.pj-comment[data-id="c"]', words = () => Boolean($(c + " > .pj-written"));
    m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place: { kind: "issue", id: "i2" } }); await wait();
    no("an answer can be settled", !$(c + " .pj-answers .pj-settle") && $(c + " .pj-settle"));
    const tall = $(c).offsetHeight; await press(c + " .pj-settle");
    no("not sent", window.__sent.some((a) => a.do === "resolve" && a.id === "c" && a.on === true)); no("not folded: " + $(c).textContent, !words() && !$(c + " .pj-answers") && $(c).offsetHeight < tall);
    no("nobody is named: " + $(c + " .settled")?.textContent, $(c + " .settled")?.textContent.startsWith("Resolved by Ann · "));
    await press(c + " .pj-unfold"); no("not opened to read", words() && $(c + " .pj-answers") && $(c + " .settled")); await press(c + " .pj-unfold"); no("not shut again", !words());
    await press(c + " .pj-settle"); no("not open again", words() && !$(c + " .settled") && window.__sent.findLast((a) => a.do === "resolve").on === false);
    m.go("home"); await wait(); return found; })()`);
}
// A reminder of the person's own: set by its key or menu, shown among the
// properties, changed and taken back there, and its row in the inbox
async function reminded(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), all = (q) => [...document.querySelectorAll(q)], no = (what, ok) => { if (!ok) found.push("reminded: " + what); };
    const go = async (place) => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place }); await wait(); };
    const options = () => all(".c-picker [role=option]"), pick = async (word) => { options().find((o) => o.textContent.includes(word))?.click(); await wait(); };
    window.__remind = null; await go({ kind: "issue", id: "i2" }); no("shown before there is one", !$(".pj-remind"));
    document.body.dispatchEvent(new KeyboardEvent("keydown", { key: "H", shiftKey: true, bubbles: true, cancelable: true })); await wait();
    no("its times are not offered: " + options().map((o) => o.textContent), options().length === 4); await pick("Tomorrow morning");
    const at = new Date(window.__remind * 1000), then = new Date(); then.setDate(then.getDate() + 1); no("not nine tomorrow: " + at, at.getHours() === 9 && at.getDate() === then.getDate());
    no("not among the properties: " + $(".pj-remind")?.textContent, $(".pj-remind")?.textContent.includes("Tomorrow"));
    $(".pj-remind").click(); await wait(); await pick("Another day"); no("no day is asked for", $(".c-popup input[type=date]")); $(".c-popup input[type=date]").value = "2099-05-04"; $(".c-popup-foot button").click(); await wait();
    no("another day is not set: " + window.__remind, new Date(window.__remind * 1000).getFullYear() === 2099);
    $(".pj-remind").click(); await wait(); await pick("No reminder"); no("it is not taken back", window.__remind === null && !$(".pj-remind"));
    window.__more = [{ id: "r1", issue: "i1", key: "HM-1", title: "Paint the door", kind: "due", what: "reminder", teamName: "House", detail: "", byName: "Ann", at: Math.floor(Date.now() / 1000), read: false }]; await go({ kind: "inbox" });
    const row = $('.pj-note-row[data-note="r1"]'); no("the inbox says it as another's: " + row?.querySelector(".what").textContent, row?.querySelector(".what").textContent === "Reminder" && !row.title.includes("Ann"));
    window.__more = undefined; window.__remind = undefined; await go({ kind: "mine" });
    return found; })()`);
}
// An issue goes to another team from its menu, by its key and from its page,
// which is then the new one's; another's words on it are named as theirs
async function moved(p) {
  return p.run(`(async () => {
    const m = await import("./app.js"), found = [], wait = () => window.__settled(), $ = (q) => document.querySelector(q), all = (q) => [...document.querySelectorAll(q)], no = (what, ok) => { if (!ok) found.push("moved: " + what); };
    const go = async (place) => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place }); await wait(); }, list = { kind: "list", team: "T", scope: "" }, issue = { kind: "issue", id: "i2" };
    const key = (k, more = {}, on = document.body) => on.dispatchEvent(new KeyboardEvent("keydown", { key: k, bubbles: true, cancelable: true, ...more })), chord = () => key("M", { ctrlKey: true, shiftKey: true });
    const open = async () => { $(".pj-issue-more button").click(); await wait(); const e = all(".c-menu button").find((b) => b.textContent.includes("Move to team")); return e; };
    window.__garden = null; await go(issue); no("offered with no other team", !(await open())); key("Escape", {}, $(".c-menu button")); await wait();
    window.__garden = "read"; await go(issue); no("offered where the person may only read", !(await open())); key("Escape", {}, $(".c-menu button")); await wait();
    window.__garden = "write"; await go(list);
    $('.pj-row[data-id="i2"]').dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true, clientX: 200, clientY: 200 })); await wait();
    const from = all(".c-menu button").find((b) => b.textContent.includes("Move to team")); no("not in a row's menu", from); from?.click(); await wait();
    no("the teams are not offered: " + all(".c-picker [role=option]").map((o) => o.textContent), all(".c-picker [role=option]").length === 1 && $(".c-picker [role=option]").textContent.includes("Garden"));
    $(".c-picker [role=option]")?.click(); await wait();
    no("it is not sent", window.__sent.some((a) => a.do === "moveIssue" && a.id === "i2" && a.team === "G")); no("not said: " + all(".c-toast").at(-1)?.textContent, all(".c-toast").at(-1)?.textContent.startsWith("HM-2 is now GD-9"));
    // an old address leads on, and Back does not come to it again
    await go(issue); no("the old address does not lead on", window.__sent.findLast((a) => a.do === "issueLinks")?.id === "g9");
    no("nothing says where it came from", all(".pj-act-line").some((l) => l.textContent.includes("moved it here from HM-2")) && $(".pj-props").textContent.includes("Bo,"));
    { const c = $('.pj-comment[data-id="c3"]'); no("another's words are not named as theirs: " + c?.querySelector(".who").textContent, c?.querySelector(".who strong").textContent === "Bo" && c.querySelector(".copied")?.textContent === "copied by Ann"); no("another's words can be changed", c && !c.querySelector(".pj-edit") && c.querySelector(".pj-drop-it")); }
    // from its page, and undone there
    window.__went = {}; window.__drafts = { "say i2": [5, "And the frame"] }; await go(issue); chord(); await wait(); $(".c-picker [role=option]")?.click(); await wait();
    no("the page does not go with it", window.__sent.findLast((a) => a.do === "issue")?.id === "g9"); no("a comment begun does not go with it", $(".pj-thread > .pj-comment-box .etext")?.text.me.value === "And the frame");
    all(".c-toast").at(-1)?.querySelectorAll("button").forEach((b) => b.textContent === "Undo" && b.click()); await wait(); no("undone, the page is not the old one's", window.__sent.findLast((a) => a.do === "issue")?.id === "i2");
    window.__garden = null; window.__went = {}; window.__drafts = {}; await go(list);
    return found; })()`);
}
await look({
  app: APP,
  views,
  alone: { full: [symbols, document_, named, answered, pictured, wideSettings, uncovered, commands, polished, begun, moved, reminded, settled, told, putBack] },
  also: async (p, mode, width) => {
    if (mode === "full") return [...await shaped(p, width), ...await onPhone(p, width), ...await wideSettings(p, width), ...await uncovered(p, width), ...await commands(p), ...await together(p), ...await polished(p, width), ...await board(p, mode), ...await symbols(p, width), ...await picked(p, width), ...await document_(p), ...await reading(p), ...await finding(p), ...await displayed(p), ...await beside(p, width), ...await rowsOfProjects(p, width), ...await keyed(p), ...await oneRow(p), ...await related(p), ...await choosers(p), ...await handles(p), ...await named(p), ...await answered(p), ...await pictured(p), ...await remembered(p)];
    if (mode === "waiting") return board(p, mode);
    if (mode === "empty") return [...await bare(p), ...await newcomer(p, width)];
    const wait = "window.__settled()", read = () => p.run("document.querySelector('.pj-main').innerText"), found = [];
    // the teams are known and the page's own answer is refused; Try again then shows it
    for (const [name, , params, , { full }] of views.filter((v) => !["triage", "notify", "settings", "mine", "board", "calendar", "import"].includes(v[0]))) {
      await p.run(`window.__mode = "part"; import("./app.js").then(async (m) => { m.go("home"); (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", ${JSON.stringify(params)}); return ${wait}; })`);
      const said = await read();
      if (!said.includes(why) || !said.includes("Try again")) found.push(`${name}, with the teams known, says ${JSON.stringify(said.slice(0, 80))}`);
      await p.run(`window.__mode = "full"; [...document.querySelectorAll(".pj-main c-empty button")].find((b) => b.textContent === "Try again")?.click(); ${wait}`);
      const then = await read();
      if (!full.every(([w]) => then.includes(w))) found.push(`${name}: Try again shows ${JSON.stringify(then.slice(0, 80))}`);
    }
    // one report refused is not a team without cycles, nor money kept from it
    await p.run(`window.__mode = "full"; window.__no = "cycle"; import("./app.js").then(async (m) => { (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place: { kind: "reports", team: "T" } }); return ${wait}; })`);
    const reports = await read();
    if (reports.includes("Cycles are off") || !reports.includes(why) || !reports.includes("progress")) found.push(`a refused cycle report says ${JSON.stringify(reports.slice(0, 200))}`);
    // a long list of hours starts with the newest and shows the rest when asked
    const hours = await p.run(`window.__no = ""; window.__times = 700; import("./app.js").then(async (m) => {
      m.go("projects", { place: { kind: "time", team: "T" } }); await ${wait};
      const count = () => document.querySelectorAll("button.pj-link").length, more = () => [...document.querySelectorAll(".pj-main button")].find((b) => b.textContent.startsWith("Show more"));
      const said = [count(), more()?.textContent]; more()?.click(); said.push(count()); more()?.click(); return [...said, count(), !more()].join(); })`);
    if (hours !== "300,Show more (401),600,701,true") found.push(`701 entries of time are shown as ${hours}`);
    // a long list is as high as its rows before they are drawn, and a key press goes to one far down
    const long = await p.run(`window.__times = 0; window.__many = 400; import("./app.js").then(async (m) => {
      (await import("./screens/projects/projects.js")).forgetSession(); m.go("projects", { place: { kind: "list", team: "T", scope: "" } }); await ${wait};
      [...document.querySelectorAll(".pj-bar button")].find((b) => b.textContent === "List")?.click(); await ${wait};
      const all = [...document.querySelectorAll(".pj-list .pj-row")], heads = [...document.querySelectorAll(".pj-group")].reduce((n, g) => n + g.offsetHeight, 0);
      const list = document.querySelector(".pj-list"), high = list.offsetHeight - parseFloat(getComputedStyle(list).paddingBottom) - heads;
      const place = () => Math.round(document.querySelector(\`.pj-row[data-id="\${all.at(-2).dataset.id}"]\`).getBoundingClientRect().top);
      all.at(-2).scrollIntoView({ block: "center" }); await ${wait}; const was = place();
      all.at(-2).querySelector(".pj-pick-box").click(); await ${wait}; const moved = place() - was;
      document.dispatchEvent(new KeyboardEvent("keydown", { key: "j", bubbles: true })); await ${wait};
      const at = document.querySelector(".pj-row.cursor"), r = at?.getBoundingClientRect();
      return [all.length, Math.abs(high - 14400) < 3, moved, at?.dataset.id === all.at(-1).dataset.id, r?.height, r?.bottom < innerHeight + 1].join(); })`);
    if (long !== "400,true,0,true,36,true") found.push(`a list of 400 says ${long}`);
    return found;
  },
});
