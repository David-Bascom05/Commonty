"use strict";

import { monty } from "../kit/monty.js";

// What Monty offers to do (core/monty/src/does.rs has the list and checks
// it), in this window: the card says all of it, and what the card said is what
// is done, after the member's press. The words are a model's: only ever text.

const APPS = { files: ["Files", "files", (q) => ({ view: "search", query: q })], mail: ["Mail", "mail", (q) => ({ folder: "inbox", query: q })], pages: ["Pages", "pages", (q) => ({ query: q })],
  git: ["Git", "git", (q) => ({ to: `/search?q=${encodeURIComponent(q)}`, query: q })] };
const WEEK = ["sunday", "monday", "tuesday", "wednesday", "thursday", "friday", "saturday"];
const NEW = "new";

// what of the list this window can do now. `on`: whether a screen is there and
// its app on; an organisation's space has no pages, and a phone writes no issues
export function able(on, inSpace = false, readOnly = false) {
  return [Object.values(APPS).some(([, screen]) => on(screen)) && "search", on("pages") && !inSpace && "pages.new", on("git") && !readOnly && "git.new-issue", on("pages") && !inSpace && "pages.new-event", here?.can && "translate"].filter(Boolean);
}

const OPEN = { "photos.select-in": "Select in the photo", "photos.take-out": "Take out of the photo", "photos.background": "Change the background", "photos.sharper": "Make the photo clearer", "photos.light": "Make the photo lighter or darker" };

const MONTHS = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

// the day that is meant, on this device's calendar: [year, month, day]; null: there is none
export function dayOf(word, now = new Date()) {
  const [y, m, d] = [now.getFullYear(), now.getMonth(), now.getDate()];
  const at = (yy, mm, dd) => { const x = new Date(yy, mm, dd); return [x.getFullYear(), x.getMonth() + 1, x.getDate()]; };
  const real = (yy, mm, dd) => { const x = at(yy, mm - 1, dd); return x[1] === mm && x[2] === dd ? x : null; };
  word = word.toLowerCase();
  if (word === "today") return at(y, m, d);
  if (word === "tomorrow") return at(y, m, d + 1);
  // the next one: on a Friday, "friday" is in a week
  if (WEEK.includes(word)) return at(y, m, d + ((WEEK.indexOf(word) - now.getDay() + 6) % 7) + 1);
  if (/^\+\d{1,2}$/.test(word)) return at(y, m, d + Number(word));
  const [, dd, month, yy] = /^(\d{1,2}) ([a-z]+)(?: (\d{4}))?$/.exec(word) ?? [];
  const mm = MONTHS.indexOf(month) + 1;
  if (!mm) return null;
  if (yy) return real(+yy, mm, +dd);
  // the next time there is such a day: 29 February may be years away
  for (let n = 0; n < 9; n++) {
    const x = real(y + n, mm, +dd);
    if (x && (n || new Date(y, mm - 1, +dd) >= new Date(y, m, d))) return x;
  }
  return null;
}

const said = ([y, m, d]) => new Date(y, m - 1, d).toLocaleDateString(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });

// the card: { title, button, lines, body, pick: async () => { label, options, value } }; null: it can't be done
export function card(action, a, on, now = new Date()) {
  // in the photo that is open: what is asked for, said once more
  if (OPEN[action] && monty.can().includes(action)) return { title: OPEN[action], button: "Do it", lines: Object.values(a) };
  if (action === "search") {
    const app = APPS[a.in];
    return app && on(app[1]) ? { title: `Search ${app[0]}`, button: "Search", lines: [a.for] } : null;
  }
  if (action === "pages.new") return { title: "Make a page", button: "Make it", lines: [a.title], body: a.text };
  if (action === "git.new-issue") return { title: "Make an issue", button: "Make it", lines: [a.title], body: a.text, pick: () => repositories(a.repository) };
  if (action === "pages.new-event") {
    const day = dayOf(a.day, now);
    return day ? { title: "Make an event", button: "Make it", lines: [a.title, said(day) + (a.time ? `, ${a.time}` : "")], day, pick: calendars } : null;
  }
  if (action === "translate") {
    const into = here?.tongues.find(([code]) => code.toLowerCase() === (a.into ?? here.to).toLowerCase());
    return into ? { title: "Translate", button: "Translate", lines: [`Into ${into[1]}`], body: a.text, into: into[0] } : null;
  }
  return null;
}

