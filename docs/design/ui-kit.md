# The UI kit

One look for every app: a screen is built from the parts in `app/web/kit/`
(to be `app/web/shared/kit/`). The kit may grow wherever two places need the
same thing. An app keeps what is really its own (a canvas, a timeline, a
page's text), made from the kit's tokens. The kit knows no app.

To look at: `bash tests/kit/serve.sh`, then
<http://127.0.0.1:8773/gallery.html>, every part in every state. Pictures:
`node tests/kit/gallery-shots.mjs <folder>`. The check `kit-gallery` tests
what the parts do.

## Audit, 2026-12-24

Counted in `app/web/screens` at `e1e00154`: elements made in the JavaScript,
and what each app's CSS says for itself. A place in the code counts once,
however often it is drawn.

| App | `c-*` | button | input | select | textarea | type sizes | own colours |
|---|---|---|---|---|---|---|---|
| Settings | 217 | 10 | 2 | 7 | 1 | 9 | 1 |
| Sign-in | 49 | 10 | 0 | 0 | 0 | 8 | 3 |
| Git | 29 | 42 | 19 | 8 | 7 | 14 | 15 |
| Files | 18 | 5 | 1 | 0 | 0 | 6 | 0 |
| Mail | 17 | 14 | 3 | 1 | 1 | 9 | 3 |
| Passwords | 17 | 9 | 4 | 3 | 2 | 7 | 1 |
| Home | 9 | 2 | 1 | 0 | 0 | 8 | 8 |
| Photos | 4 | 32 | 6 | 4 | 1 | 9 | 13 |
| Computers | 2 | 14 | 3 | 0 | 0 | 9 | 5 |
| Pages | 2 | 51 | 13 | 8 | 2 | 12 | 3 |
| Games | 1 | 17 | 11 | 5 | 0 | 13 | 7 |
| Images | 1 | 13 | 5 | 2 | 2 | 3 | 0 |
| Movies | 0 | 29 | 8 | 0 | 0 | 15 | 41 |
| All | 366 | 248 | 76 | 38 | 16 | | |

| By hand | Versions | From the kit |
|---|---|---|
| Text button | `gbtn` 34, `plain-btn` 24, `mv-btn` 22, `ph-btn` 17, `c-btn` 12, and Games', Images', Mail's and Passwords' own; 30 to 48 px high | `c-button`, which gained busy and pressed |
| Icon alone | `ph-act`, `mv-t-close`, `mv-pop-close`, `cp-more`, `dbx`, Git's `sq` and `x` | new: `c-iconbutton` |
| Menu | Computers' `cp-menu`, Git's `pop`, Movies'; no arrow keys in Computers' | new: `menu`, `menuButton`, `contextMenu` |
| Panel beside a button | Git's `pop` | new: `popover` |
| Dialog | `mv-dialog`, `mv-pop`, and those of Git, Games, Photos and Passwords; 11 places use the kit's | `popup`, `confirmPopup`, which now keep Tab in and give the focus back |
| Text field | an `input` styled in each app | `c-field`, which gained lines, an error and disabled |
| Tick, one of several | 12, the browser's own look | new: `c-check` |
| Search | 7 in 5 apps, one more in the header and one in the tree | new: `c-search` |
| Select | 38, about 6 looks | new: `c-select` |
| Slider | 5 | new: `c-slider` |
| Colour | Photos' six fixed swatches | new: `c-colour`, `c-colourbutton` |
| Rows and columns | Files' grid, Pages' table | new: `c-table` |
| Long list | Photos draws what is in sight; Files, Mail and Movies draw all | new: `c-list` |
| Nothing here | `empty`, `no-files` and others, in 10 apps | new: `c-empty` |
| Progress | Photos' 1, words elsewhere | new: `c-progress` |
| Picture with a name | `mv-card`, `ph-sq`, `ph-album`, `gcard`, Games' `tile` | new: `c-tile`, `c-card` |
| Letter in a circle | 5, `avatar` in `app.css` | new: `c-avatar` |
| Tooltip | the browser's `title` | new: `data-tip` (`tip.js`) |
| Toast | `app.js`'s, no undo | new: `toast` |
| What went wrong | words in a toast, a notice or a page, each its own | new: `failure` (`failure.js`), with Copy details |
| Row of tools | Photos, Pages | new: `c-toolbar` |

## Tokens

All in `kit.css`. Type: `--t-xs` 12, `--t-sm` 14, `--t` 15, `--t-md` 17,
`--t-lg` 20, `--t-xl` 26. Space: `--s1` to `--s14`. Radius: `--r-sm` 8 to
`--r-xl` 16. Shadow: `--shadow-card`, `--shadow-pop`. Colours by name, and by
what they are for: `--head`, `--accent`, `--danger-ink`, `--focus`. Inside
`.c-dark` (a film, a picture, navy) the same parts are light on dark.

## Rules for a part

- Hover, focus, pressed, selected, disabled and busy, where it has them; the
  keyboard; a name for a screen reader; 44 px to touch; a narrow window;
  `prefers-contrast`, `forced-colors`, `prefers-reduced-motion`.
- Its styles are in its own file and taken in once for the page (`style.js`),
  with the first screen that loads it.
- A menu, a popover or a picker is made when it opens. A list longer than a
  screen is a `c-list` or a `c-table`. A drag reads the layout once, as it
  starts, a scroll once a frame.
- A part is added to the gallery and to `gallery-test.js` with the change
  that adds it.

## What went wrong

A failure is `{text, plain, code, where, causes, id, log, stack}`, and a
string or an `Error` still works. A toast, a notice, a field and a page that
failed each take one and show the same button, Copy details. The last 20 are
kept in memory for `failures()`; `forget()` empties them.

`text` is what is shown and may hold a name. `plain` says the same without
one, and is the only message that is copied; without it the copy says that the
message was left out. Of an action the copy has the names of its fields, never
what was in them.

Not done yet: the app's own `fail` and `toast`, the engine's errors and log,
and the list of errors swallowed today.
