// Every call the window makes passes here first, in a frame of its own: only
// the app's narrow commands go on (core::commands::COMMANDS)
"use strict";
const allowed = new Set([
  "status",
  "list_things",
  "open_thing",
  "open_pdf",
  "open_mail_pdf",
  "open_git_pdf",
  "file_token",
  "unlock",
  "lock",
  "leave",
  "activity",
  "notices",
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
  "opened_note",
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
  "ai",
  "crash",
  "backups",
  "buckets",
  "api_keys",
  "git_save",
  "git_add",
  "projects",
  "dictation",
  "passwords",
  "people",
  "explain",
  "emoji",
  "files",
  "tv",
  "translate",
  "translation",
  "here",
]);
// Tauri's own, no screen's: on Android an answer of 8 KB or more waits in the
// app, and Tauri's script in the page fetches it by this call
const largeAnswer = "plugin:__TAURI_CHANNEL__|fetch";
window.__TAURI_ISOLATION_HOOK__ = (payload) => {
  if (!payload || !(allowed.has(payload.cmd) || payload.cmd === largeAnswer)) {
    throw new Error(`not a command of this app: ${payload?.cmd}`);
  }
  return payload;
};
