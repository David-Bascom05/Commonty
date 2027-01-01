// Every page of an app, reached and left as a person would: from its first
// page by the links that show, and each page opened by itself has a link to
// its parent (docs/design/git.md, Pages). The verdict is the page's text.
//
// An app joins by an entry in APPS: how a screen is drawn with made-up data,
// its parent, where it starts and one address of every kind of page.
// `unreached` and `stuck` are today's gaps: a new one fails, and so does one
// that is mended and still listed
import { APPS } from "./crawl-apps.js";

const settle = () => new Promise((done) => setTimeout(done, 30));
const MOST_PAGES = 200;

async function open(app, href, box) {
  const screen = app.render(href);
  box.replaceChildren(screen);
  await settle();
  // the links a person can see and press: not past the edge of the window,
  // but behind a "More" that shows
  const seen = (a) => a.getClientRects().length && getComputedStyle(a).visibility !== "hidden" && a.getBoundingClientRect().left < innerWidth - 8;
  return [...box.querySelectorAll("a[href]")].filter((a) => seen(a) || (a.hidden && [...a.parentNode.querySelectorAll(":scope > .more")].some(seen)))
    .map((a) => a.getAttribute("href")).filter((h) => h.startsWith("/"));
}

async function crawl(app, box) {
  const bad = [];
  const seen = new Set();
  const todo = [...app.roots];
  while (todo.length && seen.size < MOST_PAGES) {
    const href = todo.shift();
    if (seen.has(href)) continue;
    seen.add(href);
    for (const next of await open(app, href, box)) if (!seen.has(next)) todo.push(next);
  }
  const kinds = new Set([...seen].map(app.kind));
  const unreached = [];
  const stuck = [];
  for (const href of app.pages) {
    const kind = app.kind(href);
    const links = await open(app, href, box);
    if (!kinds.has(kind)) unreached.push(kind);
    const parent = app.up(href);
    if (parent !== null && !links.includes(parent)) stuck.push(kind);
  }
  const compare = (found, known, what) => {
    for (const k of found) if (!known.includes(k)) bad.push(`${app.name}: ${k} ${what}`);
    for (const k of known) if (!found.includes(k)) bad.push(`${app.name}: ${k} no longer ${what}: take it off the list`);
  };
  compare(unreached, app.unreached, "cannot be reached");
  compare(stuck, app.stuck, "has no link to its parent");
  return { bad, said: `${app.name}: ${app.pages.length} kinds of page, ${seen.size} addresses followed` };
}

const box = document.getElementById("box");
const lines = [];
let failed = false;
for (const app of APPS) {
  try {
    const { bad, said } = await crawl(app, box);
    lines.push(said, ...bad);
    failed ||= bad.length > 0;
  } catch (e) {
    failed = true;
    lines.push(`${app.name}: ${e.stack ?? e}`);
  }
}
box.replaceChildren();
document.getElementById("out").textContent = `${failed ? "CRAWL FAILED" : "CRAWL OK"}\n${lines.join("\n")}`;
