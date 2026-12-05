import { Kit, el, prop } from "./dom.js";

// One file's changes: its path and counts, then each hunk's lines with the
// old and new line numbers. `file`: { path, oldPath, status, additions,
// deletions, binary, truncated, hunks: [{ header, lines: [{ kind, old, new,
// text }] }] }, kind being context, add or del. Text only, never markup
class Diff extends Kit {
  build() {
    const f = this._file ?? { path: "", hunks: [] };
    const path = f.oldPath && f.oldPath !== f.path ? `${f.oldPath} → ${f.path}` : f.path;
    const head = el("div", { className: "diff-head" },
      el("span", { className: "path", text: path, title: path }),
      f.status && f.status !== "modified" ? el("c-badge", { text: f.status[0].toUpperCase() + f.status.slice(1), tone: f.status === "deleted" ? "red" : f.status === "added" ? "green" : "blue" }) : null,
      el("span", { className: "adds", text: `+${f.additions ?? 0}` }),
      el("span", { className: "dels", text: `−${f.deletions ?? 0}` }));
    const rows = [];
    if (f.binary) rows.push(el("div", { className: "note", text: "Binary file, not shown" }));
    for (const h of f.hunks ?? []) {
      rows.push(el("div", { className: "row hunk" }, el("span", { className: "n" }), el("span", { className: "n" }), el("span", { className: "m" }), el("span", { className: "t", text: h.header })));
      for (const l of h.lines ?? []) {
        const mark = l.kind === "add" ? "+" : l.kind === "del" ? "−" : "";
        rows.push(el("div", { className: `row ${l.kind}` },
          el("span", { className: "n", text: l.old ?? "" }), el("span", { className: "n", text: l.new ?? "" }),
          el("span", { className: "m", text: mark }), el("span", { className: "t", text: l.text || " " })));
      }
    }
    if (f.truncated) rows.push(el("div", { className: "note", text: "The rest of this file's changes are not shown" }));
    if (!rows.length) rows.push(el("div", { className: "note", text: f.status === "renamed" ? "Renamed, no changes" : "No changes to show" }));
    this.append(head, el("div", { className: "diff-body" }, rows));
  }
}
prop(Diff, "file");
customElements.define("c-diff", Diff);
