// A project (docs/design/ai.md, Projects): chats with the same instructions
// and files. Its page is above the composer that begins a chat in it
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { fail, go } from "../../app.js";
import { MOST_FILE, ai, ask, dataOf, fileChip, loadChats } from "./state.js";

const MOST_TOLD = 8000;
export const nameOf = (id) => ai.projects.find((p) => p.id === id)?.name;
// what an answer was given of a project. It may be deleted since, or have another name
export const givenOf = (p, cut = (name) => name) => `the ${[p.told && "instructions", p.files && "files"].filter(Boolean).join(" and ")} of ${cut(p.name)}`;

// a new one, or another name for `project`
export function nameProject(project = null) {
  const name = el("c-field", { label: "Name", maxlength: 80, value: project?.name ?? "" });
  const make = async () => {
    save.disabled = true;
    try {
      const p = await ask({ do: "projectSet", id: project?.id, name: name.value });
      await loadChats();
      pop.close();
      if (project) { project.name = p.name; ai.draw?.(); } else go("ai", { project: p.id });
    } catch (e) { fail(e); save.disabled = false; }
  };
  const save = el("c-button", { label: project ? "Save" : "Make project", size: "small", onclick: make });
  name.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); if (!save.disabled) make(); } });
  const pop = popup({ title: project ? "Rename project" : "New project", className: "small", body: name,
    foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: () => pop.close() }), save] });
  name.focus();
}

function remove(p) {
  confirmPopup({ title: `Delete ${p.name}?`, text: "Its instructions and files go from all your devices as they sync. Its chats stay.", yes: "Delete", onyes: async () => {
    try {
      clearTimeout(ai.told?.timer);
      ai.told = null;
      await ask({ do: "projectDelete", id: p.id });
      await loadChats();
      go("ai");
    } catch (e) { fail(e); throw e; }
  } });
}

// The page's part above the composer, made once: `refresh` draws all of it but what is being typed
export function projectPage(p, chatList) {
  const title = el("h1", { className: "ai-title" });
  const told = el("c-field", { label: "Instructions", lines: 5, maxlength: MOST_TOLD, value: p.told });
  told.addEventListener("input", () => {
    clearTimeout(ai.told?.timer);
    const save = async () => {
      if (ai.told !== mine) return;
      clearTimeout(mine.timer);
      ai.told = null;
      p.told = told.value;
      try { await ask({ do: "projectSet", id: p.id, told: p.told }); told.error = null; } catch (e) { told.error = e; }
    };
    const mine = { save, timer: setTimeout(save, 500) };
    ai.told = mine;
  });
  const files = el("div", { className: "ai-files" });
  const input = el("input", { type: "file", multiple: true, hidden: true }); // the system's file chooser, never shown
  const add = el("c-button", { label: "Add a file", icon: "plus", variant: "secondary", size: "small", onclick: () => input.click() });
  const chats = el("section", { className: "ai-inside" });
  const took = (r) => { p.files = r.files; refresh(); };
  input.onchange = async () => {
    const all = [...input.files];
    input.value = "";
    add.disabled = true;
    for (const f of all) {
      if (f.size > MOST_FILE) { fail(`${f.name} is larger than 32 MB`); continue; }
      const chip = fileChip(f);
      chip.classList.add("busy");
      files.append(chip);
      try { took(await ask({ do: "projectFile", id: p.id, name: f.name, data: await dataOf(f) })); } catch (e) { chip.remove(); fail(e); }
    }
    add.disabled = false;
  };
  const refresh = () => {
    title.textContent = p.name;
    if (!ai.told && told.value !== p.told) told.value = p.told;
    files.replaceChildren(...p.files.map((f) => fileChip(f, () => ask({ do: "projectFileOff", id: p.id, file: f.id }).then(took).catch(fail))));
    const mine = (ai.chats ?? []).filter((c) => c.folder === p.id);
    chats.replaceChildren(...(mine.length ? [el("h2", { text: "Chats" }), chatList(mine)] : []));
  };
  refresh();
  return { refresh, nodes: [
    el("div", { className: "ai-head" }, title,
      el("c-iconbutton", { icon: "pen", label: "Rename", onclick: () => nameProject(p) }),
      el("c-iconbutton", { icon: "trash", label: "Delete this project", onclick: () => remove(p) })),
    told,
    el("section", { className: "ai-inside" }, el("h2", { text: "Files" }), files, add, input,
      el("p", { className: "ai-none", text: "The instructions and files go to whoever answers, with every question in this project" })),
    chats] };
}
