import { el } from "./dom.js";

// Markdown drawn as the page's own elements, made one by one with text set
// as text: nothing in the source is ever read as markup. HTML in it is left
// out (its tags dropped, the words between kept), and a link is a link only
// when `opts.link(url)` gives it an address: by default http(s) and mailto
// only. `opts.image(src, alt)` may give an element for an image; by default
// an image is its alt text. Headings, paragraphs, lists (nested, ordered,
// tasks), quotes, fenced and indented code, rules, tables, and inline code,
// emphasis, strong, strikethrough, links and autolinks. `opts.typed`: words a
// person typed in the app, not a document: each line break stays one, a
// tag or comment is shown as the words it is, and a web address is a link
export function markdown(source, opts = {}) {
  const ctx = {
    link: opts.link ?? defaultLink,
    image: opts.image ?? null,
    typed: Boolean(opts.typed),
  };
  const plain = String(source ?? "").replace(/\r\n?/g, "\n");
  const text = ctx.typed ? plain : uncommented(plain);
  const out = document.createDocumentFragment();
  out.append(...blocks(text.split("\n"), ctx, 0));
  return out;
}

// Without its comments. The text may be anyone's (a repository's README):
// like everything here, in time that grows with its length, not its square
function uncommented(text) {
  let out = "";
  let from = 0;
  for (;;) {
    const open = text.indexOf("<!--", from);
    const close = open < 0 ? -1 : text.indexOf("-->", open + 4);
    if (close < 0) return out + text.slice(from);
    out += text.slice(from, open);
    from = close + 3;
  }
}

export function defaultLink(url) {
  const u = url.trim();
  return /^(https?:\/\/|mailto:)/i.test(u) ? u : null;
}

// No pattern here lets two neighbours take the same characters: a long run
// of them would be tried in every split
const FENCE = /^ {0,3}(`{3,}|~{3,}(?!~))\s*(?!\s)([^`\s]*)(?![^`\s])[^`]*$/;
const HEADING = /^ {0,3}(#{1,6})(?=[ \t]|$)/;
const RULE = /^ {0,3}([-*_])(?:[ \t]*\1){2,}[ \t]*$/;
const QUOTE = /^ {0,3}> ?(.*)$/;
const ITEM = /^( {0,3})([-*+]|\d{1,9}[.)])([ \t]+([\s\S]*))?$/;
const TABLE_SEP = /^(?: {0,3}\|)?\s*:?-+:?\s*(?:\|\s*:?-+:?\s*)*(?:\|\s*)?$/;
const SETEXT = /^ {0,3}(=+|-+)\s*$/;

function blocks(lines, ctx, depth) {
  const out = [];
  let i = 0;
  const blank = (l) => l === undefined || /^\s*$/.test(l);
  while (i < lines.length) {
    const line = lines[i];
    if (blank(line)) { i++; continue; }
    let m;
    if ((m = FENCE.exec(line))) {
      const fence = m[1];
      const body = [];
      i++;
      while (i < lines.length && !new RegExp(`^ {0,3}${fence[0] === "`" ? "`" : "~"}{${fence.length},}\\s*$`).test(lines[i])) body.push(lines[i++]);
      i++;
      out.push(el("pre", {}, el("code", { text: body.join("\n") })));
      continue;
    }
    if (/^( {4}|\t)/.test(line)) {
      const body = [];
      while (i < lines.length && (/^( {4}|\t)/.test(lines[i]) || (blank(lines[i]) && /^( {4}|\t)/.test(lines[i + 1] ?? "")))) {
        body.push(lines[i].replace(/^( {4}|\t)/, ""));
        i++;
      }
      out.push(el("pre", {}, el("code", { text: body.join("\n") })));
      continue;
    }
    if ((m = HEADING.exec(line))) {
      out.push(el(`h${m[1].length}`, {}, inline(headingText(line.slice(m[0].length)), ctx)));
      i++;
      continue;
    }
    if (RULE.test(line)) { out.push(el("hr")); i++; continue; }
    if (QUOTE.test(line)) {
      const body = [];
      while (i < lines.length && !blank(lines[i])) {
        const q = QUOTE.exec(lines[i]);
        body.push(q ? q[1] : lines[i]);
        i++;
      }
      out.push(el("blockquote", {}, depth < 8 ? blocks(body, ctx, depth + 1) : el("p", { text: body.join(" ") })));
      continue;
    }
    if ((m = ITEM.exec(line))) {
      const [list, next] = items(lines, i, ctx, depth);
      out.push(list);
      i = next;
      continue;
    }
    if (line.includes("|") && TABLE_SEP.test(lines[i + 1] ?? "") && lines[i + 1].includes("-")) {
      const head = cells(line);
      const align = cells(lines[i + 1]).map((c) => (/^:-+:$/.test(c) ? "center" : /-:$/.test(c) ? "right" : ""));
      i += 2;
      const rows = [];
      while (i < lines.length && !blank(lines[i]) && lines[i].includes("|")) rows.push(cells(lines[i++]));
      const cell = (tag, t, k) => {
        const c = el(tag, {}, inline(t ?? "", ctx));
        if (align[k]) c.className = `a-${align[k]}`;
        return c;
      };
      out.push(el("div", { className: "table" }, el("table", {},
        el("thead", {}, el("tr", {}, head.map((t, k) => cell("th", t, k)))),
        el("tbody", {}, rows.map((r) => el("tr", {}, head.map((_, k) => cell("td", r[k], k))))))));
      continue;
    }
    // a paragraph, to a blank line or a block that interrupts it
    const para = [line];
    i++;
    while (i < lines.length && !blank(lines[i]) && !FENCE.test(lines[i]) && !HEADING.test(lines[i]) && !QUOTE.test(lines[i])
      && !RULE.test(lines[i]) && !/^ {0,3}([-*+]|1[.)])[ \t]/.test(lines[i])) {
      if (SETEXT.test(lines[i])) break;
      para.push(lines[i++]);
    }
    if (i < lines.length && SETEXT.test(lines[i]) && !blank(lines[i])) {
      out.push(el(lines[i].trim()[0] === "=" ? "h1" : "h2", {}, inline(para.join(" "), ctx)));
      i++;
      continue;
    }
    out.push(el("p", {}, inline(para.join("\n"), ctx)));
  }
  return out;
}

