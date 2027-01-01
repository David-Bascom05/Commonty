// The labels in Mail: in the column beside the list, in the order the person
// drags them to, each with its colour where it stands.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { arrange } from "../../kit/arrange.js";
import { invoke, fail } from "../../app.js";

// labels.rs, COLOURS. A name this app does not know is grey
const COLOURS = { red: ["Red", "#C0392B"], amber: ["Amber", "#A86A10"], green: ["Green", "#2E7D4F"], teal: ["Teal", "#1F6F73"], blue: ["Blue", "#2563A8"], plum: ["Plum", "#7A4B92"], pink: ["Pink", "#C2477F"] };

// `view.labels`: those there are, in order; `view.colours`: by label; `at()`:
// the one shown; `show(label)`; `opens(button, items, more)`: a menu; `drawn()`:
// everything that shows a colour or the order, drawn again; `load()`;
// `folded(part)`: whether that part of the column is folded away
export function labels({ view, at, show, opens, drawn, load, folded }) {
  const tint = (label) => COLOURS[view.colours[label]]?.[1];
  // saved one after another behind the window; what the list says of them
  // meanwhile is from before
  let saving = Promise.resolve(), waits = 0;
  function save(action) {
    waits += 1;
    saving = saving.then(() => invoke("mail", { action })).then(() => { waits -= 1; }, (e) => { waits -= 1; fail(e); load(); });
  }
  function listed(l) {
    if (waits || !l.labels) return;
    view.labels = new Set(l.labels);
    view.colours = l.colours ?? {};
  }
  function colour(label, to) {
    view.colours = { ...view.colours, [label]: to };
    save({ do: "labelColour", label, colour: to });
    drawn();
  }
  function placed(order, label) {
    view.labels = new Set(order);
    save({ do: "labelPut", label, before: order[order.indexOf(label) + 1] ?? null });
  }
  function step(label, by) {
    const order = [...view.labels].filter((l) => l !== label);
    order.splice([...view.labels].indexOf(label) + by, 0, label);
    placed(order, label);
    drawn();
  }
  const manage = (label) => {
    const i = [...view.labels].indexOf(label), now = view.colours[label] in COLOURS ? view.colours[label] : null;
    return [{ heading: "Colour" },
      ...Object.entries(COLOURS).map(([key, [name, hex]]) => ({ label: name, icon: "label", tint: hex, checked: now === key, onpick: () => colour(label, key) })),
      { label: "None", icon: "label", checked: !now, onpick: () => colour(label, null) }, "-",
      { label: "Move up", disabled: i <= 0, onpick: () => step(label, -1) },
      { label: "Move down", disabled: i === view.labels.size - 1, onpick: () => step(label, 1) }];
  };

  const column = (item, head) => {
    if (!view.labels.size) return [];
    const lines = el("div", { className: "label-lines" }, ...[...view.labels].filter((label) => !folded("Labels") || at() === label).map((label) => {
      const row = item(label, "label", at() === label, () => show(label), 0, "small");
      row.querySelector(".icon").style.color = tint(label) ?? "";
      const more = el("c-iconbutton", { icon: "more", label: `${label}: colour and place`, size: "small", onclick: () => opens(more, manage(label), { label, align: "end" }) });
      const line = el("div", { className: "folder-line", dataset: { key: label, name: label } }, row, more);
      line.focus = () => row.focus();
      line.addEventListener("contextmenu", (e) => { e.preventDefault(); opens(more, manage(label), { label, at: { x: e.clientX, y: e.clientY } }); });
      return line;
    }));
    if (!folded("Labels")) arrange(lines, placed);
    return [el("div", { className: "rule" }), head("Labels"), lines];
  };

  // on a phone, in the menu over the list; `button`: what that menu opens from
  const picks = (button) => (!view.labels.size ? [] : [{ heading: "Labels" },
    ...[...view.labels].map((l) => ({ label: l, icon: "label", tint: tint(l), checked: at() === l, onpick: () => show(l) })),
    ...(view.labels.has(at()) ? [{ label: "Colour and place", icon: "pen", onpick: () => opens(button, manage(at()), { label: at(), align: "end" }) }] : [])]);

  const dot = (label) => {
    if (!tint(label)) return null;
    const d = el("span", { className: "label-dot", ariaHidden: "true" });
    d.style.background = tint(label);
    return d;
  };
  // on a message's row: the labels it has that have a colour
  const dots = (e) => {
    const on = [...view.labels].filter((l) => tint(l) && e.labels.includes(l));
    return on.length ? el("span", { className: "label-dots", role: "img", ariaLabel: `Labels: ${on.join(", ")}`, title: on.join(", ") }, ...on.slice(0, 4).map(dot)) : null;
  };
  return { column, picks, listed, tint, dot, dots };
}
