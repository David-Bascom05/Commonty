// The guides against the walk's screens: what a guide says to press is on the
// screen it has led to by then, not only somewhere in the app.
//   WALK_NAMES=names.json commonty-app --walk       (app/tauri/src/walk_names.js)
//   node tests/web/guide-walk.mjs names.json...     the sections those walked
// app/check-native-ui.sh runs both; the rules are tested in guide.test.mjs.
import { readFileSync, readdirSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath, pathToFileURL } from "node:url";

// from one name to the next, where the guide is right and the walk goes
// another way. One that the walk does show is a fault too: it is to go
const NOT_WALKED = [
  // [guide, from, name, how the walk goes]
  ["apps/computers/delete", "More", "Delete", "deletes no computer"],
  ["apps/computers/delete", "Restore", "Start", "restores no computer"],
  ["apps/git/compare", "Commits", "Files", "to a pull request's files from Pull requests, as the sentence says"],
  ["apps/music/playlist-folders", "New folder", "Create", "opens the menu and makes no folder"],
  ["apps/pages/files-and-photos", "File from Files", "Search files", "opens the list of files without typing /file"],
  ["apps/projects/delete-and-undo", "Open", "Restore", "to the deleted issues by Ctrl K"],
  ["apps/projects/gantt", "Set a start", "Duration", "to an issue from a list, not from its bar"],
  ["apps/projects/projects", "Add", "Milestone", "to an issue from a list, not after making a milestone"],
  ["apps/projects/roadmap", "Target", "Create", "makes no initiative"],
  ["apps/projects/time", "Start timer", "Time", "starts no timer"],
  ["apps/projects/time", "Time", "Stop", "starts no timer"],
  ["start-here/add-a-device", "Add a device", "Scan a code from your computer", "is on one device: this is the other's"],
  ["start-here/add-a-device", "Scan a code from your computer", "Approve", "is on one device: this is the other's"],
];

// a walk's screens, each with the one before it. `on`: where one is there, by
// its headings, its open tab and what was pressed to come to it
export function read(json) {
  const { sections, looks } = JSON.parse(json);
  if (!looks?.length) throw new Error("the walk wrote down no screen");
  const all = looks.map((l) => ({ ...l, names: new Set(l.names), on: new Set([...l.at, ...l.pressed.flat()]) }));
  all.forEach((l, i) => { l.before = all[i - 1]; });
  return { sections, looks: all };
}

const PHONE = /^(On a phone|In a narrow window|In a smaller window)\b/;
// between names of one kind: "**List**, **Board** or **Calendar**", "**Name** and a **Start**"
const BESIDE = /^,? ?$|^,? and( an?| the)? $|^[^.:]*\bor $/;

// a guide's numbered steps, list by list: each name in bold with what is
// written before it since the last one, its sentence's beginning, and its line
export function steps(body) {
  const lists = [];
  let list = null, code = false;
  for (const line of body.split("\n")) {
    if (line.startsWith("```")) code = !code;
    if (code) continue;
    if (/^1\. /.test(line)) lists.push(list = []);
    else if (line.trim() && !/^(\d+\. |\s)/.test(line)) list = null;
    if (!list || !/^\d+\. /.test(line)) continue;
    const text = line.replace(/^\d+\. /, "");
    let end = 0;
    for (const m of text.matchAll(/\*\*([^*]+)\*\*/g)) {
      const sentence = text.slice(0, m.index).split(/(?<=[.!?]\**) /).at(-1);
      list.push({ name: m[1], lead: text.slice(end, m.index), first: !text.slice(0, m.index).includes("**"), phone: PHONE.test(sentence) });
      end = m.index + m[0].length;
    }
  }
  return lists;
}

