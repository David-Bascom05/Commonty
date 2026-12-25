# The browser extension

Status: a design, waiting for David's yes. Built so far: the finder of login
fields and a proof of the way to the app. Passwords only. What 1Password's
does and the rounds to match it: [extension-parity.md](extension-parity.md).

**Version 1** fills user names, passwords, one-time codes, passkeys, cards
and addresses; offers to save and to update; makes passwords; shows a list
when several fit; searches in its popup; has a shortcut and a right-click
menu. It is there in the moment a field is chosen and otherwise unseen.

## Where the keys are

**The running app answers; the extension holds nothing.** The browser starts
the app's own command (`commonty-cli`, which comes with the app), which
carries messages to the app's one door for programs ([agent.md](agent.md)).
The app gets one more service there, Passwords, with its own switch in
Passwords' settings. No second door, no second list of what is allowed.
**This changes a rule**: [cli.md](cli.md) says there is no Passwords service,
as what it would serve is secrets. It would stay so for every other program:
this one answers a known browser alone, one site and one press at a time.

- The extension asks "what fits this site?" and gets titles and user names.
  After a press it gets the values for that one form. Passkeys are signed,
  codes made and copies put on the clipboard in the app.
- **App closed**: the popup says so and how to open it. **Locked**: the app's
  own window asks for the PIN; the browser never does. Locking the app ends
  the connection.
- **Windows and Mac**: the same. The agent knows a browser there by its
  process, so it would ask at each start of the browser; on Linux after each
  update. For this service a browser is kept by its maker's signature
  (Windows, Mac) or by a file only an administrator can change (Linux).
- **Snap and Flatpak browsers** cannot start the command themselves. Not in
  version 1; the popup says it plainly and names the other packages.
- **Updates**: browser and app update apart, so the app answers the
  extension's version before too, and says "update" to older ones.

Not chosen: signing in as a device of its own works without the app, but puts
the keys in the browser, with a PIN typed there and a second copy to lock and
revoke. It is needed for an iPhone or a borrowed computer, so it is round 5,
with a design of its own.

## Safety

Each has a test of that name in `tests/extension/` before the part ships.

| Threat | What holds | Test |
| --- | --- | --- |
| Another site gets a login | The site comes from the browser's own record of the frame, never from the page, and **the app** compares it: scheme, host and port as saved. Another host of the same site is offered below, marked, with one more press | `other_site_gets_nothing` |
| Look-alike names | Compared letter for letter; a name in mixed alphabets is shown in its plain `xn--` form. Nothing fits, so nothing is offered | `look_alike_is_not_offered` |
| Filling unasked | Never without a press: a script in a page, an advert's too, can read a field once filled, so filling at load would hand over logins nobody meant to use | `nothing_before_a_press` |
| Hidden fields and frames | Only fields that are drawn; the menu names what it fills. In a frame of another site: logins of that frame's own site only, cards too, each after a question in the browser's own window naming both sites | `hidden_and_foreign_frames` |
| Clickjacking: the page covers, moves or fades the menu | The menu is the extension's own page, in the top layer, takes only real presses, waits until it has been seen still for a moment, and closes if covered, faded or moved. Cards and addresses always ask in the browser's window, as every site could try for them. A fooled press still gives a site only its own login | `covered_menu_takes_no_press` |
| The page watches the extension | No file of ours can be fetched under a lasting address. A page can still notice the menu's box, and that passkey requests are answered by us; not what is in it, nor whether a login exists | `page_learns_no_item` |
| Secrets lying about | None in a page's script before the press, none in the extension's storage or log, ever | `no_secret_before_press` |
| Another program poses as the browser | The app reads from the system who asks. The host must be started by the browser itself, with no shell between, for our extension's name | `only_the_browser_itself` |
| The browser asks for everything | More than ten different logins in a minute: the app asks | `a_rush_is_asked_about` |
| A bad update | Below | `package_is_the_source` |

What it cannot hold off: a program that already runs as you and steers your
browser, or a site that is itself broken into, which reads what is typed.

**Updates** come from each browser's store, signed by the store. Chrome's
takes a second signature of ours, so a stolen store account is not enough: we
turn that on. No code is fetched. The files shipped are the source, unbuilt,
so anyone can compare them.

**Permissions**: reading and changing pages on all sites (to find fields;
the browser words it frighteningly, so the first start explains it before);
`nativeMessaging` (the app); `scripting` (the finder only where there is a
field); `storage` (options, no item); `contextMenus`. Asked only when wanted:
`privacy`, to turn off the browser's own saving. Not history, tabs or traffic.

## Browsers

One source of plain JavaScript, no library, no build step.

| | What differs | What only David can do |
| --- | --- | --- |
| Chrome, Brave | Brave installs from Chrome's store | A developer account, $5 once; accept its terms |
| Edge | The same package | An account, no fee |
| Firefox | A page in place of the worker; each version signed by Mozilla; says what data it collects (none) | An account |
| Safari | Inside a Mac app; other messaging (not tried) | Apple's programme, $99 a year, or its waiver for a nonprofit |

Stores ask for one purpose, the fewest permissions with a reason for each, a
privacy page and pictures. Order: Chrome with Brave, Edge, Firefox; Safari in
round 4.

## Parts

In `app/extension/`:

- **Watcher** (content script, every page): sees whether there is a field,
  and does nothing else.
- **Finder** (`read.js`, `find.js`; only where there is one): says which field
  is what. It never reads what is typed.
- **Worker** (background): the one part that speaks to the app; adds the site
  as the browser knows it. Ends when idle.
- **Menu, save question, popup, options, first start**: the extension's own
  pages, drawn with the app's kit.
- **Passkey page script**: passes a site's passkey request on.

**Shared with the app**, one Rust part under `core/passwords/`: which items
fit a site, the generator, codes, passkey signing, later the report on weak
ones. The Passwords screen uses the same. Matching needs the public list of
domain endings (Mozilla's): a new file to agree on.

**Budgets**: a page without fields ≤ 1 ms and 4 KB of script; with fields
≤ 10 ms the first time and ≤ 1 MB; press to menu ≤ 100 ms; popup ≤ 150 ms;
the package ≤ 500 KB.

## Tests

`tests/extension/forms.mjs` is our own set of login shapes: two-step, shadow
roots, frames, changing pages, codes in six boxes, cards in parts, traps,
other languages. Every threat above is a page there too. They run in real
browsers without a window or sound; a form that fails in life is added.

## Proved

On Linux in Chromium 159 (`tests/extension/browser.mjs`, `native.mjs`):

- The finder is right on all 47 forms. They are ours, so this shows it does
  what we meant, not how it does on the web at large. On 3,000 elements: 0.5
  to 1 ms with no field and 1 to 2 ms with 60; the first time up to 9 ms.
- A test extension reached a stand-in app over the real agent. The agent saw
  the browser as the program; locked, refused, asked and answered as it
  should; a message there and back took under 1 ms (made-up answers, no
  decrypting). Another extension was refused by the browser.
- It also showed that the agent looks past a shell script to the browser that
  ran it. Hence "with no shell between" above.

Not tried: Firefox, Edge, Brave, Safari, Windows, Mac, Snap, Flatpak.
