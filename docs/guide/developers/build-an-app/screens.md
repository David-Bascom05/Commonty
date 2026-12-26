---
title: Screens and the UI kit
section: Build an app
order: 284
description: What a screen exports, how it asks the app, and the ready-made parts of the UI kit.
---

A screen is a JavaScript module without a framework or a build step. It makes its elements itself, and never from markup in a string, so text a person typed can't become code.

## What a screen exports

| Name | What it is |
| --- | --- |
| `frame: "app"` | Draws it under the usual header |
| `service` | The app's name, as on Home |
| `render(params)` | Makes the screen and returns its element |
| `changed(services)` | Files of these apps changed: read again. Without it the screen is drawn anew |
| `leave()` | The screen is left: save now |
| `back()` | In a narrow window, the arrow in the header: go one step back within the screen and return `true`. Return `false` to go Home |
| `settings` | The name of the screen with your app's settings. The menu in the header then opens it |

## What a screen uses

From `app/web/app.js`:

- `invoke(command, args)` asks your app, and gives a promise.
- `go(screen, params)` opens a screen.
- `fail(error)` shows an error, which stays for 30 seconds or until it is closed.
- `size(bytes)` and `when(seconds)` write sizes and times as people read them.

From `app/web/kit/dom.js`, `el` makes an element:

```js
import { el } from "../../kit/dom.js";

const row = (name, open) =>
  el("p", { className: "bed" },
    el("span", { text: name }),
    el("c-button", { label: "Open", variant: "secondary", size: "small", onclick: open }));
```

`text` is always text. There is no way to pass markup.

A screen that can hold text the app hasn't saved says so with `hold` and `tell` from `app/web/leaving.js`. Commonty then asks before it closes.

## Settings

An app's settings are a page of the app, not a tab of Commonty's **Settings**. `appSettings` in `app/web/screens/appsettings.js` draws it, with its title and the way back:

```js
import { el } from "../../kit/dom.js";
import { fail } from "../../app.js";
import { appSettings, section, toggle } from "../appsettings.js";

export const notesSettings = appSettings({ app: "notes", label: "Notes", load: async () => {
  const now = await ask({ do: "settings" });
  return section("Writing", el("c-row", { icon: "file", title: "Count words",
    end: toggle("Count words", now.count, (on) => ask({ do: "count", on }).catch((e) => { fail(e); return !on; })) }));
} });
```

Here `ask` calls your app, and your app answers these two actions. `count` answers `true` or `false`, which the switch then shows.

## The kit

Each element is a file in `app/web/kit`, such as `table.js` for `c-table`. Import it in your screen if `app.js` or `kit/late.js` doesn't.

| Element | For |
| --- | --- |
| `c-button` | A button: `label`, `variant` (`primary`, `secondary`, `quiet`, `danger`), `size` |
| `c-field` | A labelled text field: `label`, `type`, `placeholder`, `value` |
| `c-choice` | Cards with one picked: `options`, `value` |
| `c-select` | One of a list: `options`, `value` |
| `c-check` | A box to tick |
| `c-toggle` | A switch, for a setting that acts at once |
| `c-slider` | A number between `min` and `max` |
| `c-search` | A search field |
| `c-iconbutton` | A button that is only an icon: `icon`, `label` |
| `c-tabs` | Tabs: `tabs`, `active` |
| `c-sidenav`, `c-sidebar` | A column of sections, and an app's left column |
| `c-row` | A row of a list, with up to two actions. A `danger` one asks first |
| `c-table` | Rows and columns, however many: `columns`, `items` |
| `c-empty` | What to show when there is nothing: `icon`, `title`, `line` |
| `c-badge` | A small word with a colour: `tone` |
| `c-chips` | Names picked one by one |
| `c-notice` | A message that stays: `tone` is `wait`, `ok` or `warn` |
| `c-codebox` | A code to copy |
| `c-code`, `c-diff`, `c-tree` | A file's text, its changes, a folder tree |
| `c-steps`, `c-stage` | Where the person is in a longer task |

There are also functions: `popup` and `confirmPopup` (`popup.js`), `menuButton` and `contextMenu` (`menu.js`), and `markdown` (`markdown.js`), which draws Markdown safely.

Most fire `change` when something is picked, with the value in `detail` or in the element.

## Look like Commonty

- Use the colours and spaces at the top of `app/web/kit/kit.css`, such as `var(--ink)` and `var(--s4)`. Don't write your own.
- Say what happened in the person's words. Show "Saved" only after the app has answered.
- Everything must work with the keyboard alone, and in a narrow window.
- Load nothing from the internet. Fonts, pictures and code are in the app.