// what is wrong with guide `id` on the walk's screens, and what it names that
// the walk never shows. `apps`: an app's name -> its section
export function follow(id, body, { sections, looks }, apps) {
  const [top, folder] = id.split("/");
  const own = top === "apps" ? [...apps].find(([, key]) => key === folder)?.[0] : "Settings";
  const wrong = [], unseen = [];
  for (const list of steps(body)) {
    // `last`: the names one is at, more than one after a choice; `group`: those before it
    let app = own, home = false, last = [], group = [];
    for (const [i, step] of list.entries()) {
      const { name, lead, first, phone } = step;
      // to an app: "Open **Git**", or Settings by the menu at the top right
      if (first && apps.has(name) && /^(On [^,.]+, )?(open|in) $/i.test(lead) && (name !== "Settings" || own === "Settings")
        || name === "Settings" && /\b(top right|your initial)\b/.test(lead)) {
        [app, home, last, group] = [name, true, [], []];
        continue;
      }
      if (!sections.includes(apps.get(app))) continue;
      // before anyone is in there is no app
      const here = looks.filter((l) => (l.app === app || app === "Settings" && !l.app) && !(phone && l.wide));
      const shown = here.filter((l) => l.names.has(name));
      if (!shown.length) { unseen.push(name); if (!phone) [last, home] = [[], false]; continue; }
      const beside = !first && BESIDE.test(lead), froms = beside ? group : last;
      if (froms.length) {
        // a place (a tab, a page) is open when the next is there; a field or
        // a button is on the same screen as the next, or was on the one before
        const fits = froms.map((from) => (here.some((l) => l.at.includes(from) && l.pressed.flat().includes(from))
          ? (l) => l.on.has(from) || l.before?.on.has(from) : (l) => l.names.has(from) || l.on.has(from) || l.before?.names.has(from)));
        const next = list[i + 1]?.name;
        // where the step after is never shown either, the walk was not there
        const walked = !next || apps.has(next) || here.some((l) => l.names.has(next));
        if (!shown.some((l) => fits.some((f) => f(l))) && walked) wrong.push({ id, from: froms.at(-1), name, why: `where "${froms.at(-1)}" leads, there is no "${name}"` });
      } else if (home && /^,? ?(and|then)? ?(then )?(click|press|choose|tap)? ?$/.test(lead)) {
        // the app as it opens
        const opens = here.filter((l) => l.before && l.before.app !== l.app);
        const at = new Set(opens.map((l) => l.at.join("\n")));
        if (!here.some((l) => at.has(l.at.join("\n")) && l.names.has(name))) wrong.push({ id, from: app, name, why: `${app} opens without "${name}"` });
      }
      if (phone) continue;
      if (beside) last = [...last, name]; else [group, last] = [last, [name]];
      home = false;
    }
  }
  return { wrong, unseen };
}

const here = fileURLToPath(new URL("../..", import.meta.url));
const appsOf = (web) => new Map([...[...readFileSync(join(web, "apps.js"), "utf8").matchAll(/\{ key: "(\w+)", name: "([^"]+)"/g)].map((m) => [m[2], m[1]]), ["Settings", "settings"]]);

function main(files) {
  const guide = join(here, "docs", "guide"), apps = appsOf(join(here, "app", "web"));
  const walks = files.map((f) => read(readFileSync(f, "utf8")));
  const walk = { sections: [...new Set(walks.flatMap((w) => w.sections))], looks: walks.flatMap((w) => w.looks) };
  const wrong = [], unseen = [], left = new Set(NOT_WALKED);
  let guides = 0;
  for (const f of readdirSync(guide, { recursive: true }).map((x) => x.replace(/\\/g, "/")).filter((x) => x.endsWith(".md") && !x.startsWith("developers/")).sort()) {
    const id = f.slice(0, -3), got = follow(id, readFileSync(join(guide, f), "utf8"), walk, apps);
    guides++;
    for (const w of got.wrong) {
      const known = NOT_WALKED.find(([page, from, name]) => page === w.id && from === w.from && name === w.name);
      if (known) left.delete(known); else wrong.push(`${w.id}: ${w.why}`);
    }
    unseen.push(...got.unseen.map((n) => `${id}: ${n}`));
    // an exception for a guide that is not there (yet) stays
    for (const e of [...left]) if (e[0] === id && !walk.sections.includes(id.startsWith("apps/") ? id.split("/")[1] : "settings")) left.delete(e);
  }
  const ids = new Set(readdirSync(guide, { recursive: true }).map((x) => x.replace(/\\/g, "/").replace(/\.md$/, "")));
  for (const e of left) if (ids.has(e[0])) wrong.push(`${e[0]}: the walk does go from "${e[1]}" to "${e[2]}": take it out of NOT_WALKED (tests/web/guide-walk.mjs)`);
  if (process.env.GUIDE_UNSEEN) console.log(unseen.map((u) => `not on the walk: ${u}`).join("\n"));
  console.log(`guides: ${guides} followed over ${walk.looks.length} screens (${walk.sections.join(", ")}); ${unseen.length} names are on no screen of the walk (GUIDE_UNSEEN=1 lists them)`);
  for (const w of wrong) console.error(`guides: ${w}`);
  if (wrong.length) console.error("guides: correct the guide; where it is right and the walk goes another way, say so in NOT_WALKED (tests/web/guide-walk.mjs)");
  return wrong.length ? 1 : 0;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) process.exitCode = main(process.argv.slice(2));