// a heading's words: without the spaces around them, or the "#"s that close it
function headingText(s) {
  const space = (c) => c === " " || c === "\t";
  let a = 0;
  let b = s.length;
  while (a < b && space(s[a])) a++;
  while (b > a && space(s[b - 1])) b--;
  let c = b;
  while (c > a && s[c - 1] === "#") c--;
  if (c < b && (c === a || space(s[c - 1]))) b = c;
  while (b > a && space(s[b - 1])) b--;
  return s.slice(a, b);
}

function cells(line) {
  let s = line.trim();
  if (s.startsWith("|")) s = s.slice(1);
  if (s.endsWith("|") && !s.endsWith("\\|")) s = s.slice(0, -1);
  const out = [];
  let cur = "";
  for (let k = 0; k < s.length; k++) {
    if (s[k] === "\\" && s[k + 1] === "|") { cur += "|"; k++; }
    else if (s[k] === "|") { out.push(cur.trim()); cur = ""; }
    else cur += s[k];
  }
  out.push(cur.trim());
  return out;
}

// one list and the items in it, nested lists by their indent
function items(lines, start, ctx, depth) {
  const first = ITEM.exec(lines[start]);
  const ordered = /\d/.test(first[2]);
  const list = el(ordered ? "ol" : "ul");
  if (ordered && parseInt(first[2], 10) !== 1) list.start = parseInt(first[2], 10);
  let i = start;
  while (i < lines.length) {
    const m = ITEM.exec(lines[i]);
    if (!m || /\d/.test(m[2]) !== ordered || m[1].length > first[1].length + 1) break;
    const indent = m[1].length + m[2].length + 1;
    const body = [m[4] ?? ""];
    i++;
    while (i < lines.length) {
      const l = lines[i];
      if (/^\s*$/.test(l)) {
        const nextIndent = /^ */.exec(lines[i + 1] ?? "")[0].length;
        if (i + 1 < lines.length && nextIndent >= indent) { body.push(""); i++; continue; }
        break;
      }
      const lead = /^ */.exec(l)[0].length;
      if (lead >= indent) { body.push(l.slice(indent)); i++; continue; }
      if (ITEM.test(l)) break;
      if (FENCE.test(l) || HEADING.test(l) || QUOTE.test(l) || RULE.test(l)) break;
      body.push(l.trim());
      i++;
    }
    const li = el("li");
    const task = /^\[([ xX])\][ \t]+/.exec(body[0]);
    if (task) {
      body[0] = body[0].slice(task[0].length);
      li.className = "task";
      li.append(el("input", { type: "checkbox", checked: task[1] !== " ", disabled: true, ariaLabel: task[1] !== " " ? "Done" : "Not done" }));
    }
    const loose = body.some((b, k) => k > 0 && b === "");
    const inner = depth < 8 ? blocks(body, ctx, depth + 1) : [el("p", { text: body.join(" ") })];
    if (!loose && inner.length && inner[0].tagName === "P") {
      li.append(...inner[0].childNodes, ...inner.slice(1));
    } else li.append(...inner);
    list.append(li);
    while (i < lines.length && /^\s*$/.test(lines[i]) && ITEM.test(lines[i + 1] ?? "") && ITEM.exec(lines[i + 1])[1].length <= first[1].length + 1) i++;
  }
  return [list, i];
}

// an address in a sentence, without what ends the sentence
function bare(url) {
  let n = url.length;
  while (".,;:!?'\"*_~`".includes(url[n - 1]) || (url[n - 1] === ")" && !url.includes("("))) n--;
  return url.slice(0, n);
}

