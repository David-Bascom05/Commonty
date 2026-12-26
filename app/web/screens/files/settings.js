// Files' own settings, opened from Files (docs/design/files-drive.md): the
// folder in this computer's file manager
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, refresh, settingsWrite, status } from "../../app.js";
import { appSettings, section } from "../appsettings.js";

const WHY = {
  "no-fuse": "Not possible yet: this computer lacks the fuse3 package. Install it, then turn this on",
  "not-empty": "Your home folder already has a Commonty folder with files in it. Move them away, then turn this on",
};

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

export const filesSettings = appSettings({ app: "files", label: "Files", load: async () => [section("On this computer", folder())] });
