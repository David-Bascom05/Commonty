# The browser extension: what 1Password's does, and ours

The aim is that nobody misses anything by moving from 1Password's extension
to ours, for passwords. This is what theirs did in December 2026, read from
its public help pages and release notes and told in our words; nothing was
tried in it. How ours works: [extension.md](extension.md).

## What a person still misses, the most used first

Today. Each is in the tables below.

1. **Offering a passkey under the field.** Making one and signing in with it
   are built; one for a name above the site's own is the browser's still.
2. **Choosing what is offered**, by kind. "Not on this site" is built.
3. **Signing in by itself where the button is not plain.** Built, off until it
   is turned on; ours needs a form with one button that can be meant.
4. **A code put in without a press.** Theirs fills it after the login; ours
   brings the menu to it, and a press fills it.
5. **"Sign in with …" remembered.** A new field in a login.
6. **An item seen and changed in the popup**: its notes, own fields, older
   passwords; a new one. Ours copies the three parts used daily and opens the
   app for the rest.
7. **Easy-to-say passwords** from words.
8. **The folder chosen when a login is saved.**
9. **A code's QR picture** read from the page.
10. **Warnings**: a saved password pasted on another site; weak and used twice.
11. **The browser's own password saving turned off.** Another permission.
12. **Cards and addresses typed in a form, saved.**
13. **Without the app**, on Firefox, Safari and Windows: ours is Chromium's
    browsers on Linux and Mac, with the app open.

- **Ours today**: what the Passwords app and its server can already do.
  *Yes*: done. *Kept*: the items hold it, and nothing uses it yet. *No*.
- **Size**: S, one small part; M, several; L, a piece of work of its own.
- **Round**: 1 is the first version, what a person needs daily; then in order.
- **[out]** needs an outside service. **[people]** needs sharing between
  people: nothing new is built on shared spaces for now.

## Filling

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Offers matching logins under the field; arrows, Enter, typing narrows the list | **Built** | – | L | 1 |
| Always needs a press; nothing is filled as a page loads | **Built** | – | S | 1 |
| Two-step logins, shadow roots, pages that change | The finder (its form set passes); filling tried on a form put in later | Filling tried on the rest | M | 1 |
| Fill from the popup, a shortcut and the right-click menu | **Built** | – | S | 1 |
| One-time codes with the login, also in split boxes and on the page after | **Built**, all kinds; on the page after, the menu comes up by itself and takes a press | Nothing but the press | M | 1 |
| Cards and addresses, with lists for dates, states and countries; cards ask first | **Built**; both ask in Commonty's window every time. A state is found only as it is saved | – | M | 1 |
| Not on foreign frames for logins; cards allowed there | **Built**: logins as theirs; a card in a payment company's frame after a question that names both sites | – | M | 1 |
| Signs in by itself after a fill; can be off | **Built**, off until turned on; not for one item | – | S | 1 |
| Per site of an item: anywhere on the site, only this host, never | Kept (`match`) | The app's screen for it, the shared matching | M | 2 |
| Sites that belong together share logins | No (an empty list) | Our own list, kept by hand | M | 2 |
| Ask before filling, chosen per kind of item | Kept (`reprompt`) | The confirm window | S | 2 |
| Open a site and fill it, in one press | **Built**, at the page it was saved for; https only | – | S | 2 |
| Hide on this page, and take that back | **Built**, for a whole site | – | S | 2 |
| Which kinds are offered; the prompt's place; other user names offered in sign-ups | No | Options | S | 2 |
| Favourites first in the list | Yes | Their order | S | 1 |
| Drag a field from the popup onto a page | – | Drag, with the same site check | S | 3 |
| Respects a site's mark not to offer; hidden when printing; "this page fills badly" | – | A mark, a print rule, a report without the page's text | S | 3 |

## Saving and making

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Offers to save a new login and to update a changed one, on one or two pages | **Built**; the old password is kept | – | L | 1 |
| Title and place changed before saving; no doubles | **Built** for the title and user name | The folder | S | 1 |
| Suggests a strong password in a new-password field | **Built** | – | S | 1 |
| Generator in the popup: length, digits, symbols | **Built** | – | S | 1 |
| Saves by hand from a form it missed | **Built** with a right-click | – | S | 1 |
| Saves cards and addresses typed in a form | Items yes | The same question | M | 2 |
| Easy-to-say passwords from words, in several languages; PINs | No | Word lists we may use, in the shared part | M | 2 |
| History of made passwords | **Built**, in the app's generator; one filled by the extension is in it | – | S | 2 |
| Asks while locked, and saves after the unlock | **Built**; held three minutes, by the extension | – | M | 2 |
| Finds a code's QR picture on the page and keeps it in the login | Codes yes, pictures no | Reading QR pictures (a library: to ask) | M | 2 |
| Keeps keys and tokens shown on developer sites | Note and custom fields | A finder for each site | M | 4 |

