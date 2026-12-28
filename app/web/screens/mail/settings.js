// Mail's own settings page (docs/design/email.md), opened from Mail's menu: what
// is done with mail as it comes in, what the messages opened on this device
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

// drawn again by themselves once one is changed
async function filters() {
  const part = section("Filters");
  const draw = async () => { try { part.lastChild.replaceChildren(...await filterRows(draw)); } catch (e) { fail(e); } };
  part.lastChild.replaceChildren(...await filterRows(draw));
  return part;
}

export const mailSettings = appSettings({ app: "mail", label: "Mail", load: async () => [await filters(), section("On this device", await opened())] });

export const screens = { mailSettings };
