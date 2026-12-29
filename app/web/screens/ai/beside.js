// An answer, or a program in one, open beside the chat (docs/design/ai.md,
// An answer beside the chat): read there, and kept in Pages or Files when the
// person presses for it. It is only ever text here: no program is run
"use strict";

import { el } from "../../kit/dom.js";
import { go, fail, invoke, status, toast } from "../../app.js";
import { mineOn } from "../../apps.js";
import { pickSpace } from "../../space.js";
import { ask } from "./state.js";

const LONG = 500;
const LINES = 10;
const ENDS = { bash: "sh", c: "c", "c#": "cs", "c++": "cpp", cpp: "cpp", csharp: "cs", css: "css", csv: "csv", go: "go", html: "html", java: "java", javascript: "js", js: "js", json: "json", kotlin: "kt",
  markdown: "md", md: "md", nix: "nix", php: "php", python: "py", py: "py", ruby: "rb", rust: "rs", sh: "sh", shell: "sh", sql: "sql", svg: "svg", swift: "swift", toml: "toml", ts: "ts", typescript: "ts", xml: "xml", yaml: "yaml", yml: "yaml" };

// what is worth a place of its own: a long answer or one with a heading, and a program that is not a line or two
export const worth = (text) => text.length >= LONG || /^#{1,3} \S/m.test(text);
export const worthCode = (code) => code.split("\n").length >= LINES;

// a page's own first heading is its title, else the chat's name
export function titled(text, chat) {
  const own = /^\s*#{1,3} +(.+?)[ #]*(?:\n|$)/.exec(text)?.[1].replace(/[*_`]/g, "").trim();
  return (own || chat || "Answer").slice(0, 120);
}

const has = (app) => status?.apps?.includes(app) && mineOn(app);
// longer than any run of ` in it, so that nothing in it ends it
const fence = (code) => "`".repeat(Math.max(3, ...[...code.matchAll(/`+/g)].map((m) => m[0].length + 1)));

// `what`: { title, text, lang (null: a page), draw: () => its element }; from the button `by`, which has the focus again when it goes
export function openBeside(page, what, by) {
  close(page);
  const code = what.lang !== null;
  const where = {
    pages: { name: "Pages", icon: "file", keep: async () => {
      const own = !code && /^\s*# /.test(what.text);
      const f = fence(what.text);
      const text = code ? `${f}${what.lang}\n${what.text}\n${f}` : what.text;
      const made = await invoke("pages", { action: { do: "import", section: "private", markdown: own ? text : `# ${what.title}\n\n${text}` } });
      return () => go("pages", { page: made.id });
    } },
    files: { name: "Files", icon: "folder", keep: async () => {
      const { name } = await ask({ do: "keep", name: `${what.title}.${code ? ENDS[what.lang.toLowerCase()] ?? "txt" : "md"}`, text: what.text });
      return () => go("files", { view: "search", query: name });
    } },
  };
  const keeps = Object.entries(where).filter(([app]) => has(app)).map(([app, w]) => {
    let open = null;
    const b = el("c-button", { label: `Keep in ${w.name}`, icon: w.icon, variant: "secondary", size: "small", dataset: { keep: app }, onclick: async () => {
      if (open) { await pickSpace(null); open(); return; }
      b.disabled = true;
      try { open = await w.keep(); b.label = `Open in ${w.name}`; } catch (e) { fail(e); } finally { b.disabled = false; }
    } });
    return b;
  });
  const shut = el("c-iconbutton", { icon: "x", label: "Close", onclick: () => close(page) });
  const node = el("aside", { className: "ai-beside", ariaLabel: what.title, onkeydown: (e) => { if (e.key === "Escape") { e.stopPropagation(); close(page); } } },
    el("div", { className: "ai-beside-head" }, el("h2", { text: what.title }),
      el("c-iconbutton", { icon: "copy", label: "Copy", onclick: async () => { try { await navigator.clipboard.writeText(what.text); toast("Copied"); } catch { fail("Could not copy"); } } }), shut),
    el("div", { className: "ai-beside-text" }, what.draw()),
    keeps.length ? el("div", { className: "ai-beside-foot" }, ...keeps) : null);
  node.by = by;
  page.append(node);
  page.classList.add("two");
  requestAnimationFrame(() => shut.querySelector("button")?.focus());
}

export function close(page) {
  const node = page.querySelector(".ai-beside");
  if (!node) return;
  node.remove();
  page.classList.remove("two");
  if (node.by?.isConnected) node.by.querySelector("button")?.focus();
}