// the words of a line: code, links, emphasis; HTML tags dropped
function inline(src, ctx) {
  const out = [];
  let buf = "";
  // the buffer's last two characters: reading them off a long one copies it
  let tail = "";
  const add = (s) => { buf += s; tail = (tail + s).slice(-2); };
  const flush = () => { if (buf) out.push(document.createTextNode(buf)); buf = ""; tail = ""; };
  // each looked for once over the whole line: where each "[" closes, and
  // which marks have nothing left to close them
  let pairs = null;
  const unclosed = new Set();
  let i = 0;
  while (i < src.length) {
    const c = src[i];
    const rest = src.slice(i);
    let m;
    if (c === "\\" && /^[\\`*_{}[\]()#+\-.!|~<>"']/.test(src[i + 1] ?? "")) { add(src[i + 1]); i += 2; continue; }
    if (c === "\n") {
      if (ctx.typed || tail === "  " || tail.endsWith("\\")) { buf = buf.replace(/( {2,}|\\)$/, ""); flush(); out.push(el("br")); }
      else add(" ");
      i++;
      continue;
    }
    if (c === "`" && (m = /^(`+)([\s\S]*?[^`])\1(?!`)/.exec(rest))) {
      flush();
      out.push(el("code", { text: m[2].replace(/\n/g, " ").replace(/^ (.*) $/, "$1") }));
      i += m[0].length;
      continue;
    }
    if (c === "<" && (m = /^<((?:https?:\/\/|mailto:)[^\s<>]+)>/i.exec(rest))) {
      flush();
      out.push(anchor(m[1], [document.createTextNode(m[1])], ctx));
      i += m[0].length;
      continue;
    }
    if (ctx.typed && (c === "h" || c === "H") && !/\w$/.test(tail) && (m = /^https?:\/\/[^\s<>]+/i.exec(rest))) {
      const url = bare(m[0]);
      flush();
      out.push(anchor(url, [document.createTextNode(url)], ctx));
      i += url.length;
      continue;
    }
    if (c === "<" && !ctx.typed && (m = /^<\/?[A-Za-z][A-Za-z0-9-]*(?:\s[^<>]*)?\/?>/.exec(rest))) { i += m[0].length; continue; }
    if ((c === "!" && src[i + 1] === "[") || c === "[") {
      const img = c === "!";
      pairs ??= brackets(src);
      const r = bracket(src, img ? i + 1 : i, pairs);
      if (r) {
        flush();
        const label = src.slice((img ? i + 1 : i) + 1, r.close);
        if (img) {
          const shown = ctx.image?.(r.url, label);
          out.push(shown ?? anchor(r.url, [document.createTextNode(label || r.url)], ctx));
        } else {
          out.push(anchor(r.url, inline(label, ctx), ctx));
        }
        i = r.end;
        continue;
      }
    }
    if ((c === "*" || c === "_" || c === "~") && (m = emphasis(rest, unclosed))) {
      flush();
      out.push(el(m.tag, {}, inline(m.inner, ctx)));
      i += m.length;
      continue;
    }
    add(c);
    i++;
  }
  flush();
  return out;
}

// where the "[" at each place closes, the brackets between balanced
function brackets(src) {
  const open = [];
  const pairs = new Map();
  for (let k = 0; k < src.length; k++) {
    if (src[k] === "\\") k++;
    else if (src[k] === "[") open.push(k);
    else if (src[k] === "]" && open.length) pairs.set(open.pop(), k);
  }
  return pairs;
}

// [label](url "title") from `at`
function bracket(src, at, pairs) {
  const k = pairs.get(at);
  if (k === undefined || src[k + 1] !== "(") return null;
  const m = /^\(\s*(?!\s)(<[^>]*>|[^\s()]*(?:\([^\s()]*\)[^\s()]*)*)(?:\s+("[^"]*"|'[^']*'|\([^)]*\)))?\s*\)/.exec(src.slice(k + 1));
  if (!m) return null;
  return { close: k, url: m[1].replace(/^<|>$/g, ""), end: k + 1 + m[0].length };
}

function emphasis(s, unclosed) {
  const forms = [["**", "strong"], ["__", "strong"], ["~~", "del"], ["*", "em"], ["_", "em"]];
  for (const [mark, tag] of forms) {
    if (!s.startsWith(mark) || unclosed.has(mark)) continue;
    const body = s.slice(mark.length);
    if (!body || /^\s/.test(body)) continue;
    let from = mark.length;
    for (;;) {
      const k = s.indexOf(mark, from);
      if (k < 0) break;
      from = k + 1;
      // the closing mark follows a word, and `_` closes only before a non-word
      if (k > mark.length && !/\s/.test(s[k - 1]) && !(mark[0] === "_" && /\w/.test(s[k + mark.length] ?? ""))
        && !(mark.length === 1 && s[k + 1] === mark)) {
        return { tag, inner: s.slice(mark.length, k), length: k + mark.length };
      }
    }
    // what closed none here closes none further on either
    unclosed.add(mark);
  }
  return null;
}

function anchor(url, children, ctx) {
  const href = ctx.link(url);
  if (!href) return el("span", { className: "nolink", title: url }, ...children);
  if (typeof href === "object") return href.make(children);
  return el("a", { href, rel: "noreferrer noopener nofollow" }, ...children);
}
