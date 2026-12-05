// Git in the app: the screens of git.js at the app's own addresses, the
// member's repositories from the app's `git` command
"use strict";

import { invoke, status, go, toast, fail } from "../../app.js";
import { render, to, up, appData } from "./git.js";

const me = () => status?.username ?? "";
const host = {
  web: false,
  // phones read repositories and change nothing (no git there to push with)
  get readOnly() { return Boolean(status?.gitReadOnly); },
  me,
  data: appData((action) => invoke("git", { action }), me),
  go: (href) => go("git", { to: href }),
  toast,
  fail,
};

let at = "/";

export const git = {
  frame: "app",
  service: "Git",
  placeholder: "Search code and repositories",
  sub: (p) => (p.to ?? "/") !== "/",
  render(p) {
    at = p.to ?? "/";
    return render(at, host);
  },
  onSearch(q) { go("git", { to: to.search(q), query: q }); },
  back() {
    const parent = up(at);
    if (!parent) return false;
    go("git", { to: parent });
    return true;
  },
};
