// Files' own settings, opened from Files (docs/design/files-drive.md): the
// folder in this computer's file manager, and the computer's folders whose new
// files come in by themselves (files.md, Watched folders)
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, refresh, settingsWrite, status, when } from "../../app.js";
import { watched } from "../../shared/take/watched.js";
import { appSettings, block, section } from "../appsettings.js";

const WHY = {
  "no-fuse": "Not possible yet: this computer lacks the fuse3 package. Install it, then turn this on",
  "not-empty": "Your home folder already has a Commonty folder with files in it. Move them away, then turn this on",
};

let leave = () => {};
const DOES = { view: "folders", add: "foldersAdd", now: "foldersLook", remove: "foldersStop" };

function folders() {
  const f = watched({ look: "fs-watched", when, fail, which: true,
    button: (label, onclick, { ariaLabel }) => (ariaLabel
      ? el("button", { type: "button", className: "fs-watched-stop", text: label, onclick, ariaLabel }) // which folder it stops: the kit's button has no name but its label
      : el("c-button", { label, variant: "secondary", size: "small", onclick })),
    stopping: (name) => `Stop taking new files from ${name}`, words: { going: "Adding", missed: "not added", now: "Look now" },
    ask: (what, more) => invoke("files", { action: { do: DOES[what], ...more } }) });
  leave = f.leave;
  f.start();
  return block("Folders whose new files are added", el("div", { className: "card fs-watched" },
    el("p", { className: "fs-watched-status", text: "Nothing in them is changed or deleted. What you delete there stays in Files." }), ...f.parts));
}

// the folder's row, drawn again after each change
function folder() {
  const row = el("c-row", { icon: "folder", title: "Show in the file manager" });
  const draw = () => {
    const { path, mounted, problem } = status.filesFolder;
    const t = el("c-toggle", { label: "Show in the file manager", checked: mounted });
    t.addEventListener("change", async (e) => {
      try { await settingsWrite(() => invoke("set_setting", { name: "drive", value: e.detail })); }
      catch (err) { fail(err); }
      await refresh();
      if (row.isConnected) draw();
    });
    row.update({ meta: problem ? WHY[problem] ?? `Not possible: ${problem}` : mounted ? path : "Your files as a folder, to open and copy from", end: t });
  };
  draw();
  return row;
}

export const filesSettings = {
  ...appSettings({ app: "files", label: "Files", load: async () => [status.filesFolder && section("On this computer", folder()), folders()] }),
  leave() { leave(); },
};
