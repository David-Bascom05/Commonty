// Builds commonty.org into a folder of static files:
//   node build.mjs <out> <release.json>
// release.json is release.mjs's shape (deploy.sh fetches it). Pages are
// pages/*.html with {{key}} (escaped), {{{key}}} (as is), {{> partial}} and
// {{logo:<name>:<colour>:<size>}}; the docs are docs/guide/*.md and the
// policy docs/policies/privacy.md, in the small Markdown below
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import { headersFile } from "./headers.mjs";
import { KINDS, REPO, longDate, megabytes } from "./release.mjs";
import { around, folders, frontMatter, resolve, sections } from "../../app/web/screens/docs/guide.js";
import { passages } from "../../app/web/screens/docs/find.js";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, "..", "..");
const EDIT = `https://github.com/${REPO}/edit/main/`;

export const escape = (s) => String(s).replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" })[c]);

// ---- Markdown: headings, paragraphs, lists and lists in them, fenced code, a "> " note,
// **bold**, *em*, `code` and [links](url), the site's own written in full
// (https://commonty.org/...) so the repository's link check passes them;
// nothing else is meant to be in it
// code as text; a workflow's `${{ }}` is not one of our templates' `{{ }}`
const codeText = (s) => escape(s).replace(/\{\{/g, "&#123;&#123;");

function inline(text) {
  const parts = text.split(/(`[^`]+`)/);
  return parts.map((p) => {
    if (p.startsWith("`") && p.endsWith("`") && p.length > 1) return `<code>${codeText(p.slice(1, -1))}</code>`;
    return escape(p)
      .replace(/\*\*(.+?)\*\*/g, "<b>$1</b>")
      .replace(/\*(.+?)\*/g, "<em>$1</em>")
      .replace(/!\[([^\]]*)\]\(([^)\s]+)\)/g, '<img src="$2" alt="$1" loading="lazy">')
      .replace(/\[([^\]]+)\]\(([^)\s]+)\)/g, (_, t, u) => `<a href="${u.replace(/^https:\/\/commonty\.org\//, "/")}">${t}</a>`);
  }).join("");
}

export const slug = (s) => s.toLowerCase().replace(/<[^>]+>/g, "").replace(/&[a-z#0-9]+;/g, "").replace(/[^a-z0-9]+/g, "-").replace(/^-|-$/g, "");

const NOTE_ICON = '<svg width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="#6B4510" stroke-width="2" aria-hidden="true"><circle cx="12" cy="12" r="9"/><path d="M12 8v5M12 16h.01"/></svg>';

export { frontMatter };

const ITEM = /^(- |\d+\. )/;

// The list that begins at line `i`: its html, its words and the line after it.
// What is indented under an item is a list of its own or more of its words; a
// numbered list that goes on after something else keeps its numbers
function list(lines, i) {
  const ordered = lines[i][0] !== "-";
  const first = ordered ? parseInt(lines[i], 10) : 1;
  const items = [], words = [];
  while (i < lines.length && ITEM.test(lines[i])) {
    const said = [lines[i++].replace(ITEM, "")];
    const under = [];
    for (; i < lines.length && /^ {2,}\S/.test(lines[i]); i++) {
      const l = lines[i].trim();
      if (ITEM.test(l)) under.push(l);
      else if (under.length) under[under.length - 1] += ` ${l}`;
      else said.push(l);
    }
    const [inner, innerWords] = under.length ? list(under, 0) : ["", ""];
    items.push(`<li>${inline(said.join(" "))}${inner}</li>`);
    words.push(...said, ...(innerWords ? [innerWords] : []));
  }
  const tag = ordered ? "ol" : "ul";
  return [`<${tag}${first === 1 ? "" : ` start="${first}"`}>${items.join("")}</${tag}>`, words.join(" "), i];
}

// html, the h2s for "On this page", the first paragraph's text, and plain text
export function markdown(src) {
  const lines = src.replace(/\r/g, "").split("\n");
  const out = [], headings = [], text = [];
  let intro = null;
  let i = 0;
  const para = [];
  const flush = () => {
    if (!para.length) return;
    const t = para.join(" ");
    text.push(t);
    out.push(intro === null && !headings.length ? `<p class="intro">${inline(t)}</p>` : `<p>${inline(t)}</p>`);
    if (intro === null) intro = t;
    para.length = 0;
  };
  while (i < lines.length) {
    const line = lines[i];
    if (line.startsWith("```")) {
      flush();
      const code = [];
      for (i++; i < lines.length && !lines[i].startsWith("```"); i++) code.push(lines[i]);
      if (i >= lines.length) throw new Error("unclosed code block");
      out.push(`<pre><code>${codeText(code.join("\n"))}</code></pre>`);
      text.push(code.join(" "));
      i++;
      continue;
    }
    const h = /^(#{2,3}) (.+)$/.exec(line);
    if (h) {
      flush();
      const level = h[1].length, html = inline(h[2]), id = slug(html);
      if (level === 2) headings.push({ id, html });
      out.push(`<h${level} id="${id}">${html}</h${level}>`);
      text.push(h[2]);
      i++;
      continue;
    }
    if (line.startsWith("> ")) {
      flush();
      const note = [];
      for (; i < lines.length && lines[i].startsWith("> "); i++) note.push(lines[i].slice(2));
      out.push(`<div class="note" role="note">${NOTE_ICON}<p>${inline(note.join(" "))}</p></div>`);
      text.push(note.join(" "));
      continue;
    }
    // a table: a header, the line of dashes, and rows of as many cells
    if (line.startsWith("|") && /^\|( ?-+ ?\|)+$/.test(lines[i + 1] ?? "")) {
      flush();
      const cells = (l) => l.trim().slice(1, -1).split(/(?<!\\)\|/).map((c) => c.trim().replace(/\\\|/g, "|"));
      const head = cells(line), rows = [];
      for (i += 2; i < lines.length && lines[i].startsWith("|"); i++) {
        const row = cells(lines[i]);
        if (row.length !== head.length) throw new Error(`a table's row of another length: ${lines[i]}`);
        rows.push(row);
      }
      const tr = (tag, row) => `<tr>${row.map((c) => `<${tag}>${inline(c)}</${tag}>`).join("")}</tr>`;
      // scrolls by itself in a narrow window: focusable, for the keyboard
      out.push(`<div class="table" tabindex="0"><table><thead>${tr("th", head)}</thead><tbody>${rows.map((x) => tr("td", x)).join("")}</tbody></table></div>`);
      text.push([head, ...rows].flat().join(" "));
      continue;
    }
    if (ITEM.test(line)) {
      flush();
      const [html, words, next] = list(lines, i);
      out.push(html);
      text.push(words);
      i = next;
      continue;
    }
    if (/^# /.test(line)) throw new Error(`use front matter for the title: ${line}`);
    if (line.trim() === "") flush();
    else para.push(line.trim());
    i++;
  }
  flush();
  return { html: out.join("\n"), headings, intro: intro ?? "", text: text.join(" ") };
}

// ---- templates
export function render(template, values, partials, logos) {
  let s = template;
  for (let n = 0; n < 5 && s.includes("{{>"); n++) {
    s = s.replace(/\{\{> ([\w-]+)\}\}/g, (_, p) => {
      if (!(p in partials)) throw new Error(`no partial ${p}`);
      return partials[p].trimEnd();
    });
  }
  s = s.replace(/\{\{logo:([\w-]+):(#[0-9A-Fa-f]{6}):(\d+)\}\}/g, (_, name, colour, size) => {
    const svg = logos[name];
    if (!svg) throw new Error(`no logo ${name}`);
    const title = /<title>([^<]*)<\/title>/.exec(svg)[1].replace(/ 11$/, "");
    const d = /<path d="([^"]+)"/.exec(svg)[1];
    return `<svg width="${size}" height="${size}" viewBox="0 0 24 24" role="img" aria-label="${escape(title)}"><path d="${d}" fill="${colour}"/></svg>`;
  });
  s = s.replace(/\{\{\{(\w+)\}\}\}/g, (_, k) => {
    if (!(k in values)) throw new Error(`no value ${k}`);
    return values[k];
  });
  s = s.replace(/\{\{(\w+)\}\}/g, (_, k) => {
    if (!(k in values)) throw new Error(`no value ${k}`);
    return escape(values[k]);
  });
  if (/\{\{/.test(s)) throw new Error(`unfilled: ${/\{\{[^}]*\}\}/.exec(s)[0]}`);
  return s;
}

const fingerprint = (bytes) => createHash("sha256").update(bytes).digest("hex").slice(0, 10);

function readDir(dir, ext) {
  const o = {};
  for (const f of readdirSync(dir)) if (f.endsWith(ext)) o[f.slice(0, -ext.length)] = readFileSync(join(dir, f), "utf8");
  return o;
}

// the release's values for the pages: <kind>_url, _mb, _name; sums
export function releaseValues(rel) {
  const v = { version: rel.version, date: longDate(rel.date), dateIso: rel.date.slice(0, 10), notes: rel.notes };
  for (const kind of KINDS) {
    const f = rel.files[kind];
    if (!f) throw new Error(`release has no ${kind}`);
    if (!/^[0-9a-f]{64}$/.test(f.sha256 ?? "")) throw new Error(`${f.name} is not signed`);
    v[`${kind}_url`] = f.url;
    v[`${kind}_mb`] = megabytes(f.size);
    v[`${kind}_name`] = f.name;
    v[`${kind}_ext`] = /\.app\.tar\.gz$/.test(f.name) ? ".app.tar.gz" : f.name.slice(f.name.lastIndexOf("."));
  }
  // every file offered is signed (release.mjs)
  v.sums = KINDS.map((k) => `${rel.files[k].name}\n${rel.files[k].sha256}`).join("\n\n");
  return v;
}

export function build(out, rel, { root = ROOT } = {}) {
  const pages = readDir(join(HERE, "pages"), ".html");
  const partials = readDir(join(HERE, "partials"), ".html");
  const logos = readDir(join(HERE, "static"), ".svg");
  if (existsSync(out)) rmSync(out, { recursive: true });
  mkdirSync(join(out, "assets"), { recursive: true });

  // fingerprinted assets
  const asset = (name, bytes) => {
    const dot = name.lastIndexOf(".");
    const fp = `${name.slice(0, dot)}.${fingerprint(bytes)}${name.slice(dot)}`;
    writeFileSync(join(out, "assets", fp), bytes);
    return fp;
  };
  const css = asset("site.css", readFileSync(join(HERE, "static", "site.css")));
  const js = asset("site.js", readFileSync(join(HERE, "static", "site.js")));
  // the docs' search, the app's own
  const find = `/assets/${asset("find.js", readFileSync(join(root, "app", "web", "screens", "docs", "find.js")))}`;
  // made by app/logo/generate.py
  const icon = asset("icon.svg", readFileSync(join(HERE, "static", "icon.svg")));
  const touch = asset("apple-touch-icon.png", readFileSync(join(HERE, "static", "apple-touch-icon.png")));
  const social = asset("social.png", readFileSync(join(HERE, "static", "social.png")));
  // fonts keep their names: the stylesheet asks for them by name
  const fonts = join(root, "app", "web", "fonts");
  for (const f of ["PublicSans.woff2", "IBMPlexMono-Medium.woff2", "IBMPlexMono-SemiBold.woff2", "OFL.txt"]) {
    copyFileSync(join(fonts, f), join(out, "assets", f));
  }

  const r = releaseValues(rel);
  const releaseJson = JSON.stringify(rel).replace(/</g, "\\u003c");
  const base = { ...r, css, js, icon, touch, social, width: "", releaseJson };
  const files = {};
  const page = (path, template, values) => {
    const html = render(pages[template], { ...base, ...values, path }, partials, logos);
    const file = path === "/404" ? "404.html" : join(path.slice(1), "index.html");
    files[file] = html;
  };

  page("/", "index", { title: "Commonty: keep it yours", description: "Files, photos, films, mail and code, locked on your own devices and kept on boxes in your friends' homes. Free and open source.", theme: "#070D18" });
  page("/download/", "download", { title: "Download Commonty", description: `Commonty ${rel.version} for Windows, macOS, Linux and Android. Free and open source.`, theme: "#16304F", width: "w1120" });
  page("/box/", "box", { title: "Run a box · Commonty", description: "Turn a spare computer into a box for your Commonty.", theme: "#070D18", width: "w1180" });
  page("/privacy/", "privacy", { title: "Privacy · Commonty", description: "What nobody but you can read, and the few things that can be seen.", theme: "#070D18", width: "w1100" });
  page("/404", "404", { title: "Not found · Commonty", description: "This page doesn't exist.", theme: "#070D18" });

  // where a signed-in device's QR code leads when the app did not open it
  page("/add/", "add", { title: "Add a device · Commonty", description: "Add this device to your Commonty.", theme: "#070D18" });

  // the policy
  const policySrc = readFileSync(join(root, "docs", "policies", "privacy.md"), "utf8");
  const pol = frontMatter(policySrc);
  const polMd = markdown(pol.body);
  page("/privacy/policy/", "policy", { title: `${pol.meta.title} · Commonty`, description: pol.meta.description, theme: "#16304F", heading: pol.meta.title, body: polMd.html, width: "w1120" });

  // the docs, in the order of docs/guide/order.json (the app's too)
  const guideDir = join(root, "docs", "guide");
  const order = JSON.parse(readFileSync(join(guideDir, "order.json"), "utf8"));
  const listed = sections(order);
  const written = readdirSync(guideDir, { recursive: true }).map((f) => f.replace(/\\/g, "/")).filter((f) => f.endsWith(".md"));
  const address = (id) => `/docs/${id.replace(/\/index$/, "")}/`;
  const ordered = listed.flatMap((s) => s.pages.map((id) => {
    const file = `${id}.md`;
    if (!written.includes(file)) throw new Error(`order.json names ${id}, which is not written`);
    const { meta, body } = frontMatter(readFileSync(join(guideDir, file), "utf8"));
    for (const k of ["title", "description"]) if (!meta[k]) throw new Error(`${file} has no ${k}`);
    const filled = body.replace(/\{\{(\w+)\}\}/g, (_, k) => {
      if (!(k in r)) throw new Error(`${file}: no value ${k}`);
      return r[k];
    });
    const md = markdown(filled);
    // a link to another guide's file is one to its page
    md.html = md.html.replace(/href="([^"]*\.md(?:#[^"]*)?)"/g, (all, link) => {
      const to = resolve(id, link);
      if (!to) return all;
      if (!written.includes(`${to.id}.md`)) throw new Error(`${file} links ${link}, which is not written`);
      return `href="${address(to.id)}${to.hash ? `#${to.hash}` : ""}"`;
    });
    // pictures lie beside the guides and are served from the same folders
    md.html = md.html.replace(/<img src="(?!https?:|\/)/g, `<img src="/docs/${id.slice(0, id.lastIndexOf("/") + 1)}`);
    return { id, file, ...meta, section: s.titles.join(" > "), md, passages: passages(filled) };
  }));
  const unlisted = written.filter((f) => !ordered.some((d) => d.file === f));
  if (unlisted.length) throw new Error(`not in order.json: ${unlisted.join(", ")}`);
  for (const f of readdirSync(guideDir, { recursive: true }).map(String).filter((x) => x.endsWith(".png"))) {
    mkdirSync(join(out, "docs", dirname(f)), { recursive: true });
    copyFileSync(join(guideDir, f), join(out, "docs", f));
  }
  // the sidebar: folders that open and close, those of the shown page open
  const tree = folders(order, new Map(ordered.map((d) => [d.id, d])));
  const list = (entries, d, shown) => `<ul>${entries.map((e) => `<li>${e.kids
    ? `<details data-folder="${escape(e.path)}"${shown.includes(e.path) ? " open" : ""}><summary>${escape(e.name)}</summary>${list(e.kids, d, shown)}</details>`
    : `<a href="${address(e.path)}"${e.path === d.id ? ' aria-current="page"' : ""}>${escape(e.name)}</a>`}</li>`).join("")}</ul>`;
  const index = [];
  ordered.forEach((d, n) => {
    const href = address(d.id);
    const shown = around(tree, d.id);
    const nav = `    ${list(tree, d, shown)}`;
    const toc = d.md.headings.length
      ? `    <ul>${d.md.headings.map((h) => `<li><a href="#${h.id}">${h.html}</a></li>`).join("")}</ul>`
      : "";
    const prev = ordered[n - 1], next = ordered[n + 1];
    page(href, "doc", {
      title: `${d.title} · Commonty Docs`, description: d.description, theme: "#16304F",
      heading: d.title, section: d.section, body: d.md.html, nav, toc, find,
      prev: prev ? `<a href="${address(prev.id)}">← ${escape(prev.title)}</a>` : "",
      next: next ? `<a href="${address(next.id)}">Next: ${escape(next.title)} →</a>` : "",
      edit: `${EDIT}docs/guide/${d.file}`,
    });
    // each heading's place on the page, by its words
    const ids = Object.fromEntries(d.passages.filter((p) => p.text === p.head).map((p) => [p.head, slug(escape(p.head))]));
    index.push({ title: d.title, place: d.section, url: href, description: d.description, ids, passages: d.passages });
  });
  if (!ordered.length) throw new Error("no docs");

  for (const [file, html] of Object.entries(files)) {
    mkdirSync(dirname(join(out, file)), { recursive: true });
    writeFileSync(join(out, file), html);
  }
  writeFileSync(join(out, "docs", "search.json"), JSON.stringify(index));
  // which Android app opens commonty.org/add links: the one the passkeys'
  // host names, for links only
  const links = JSON.parse(readFileSync(join(root, "app", "android", "assetlinks.json"), "utf8"))
    .map((l) => ({ ...l, relation: ["delegate_permission/common.handle_all_urls"] }));
  mkdirSync(join(out, ".well-known"), { recursive: true });
  writeFileSync(join(out, ".well-known", "assetlinks.json"), JSON.stringify(links));
    writeFileSync(join(out, "_headers"), headersFile());
  writeFileSync(join(out, "_redirects"), [["/docs/", ordered[0].id], ["/docs", ordered[0].id],
    // where the guides were before they had folders
    ["/docs/install/", "start-here/install"], ["/docs/join/", "start-here/join"], ["/docs/ci/", "developers/ci/failures"]]
    .map(([was, id]) => `${was} ${address(id)} 302\n`).join(""));
  // what the next deploy reads as its floor: never an older release
  writeFileSync(join(out, "version.json"), JSON.stringify({ version: rel.version }));
  writeFileSync(join(out, "robots.txt"), "User-agent: *\nAllow: /\n");
  return { files: Object.keys(files), docs: ordered.map((d) => d.id) };
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const [out, relFile] = process.argv.slice(2);
  if (!out || !relFile) {
    console.error("usage: node build.mjs <out> <release.json>");
    process.exit(2);
  }
  const res = build(out, JSON.parse(readFileSync(relFile, "utf8")));
  console.log(`built ${res.files.length} pages into ${out}`);
}
