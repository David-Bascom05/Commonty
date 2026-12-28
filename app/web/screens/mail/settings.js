// Mail's own settings page (docs/design/email.md), opened from Mail's menu: what
// is done with mail as it comes in, old mail out of files, what the messages opened on this device
// take, and letting them go.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, size, toast } from "../../app.js";
import { appSettings, section } from "../appsettings.js";
import { filterRows } from "./filters.js";

const ask = (action) => invoke("mail", { action });

const opened = async () => {
  const clear = el("c-button", { label: "Clear", size: "small", variant: "secondary", onclick: async () => {
    clear.disabled = true;
    try {
      await ask({ do: "clearOpened" });
      await say();
      toast("Opened emails cleared from this device");
    } catch (e) { fail(e); clear.disabled = false; }
  } });
  const row = el("c-row", { icon: "mail", title: "Opened emails", end: clear });
  const say = async () => {
    const has = (await ask({ do: "openedSize" })).size;
    row.meta = has ? `${size(has)}, to read without a connection` : "None on this device";
    clear.disabled = !has;
  };
  await say();
  return row;
};

const count = (n) => n.toLocaleString("en-US");

// old mail out of files, on a computer (a phone's picker holds a file whole in
// memory): begun here, and going on behind the window
async function oldMail() {
  const row = el("c-row", { icon: "folder", title: "Old email" });
  const states = async (ask) => { try { draw(await ask); } catch (e) { fail(e); } };
  const begin = () => states(ask({ do: "bringOld" })), stop = () => states(ask({ do: "stopOld" }).then(() => ask({ do: "oldState" })));
  let timer = 0;
  const draw = (s) => {
    const came = [s.new && `${count(s.new)} added`, s.had && `${count(s.had)} here already`, s.leftOut && `${count(s.leftOut)} from Spam, Trash and Drafts left out`, s.notRead && `${count(s.notRead)} not readable`].filter(Boolean).join(", ");
    row.action = s.running ? "Stop" : "Choose files";
    row.onaction = s.running ? stop : begin;
    row.meta = s.running ? `${s.noRoom ? "Waiting for room on this device" : `${s.percent}% read`}${came ? `, ${came}` : ""}`
      : s.error ? `${s.error}${came ? `. ${came}` : ""}`
      : came ? `${s.stopped ? "Stopped" : "Done"}: ${came}`
      : "From Google Takeout, or any .mbox file";
    clearTimeout(timer);
    if (s.running) timer = setTimeout(async () => { if (row.isConnected) await states(ask({ do: "oldState" })); }, 1000);
  };
  draw(await ask({ do: "oldState" }));
  return row;
}

// drawn again by themselves once one is changed
async function filters() {
  const part = section("Filters");
  const draw = async () => { try { part.lastChild.replaceChildren(...await filterRows(draw)); } catch (e) { fail(e); } };
  part.lastChild.replaceChildren(...await filterRows(draw));
  return part;
}

export const mailSettings = appSettings({ app: "mail", label: "Mail", load: async () => [await filters(), /Android/.test(navigator.userAgent) ? null : section("Bring in email", await oldMail()), section("On this device", await opened())] });

export const screens = { mailSettings };
