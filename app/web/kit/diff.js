import { Kit, el, prop } from "./dom.js";

// One file's changes: its path and counts, then each hunk's lines with the
// old and new line numbers. `file`: { path, oldPath, status, additions,
// deletions, binary, truncated, hunks: [{ header, lines: [{ kind, old, new,
// text }] }] }, kind being context, add or del. Text only, never markup.
// `talk`: { at(old, line), ask(old, line, close) }: what stands under a line,
// and what a press on its number opens there (none without `ask`); `old` for
// a line taken away, which only the old side has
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
    const talk = this._talk;
    // the number of the side a line is counted on, pressed to write under it
    const number = (l, old) => {
      const n = old ? l.old : l.new;
      if (!talk?.ask || !n || old !== (l.kind === "del")) return el("span", { className: "n", text: n ?? "" });
      const b = el("button", { type: "button", className: "n", text: n, title: "Comment on this line", ariaLabel: `Comment on line ${n}`, onclick: () => {
        const under = b.closest(".row"), open = under.nextElementSibling;
        if (open?.classList.contains("writing")) { open.querySelector("textarea")?.focus(); return; }
        const box = el("div", { className: "under writing" });
        box.append(talk.ask(old, n, () => { box.remove(); b.focus(); }));
        under.after(box);
        box.querySelector("c-field")?.focus();
      } });
      return b;
    };
    if (f.binary) rows.push(el("div", { className: "note", text: "Binary file, not shown" }));
    for (const h of f.hunks ?? []) {
      rows.push(el("div", { className: "row hunk" }, el("span", { className: "n" }), el("span", { className: "n" }), el("span", { className: "m" }), el("span", { className: "t", text: h.header })));
      for (const l of h.lines ?? []) {
        const mark = l.kind === "add" ? "+" : l.kind === "del" ? "−" : "";
        rows.push(el("div", { className: `row ${l.kind}` },
          number(l, true), number(l, false),
          el("span", { className: "m", text: mark }), el("span", { className: "t", text: l.text || " " })));
        const said = talk?.at(l.kind === "del", l.kind === "del" ? l.old : l.new) ?? [];
        if (said.length) rows.push(el("div", { className: "under" }, said));
      }
    }
    if (f.truncated) rows.push(el("div", { className: "note", text: "The rest of this file's changes are not shown" }));
    if (!rows.length) rows.push(el("div", { className: "note", text: f.status === "renamed" ? "Renamed, no changes" : "No changes to show" }));
    this.append(head, el("div", { className: "diff-body" }, rows));
  }
}
prop(Diff, "file", "talk");
customElements.define("c-diff", Diff);