// the app's commands, as `mount` was given them
let ask = null, here = null;
export const asks = (invoke) => { ask = (command, action) => invoke(command, { action }); };
// whether this device translates, and into what: asked before each message, as the person's own language may have changed
export async function translates() { here = await ask("translation", { do: "able" }).catch(() => null /* not offered, then */); }

// on this device, and what comes out is shown in the window alone
async function translation(text, to) {
  const lines = text.split("\n"), out = [];
  // the files come where their size is said, at the press of the apps' own Translate
  if (!(await ask("translation", { do: "able" })).files?.ready) throw new Error("The translation files aren't here yet. Press Translate in Mail, Pages or Files once.");
  let s = await ask("translation", { do: "ask", lines, to });
  const { id } = s;
  for (;;) {
    if (s.error) throw new Error(s.error);
    s.lines.forEach((l, i) => { out[s.at + i] = l; });
    if (!s.working) break;
    await new Promise((done) => setTimeout(done, 150));
    s = await ask("translation", { do: "more", id, at: Math.max(0, out.findLastIndex(Boolean)) });
  }
  await ask("translation", { do: "stop", id }).catch(() => { /* locked meanwhile: it is gone already */ });
  return out.join("\n").trim();
}

async function repositories(named = "") {
  const all = (await ask("git", { do: "repos" })).map((r) => r.name);
  if (!all.length) throw new Error("You have no repository yet");
  const mine = all.find((r) => r.toLowerCase() === named.split("/").pop().toLowerCase());
  return { label: "Repository", options: all.map((r) => ({ value: r, label: r })), value: mine ?? all[0] };
}

// a calendar is a database of Pages shown as one
async function calendars() {
  const { tree } = await ask("pages", { do: "open" });
  const found = [];
  for (const p of tree.filter((n) => n.kind === "database" && n.section === "private").slice(0, 40)) {
    const d = await ask("pages", { do: "db_read", page: p.id, inside: true });
    const view = d.views.find((v) => v.type === "calendar"), dates = d.columns.filter((c) => c.type === "date");
    const date = dates.find((c) => c.id === view?.date) ?? dates[0];
    if (view && date) found.push({ value: `${p.id}\n${date.id}`, label: p.title || "Untitled" });
  }
  const best = found.find((f) => /calend|kalend|agenda/i.test(f.label)) ?? found[0];
  return { label: "Calendar", options: [...found, { value: NEW, label: "New: Calendar" }], value: best?.value ?? NEW };
}

const id = () => crypto.randomUUID().replace(/-/g, "").slice(0, 12);

async function event(a, day, where) {
  let [page, column] = where.split("\n");
  if (where === NEW) {
    page = (await ask("pages", { do: "add_page", section: "private", kind: "database" })).id;
    const { columnId } = await import("../screens/pages/fields.js");
    column = columnId();
    await ask("pages", { do: "db_edit", page, edits: [{ do: "add_column", column, def: { name: "Date", type: "date" } }, { do: "set_view", view: "first", set: { type: "calendar" } }] });
    await ask("pages", { do: "edit", page, edits: [{ do: "set_title", title: "Calendar" }] });
  }
  const row = id();
  // a day has no hour there: it stands before the name
  await ask("pages", { do: "db_edit", page, edits: [{ do: "add_row", row }, { do: "set_cell", row, prop: "name", value: a.time ? `${a.time} ${a.title}` : a.title }, { do: "set_cell", row, prop: column, value: { date: Date.UTC(day[0], day[1] - 1, day[2]) } }] });
  return page;
}

// done as the card said: what to say, and what to open. `picked`: the member's choice on it
export async function run(action, a, c, picked) {
  if (OPEN[action]) return { text: await monty.does(action, a) };
  if (action === "search") return { go: [APPS[a.in][1], APPS[a.in][2](a.for)] };
  if (action === "pages.new") {
    // its title is the first heading, whatever else it says
    const made = await ask("pages", { do: "import", section: "private", markdown: `# ${a.title}\n\n${a.text ?? ""}` });
    return { text: `Made the page “${a.title}”.`, open: ["pages", { page: made.id }] };
  }
  if (action === "git.new-issue") {
    const { issue } = await import("../screens/git/inapp.js");
    return { text: `Made the issue “${a.title}” in ${picked}.`, open: ["git", { to: await issue(picked, a.title, a.text ?? "") }] };
  }
  if (action === "translate") return { text: await translation(a.text, c.into) };
  const page = await event(a, c.day, picked);
  return { text: `Made the event “${a.title}”.`, open: ["pages", { page, month: `${c.day[0]}-${String(c.day[1]).padStart(2, "0")}` }] };
}
