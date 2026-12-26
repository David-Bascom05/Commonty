// Every call the window makes passes here first, in a frame of its own: only
// the app's narrow commands go on (core::commands::COMMANDS)
"use strict";
const allowed = new Set([
  "status",
  "list_things",
  "open_thing",
  "open_pdf",
  "open_mail_pdf",
  "unlock",
  "lock",
  "leave",
  "activity",
  "sign_in",
  "manage",
  "mail",
  "monty",
  "set_setting",
  "my_boxes",
  "rename_box",
  "remove_box",
  "storage_usage",
  "admin",
  "try_now",
  "change_pin",
  "add_box",
  "control",
  "git",
  "scan_code",
  "opened_code",
  "org",
  "agent",
  "photos",
  "movies",
  "music",
  "pages",
  "pdf",
  "apps",
  "games",
  "guests",
  "network",
  "computers",
  "crash",
  "buckets",
  "git_keys",
  "git_github",
  "git_save",
  "projects",
  "passwords",
  "explain",
  "emoji",
  "files",
]);
window.__TAURI_ISOLATION_HOOK__ = (payload) => {
  if (!payload || !allowed.has(payload.cmd)) {
    throw new Error("not a command of this app");
  }
  return payload;
};