## Passkeys and other ways in

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Signs in with a passkey; pick between several; or use the browser's own or a key | **Built**, in a question; not yet under the field | – | S | 1 |
| Makes a passkey, new or in a login already there | **Built**, for the exact site | The list of domain endings, for a name above it | M | 1 |
| Passkey first when a login has both; options for each | – | Options | S | 2 |
| One passkey across a company's sites; newer kinds of key | No | Checking the site's published list | M | 3 |
| Remembers "Sign in with …", offers it and starts it | No | A field in the login; the finder for those buttons | M | 2 |

## The popup

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Search over all items; what fits this site first | **Built** for logins; one of another site opens it and is filled there | The other kinds | M | 1 |
| Shows an item; copies a field; reveals one | **Built**: copies user name, password and code; the rest in the app | The page | S | 1 |
| Locked, and unlocked with the app and its fingerprint | **Built** | – | S | 1 |
| Shortcuts for opening, copying, locking, filling | – | Browser commands | S | 1 |
| New item, edit, archive, delete, move, tags, own fields, old passwords | New, edit, delete, folders, own fields; no archive or tags | "Open in Commonty" in round 1; then here | M | 2 |
| Kinds and folders, favourites, large letters, its own window | Mostly in the app | Views | S | 2 |
| Dark look, languages, screen readers, less motion | Light, English | From the kit; screen readers and less motion from round 1 | M | 3 |
| Several accounts at once | The app's account | Follows the app | M | 4 |

## Watching over them

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Warns on a look-alike or unsaved site when a saved password is pasted | No | The paste seen; the app says yes or no | M | 3 |
| Weak and reused passwords | A simple word for strength | A report in the shared part | M | 3 |
| Pages without https; doubles; things about to expire | No | The same report | S | 3 |
| Passwords in known leaks **[out]** | No | Five characters of a hash sent out; a choice, off at first | M | 3 |
| Sites that were broken into **[out]** | No | A public list, fetched whole by the app | M | 3 |
| "This site has codes" or "has passkeys" **[out]** | No | The same, another list | S | 3 |

## Where it runs, and other people

| What theirs does | Ours today | The extension needs | Size | Round |
| --- | --- | --- | --- | --- |
| Chrome, Edge, Brave and Firefox, with the app | The app's door for programs | Native messaging (proved on Linux) | L | 1 |
| Turns the browser's own password saving off | – | A permission asked for then | S | 1 |
| Moves in from other managers | Yes, import | A link to it | S | 1 |
| Safari on a Mac **[out]** (Apple's programme) | – | The same source inside a Mac app | L | 4 |
| Snap and Flatpak browsers: theirs does not connect | – | The system's messaging portal, once on by default | M | 4 |
| Works with no app: another computer, iPhone and iPad | No | A device of its own, keys in the browser: a design of its own | L | 5 |
| Sends an item by a link **[people]** | Built, not live | The app's own page | M | 5 |
| Shared vaults, who may do what **[people]** | Built, not live | Follows the app | M | 5 |
| Made-up mail addresses **[out]** | No | Decided when we get there | M | 5 |
| Made-up card numbers **[out]** | No | A bank's service, in the US alone | M | not planned |
| Company sign-in and rules **[out]** **[people]** | No | – | L | not planned |

Unlike theirs, ours holds no items itself, so it does nothing without the
app until round 5. That is the one large gap in rounds 1 to 4.

Read: support.1password.com (getting started in the browser; saving and
filling; passkeys; one-time passwords; cards and addresses; sign in with a
provider; keyboard shortcuts; the generator; connecting the app; autofill
behaviour, confirmation and security; Watchtower and its privacy; sharing;
Fastmail; Privacy cards; system requirements; additional browsers) and
releases.1password.com/b5x/stable, 2024 to 15 December 2026. Its page on the
extension's settings could not be read, so a small option may be missing. The
list at the top was checked once more through a search of the same pages, not
by reading them whole; opening and filling, signing in by itself, copying a
field, and the code after a login were confirmed so.
