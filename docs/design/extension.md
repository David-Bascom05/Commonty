# The browser extension

Status: the first piece is built: choose a login field, press a login in the
menu, and it is filled; the same from the popup. And a login sent is offered
for saving, a changed password for updating; one-time codes are filled in
fields that ask for one; a field for a new password is offered a strong one;
the popup looks through all logins, opens a site and fills it there in one
press, and copies a user name, password or code; after a login the menu for
its code comes up by itself; a right-click on a field fills or saves a
login where the finder saw none; a card or an address is filled in a page's
own form after a yes in Commonty. For Chrome, Chromium, Edge
and Brave on Linux and Mac, tried on Linux in Chromium. The rest below is the
plan. What 1Password's does and the rounds to match it: [extension-parity.md](extension-parity.md).

**Version 1** fills user names, passwords, one-time codes, passkeys, cards
and addresses; offers to save and to update; makes passwords; shows a list
when several fit; searches in its popup; has a shortcut and a right-click
menu. It is there in the moment a field is chosen and otherwise unseen.

## Where the keys are

**The running app answers; the extension holds nothing.** The browser starts
the app's own command (`commonty-cli`, which comes with the app), which
carries messages to the app's one door for programs ([agent.md](agent.md)).
The app has one more service there, Passwords, with its own switch in
Developer settings, off to start with. Turning it on tells the browsers on
this computer where the command is; turning it off takes that away. No second
door, no second list of what is allowed. **An exception to a rule** in
[cli.md](cli.md), that no program gets passwords: this one answers a known
browser alone, one site and one login at a time.

- The extension asks "what fits this site?" and gets titles and user names.
  After a press it gets the values for that one form. Passkeys are signed
  and codes made in the app. A new password is made there too; the popup shows
  it, and copies it or puts it in the page's field for one.
- **App closed**: the popup says so. **Passwords closed**: a press opens it in
  the app. **Locked**: after a press on Unlock, the app's
  own window asks for the PIN; the browser never does. Locking the app ends
  the connection.
- **Windows**: the host is named in this user's registry, under each browser
  that is there. Chrome, Edge and Brave start it through a shell there:
  the system's own `cmd.exe` counts as the browser only where a browser started
  it and its whole command line is our command, for our extension, between the
  browser's two pipes. This tells our browser's start from another extension's
  script, not from a program that names the browser as its parent (Safety). CI tries it on Windows (`app.yml`). On **Mac** it is built, not tried. The agent knows a browser there by its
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

Each has a test of that name before the part ships: in
`tests/extension/fill.mjs`, `core/passwords` (`fit.rs`, `tests/server.rs`) or
`app/agent`.

| Threat | What holds | Test |
| --- | --- | --- |
| Another site gets a login | The site comes from the browser's own record of the frame, never from the page, and **the app** compares it: scheme, host and port as saved. Another host of the same site is offered below, marked, with one more press | `other_site_gets_nothing` |
| Someone on the way reads what is filled | On a site without encryption (http) a login is marked and takes one more press. Not in the house: this computer, private addresses, names like `printer.local` | `an_unencrypted_site_is_pressed_twice_but_not_one_in_the_house` |
| A login that asks for its PIN is given without it | It is listed and marked. A press brings Commonty's own window with the PIN question, which names the login and the site; the PIN gives that login to that site, once. The browser never sees a PIN, and is never told whether a password it sends is that login's | `a_pin_login_asks_in_the_app`, `a_pin_login_is_given_once_after_the_pin`, `a_pin_logins_password_is_never_compared` |
| Look-alike names | Compared letter for letter; a name in mixed alphabets is shown in its plain `xn--` form. Nothing fits, so nothing is offered | `look_alike_is_not_offered` |
| Filling unasked | Never without a press: a script in a page, an advert's too, can read a field once filled, so filling at load would hand over logins nobody meant to use | `nothing_before_a_press` |
| Hidden fields and frames | A login, a code or a new password goes only into a field that a person can see or scroll to: not faded (less than two fifths left), clipped, masked, moved away or cut off by what it is in, as it is at that moment. Not looked at: what lies over the field, as many a site draws its label there, and its colours; so a field under something else, or in the colour of what is behind it, is filled. In a frame of another site no login. A frame is the page's own (`ownframe.js`) at the same address, or by https at a name under the page's (`login.shop.example` in `shop.example`); never the other way round nor beside it, as whoever is given a name under a site is not that site. Where its address is not the page's, the first press says whose it is ("This part of the page belongs to login.shop.example") and a second fills; no key fills there, and nothing is sent by itself. A host where people get names of their own (github.io, and every other in the public suffix list, `suffixes.js`) is nobody's: a frame there is never that host's page's. The app compares the login with the frame's own address all the same. "Not on this site" said of the page holds in its frames | `a password goes into no field that nobody sees`, `hidden_and_foreign_frames` |
| Clickjacking: the page covers, moves or fades the menu | The menu is the extension's own page, in the top layer, takes only real presses, waits until it has been seen for a moment, takes none while covered or faded, and closes if moved or when anything goes to full screen or leaves it. Cards and addresses always ask in Commonty's window, as every site could try for them. A fooled press still gives a site only its own login | `covered_menu_takes_no_press` |
| The page watches the extension | No file of ours can be fetched under a lasting address. A page can still notice the menu's box after a person's press in a field, and from whether it stays and how high it is, whether there is a login for this site and about how many; not whose, nor any word of them | `page_learns_no_item` |
| Secrets lying about | None in a page's script before the press, none in the extension's storage or log, ever. A login just sent is held in the worker's memory, three minutes at most, until it is answered for; the question itself never gets the password | `no_secret_before_press` |
| Another program poses as the browser | The app reads from the system who asks. The command must be started by the browser, with no other program between, for our extension's name. Not held off: a script the browser starts that turns into our command (`exec`), and on Windows a program that starts our command with the browser named as its parent, as any program of the same person can there; for both see below | `started_by_the_browser` |
| A change made from a browser loses a password | The old one goes on top of the login's older ones first; only for the very site it is saved for; one that asks for the PIN is changed in the app alone | `a_browser_keeps_a_login_and_never_loses_a_password` |
| A page gets a login saved | Only one that was sent with a person's press behind it, for its own site, and after a press on the question, which takes none while covered, faded or moved; ten a minute | `covered_question_takes_no_press`, `not every press is a login sent` |
| A login typed in the popup goes to the wrong site, or over another | It is for the site the popup was opened over, by the browser's word, and the form names it. One that is there already is not written again, nor over: the form says so. What is typed is held by the popup alone until "Save" | `a new login typed in the popup` |
| The browser asks for everything | More than 30 different sites in a minute, or 30 different logins in an hour: the app's own window asks, also at "Allow everything"; after a no, nothing new for a minute. More than ten different logins in a minute are refused without a question. Tabs that come back ask nothing: only a press does | `a_rush_is_stopped`, `many_logins_in_an_hour_are_asked_about`, `a_browsers_questions_are_asked_at_every_level`, `fifty tabs at once` |
| A right-click fills or reads where nothing else would | It chooses the field, not the site: the same question to the app, the same press in the menu, and not in a frame of another site. What is typed is read only for "Save this login", and kept only after a press on the question | `a_right_click_opens_no_other_site` |
| A login opened from the popup is filled on another site | One press opens the page it was saved for (its path, never what follows a `?`), and fills it there once, within half a minute. The app is asked with the site the browser shows then, so a site that has moved or was taken over gets nothing. Not where a person has begun, not over http, not on another host of the site: there the menu is, with its warning | `opened_and_filled_only_where_it_is_saved`, `a_login_opens_at_the_page_it_was_saved_for` |
| What is copied from the popup | A press on its name; user names are there already, a password or code is put there by the app, counts as a login filled, and is never in the browser. By the login's own site, as the app told it. One that asks for the PIN is copied in the app alone. The clipboard is the computer's: other programs read it, so it is taken away again after 90 seconds (below) | `copied from the popup`, `copied by a key in the popup` |
| A login's note and own fields are read in bulk, or by a page | Only in the popup, after a press on that login; by its own site, and counted as a login filled. A list says only that there are some. Of a hidden field the popup has the name alone: the app copies it. One that asks for the PIN is looked at in the app alone. Another program that poses as the browser gets what a login filled gives it, and the note | `a_note_and_own_fields_are_shown_and_a_hidden_one_is_not`, `copied from the popup` |
| A page's picture is made to harm the app, or to change a login | The size is checked before anything is made of it; no `unsafe`; every loop has a bound that the picture does not set; what cannot be put right is not read. Words that set up no codes are told to nobody. What the picture calls itself is the page's word: it is shown beside the login a person chose, and codes already there are never written over | `hostile_pictures_end_soon`, `a_damaged_picture_is_read_right_or_not_at_all`, `a_picture_adds_codes_to_a_login_without`, `a code's QR picture, from the popup` |
| A person pastes a saved password on another site | The script there sees a person's paste into a password field and gives it to the app, which says for which other site it is kept; the question names both sites, and one press empties the field. A warning, not a lock: the page has the password by then, and the words say so. No word where a login of this site has it too, below eight letters, of a login that asks for the PIN, on a site with one of those (it may be that one's, which nobody is told), or while Passwords is closed. Ten a minute over all sites, as an answer is a yes or no to "is this a password here?": the page can see that the question came up, and a program that poses as the browser is told the login's name and site. It can be turned off | `a_password_of_another_site_is_known_by_that_site`, `a_pasted_password_is_looked_for_a_few_times_a_minute`, `a password pasted on another site` |
| A site gets a card or an address nobody meant to give, or counts them | Asked in Commonty's window every time, naming that site whole and what it gets; only the parts in sight (in a company's frame on a shop's page, as far as the shop is honest); https only; one height | `a_card_is_given_after_a_yes_each_time`, `the_question_says_all_that_is_given`, `a_sites_owner_is_set_apart`, `a_card_goes_over_https_or_to_this_computer_alone`, `a field nobody sees is neither asked for nor filled`, `a_frame_gets_a_card_by_its_own_name`, `a frame the browser does not vouch for, or nobody sees, gets no card`, `a_site_learns_no_card_and_gets_none_unasked` |
| A page asks for another site's passkey, or says it is another | The site is the browser's word; the app signs for it alone, with its name in what is signed | `a_lying_page_gets_no_passkey`, `a_passkey_answers_no_other_site` |
| A page asks without a press whether a passkey of its own is here | Nothing before a press, one request for each, and every no alike in words and time | `a_page_that_asks_silently_learns_nothing` |
| A page that waits for a passkey under a field learns who is there | It is held in the page, and the app is asked only after a press in the field, by the browser's word for the site; nothing is answered but a signature | `a_page_waiting_for_a_passkey_gets_no_other` |
| A site has a passkey made for another, or without anyone knowing | For its own name alone, after a press on the page and one on the question; kept before the site hears of it | `one_is_made_for_the_very_site_alone`, `no passkey is made unasked, for another site, or after a no` |
| A site is told the person was proven when nobody was | Only by the PIN given for that one request | `a_passkey_signs_for_its_site_and_says_proven_only_after_the_pin` |
| Something of a login is stored in the browser | Settings alone, read back whole | `what is stored` |
| A form is sent that a person did not mean to send | Off until it is chosen; one clear button, everything filled, else left | `signs in by itself only once that is chosen` |
| A page brings up the menu for a code | Only in the tab, on the very site, and within three minutes of a login with codes being filled there; once, for that login alone; filled by a press like any other. What the extension keeps for it is the login's id | `the code after a login comes up by itself` |
| The popup's search reads every name | It answers with eight at most, by name, user name and website (with its path) alone, without a secret. More than 100 different logins in an hour are asked about in the app, also at "Allow everything". One found for another site opens that site and is never filled on this one | `a_search_through_everything_is_asked_about`, `a_search_says_no_secret_and_fills_nothing_elsewhere` |
| A page tries passwords by sending its form again and again: whether the question to save comes up shows if one was right | Ten logins sent on one site in a minute are compared, whatever came of them; then no question comes up. So a page can try ten a minute, for as long as a person goes on pressing there, on the logins of its own site and of a host it is inside of, or that is inside it; never on one that asks for the PIN | `a_page_cannot_guess_a_password`, `a_site_has_ten_logins_a_minute_compared` |
| Something is written among the passwords made | From a browser only one made for it since Passwords was opened, once it is used | `a_browser_keeps_only_a_password_that_was_made_for_it` |
| A bad update | Below | `package_is_the_source` |

What it cannot hold off: a site that is itself broken into, which reads what
is typed, or a program that already runs as you and uses your browser. The
app knows the browser, not what runs in it: such a program can start the
allowed browser with an extension of its own under our id (the id comes from
a public key) and gets what ours gets, without a new question; so does one
that puts a script in the browser's folder of hosts, for the browser to start
and to turn into our command. On Windows no such detour is needed: any program
of yours can start our command and name the browser as its parent, and the
system then tells us the browser's name. Such a program can as well attack the
browser itself. What still holds against all of them, at most: the titles and user names for 30 sites
a minute that it names, and one login at a time for them, with its one-time
code now (never the secret behind it), ten different ones a minute and 30 an
hour, and by searching the titles, user names and websites of 100 logins an
hour, before the app's window asks; and it can add logins, or
change the password of one for a site it names, ten a minute, the old one
kept. Only while the switch is on, the app unlocked and Passwords open; never
a list of everything, nor a login that asks for the PIN, nor whether a
password tried on such a one is right. A program that only calls itself a browser is asked about, by its path.

**Updates** come from each browser's store, signed by the store. Chrome's
takes a second signature of ours, so a stolen store account is not enough: we
turn that on. No code is fetched. The files shipped are the source, unbuilt,
so anyone can compare them.

**Cards and addresses** belong to no site, so any site could try for one:

- **A press in the field** brings up the first (favourites first), with a
  card's last four digits or a person's name; the others after one more press.
- **The person is asked every time in Commonty's own window**, which names the
  site and each thing it gets, the security code, phone and e-mail too; the
  PIN as well for one that asks for it. A press taken by a trick in the page
  gives nothing. A yes is for one entry, those parts and that site, once,
  within 30 seconds; after a no that site has no more questions for a minute.
- **The site's name is shown whole**, wrapped, never cut, and the part that
  says whose it is set apart: the last two words, or three as in `shop.co.uk`,
  as there is no public list of endings yet. A name in another script is shown
  in its `xn--` form, so one that looks like another does not pass for it.
- **Only the parts the form shows** leave the app: no security code for a form
  without a field for it. A field that is faded, cut off, moved away or under
  something else is not asked for, and not filled; one in the background's own
  colour, or under something that lets presses through, is not told from others,
  so the question names what it would get. Passport and national numbers are never offered.
- **Over https alone**, or on this computer itself: a name in the house is
  whoever's answers to it.
- **In a payment company's frame**, as many shops have it, cards alone, and
  only where the shop and the company are both on https. The question says
  who gets the card, the company, and the shop it is shown on; a no holds both
  back. Whose frame and whose page it is are the browser's record of who sent
  the message; a sandboxed frame has no site, and one inside another frame is
  not looked at: both get nothing. Such a frame is often as low as its one
  field, so the menu is drawn in the window's page. The frame says a word made
  for this once to that page, and the browser says which frame it came from (a
  message the page made itself is not heard); a frame that is hidden or
  covered there gets nothing. After one yes each frame of that very site on
  the page gets what its own fields show, and no other frame gets anything.
- **What that sight is worth**: it keeps a card out of a frame that is hidden
  by chance or forgotten, not out of one the shop means to hide. The shop's
  page hears the word too, can keep it from us and have a frame in sight say
  it, so that a hidden frame of the company passes for that one. What holds
  against such a shop: the card goes to the company that the question names
  and to nobody else, the shop's own page cannot read it there, and nothing
  goes without that yes.
- **What a page can notice**: that some card or address is kept, once a person
  presses in such a field, and after a press on "Others" that there is more
  than one; not how many, the menu being always as high.
- Dates go in as the field writes them; in a list the entry that says the same
  is chosen, months and countries in the page's language too, or none.

**Passkeys**: signing in with one that is kept in a login. A script of ours in
the page (`passkeys.js`) takes the page's call and asks; the page can see and
change that script, so nothing it says is believed:

- **Whose site it is** comes from the browser's own record of the frame that
  asked, never from the page or our script in it. The app holds the name the
  page wants a passkey for against that site: itself or one it is under, over
  https. Only the window's own page is answered, no frame in it.
- **The key** stays in the app, which writes what is signed itself, the site's
  name in it. The browser gets the signature.
- **Only after a press on the page**, one request for each, within five
  seconds. A page that asks by itself gets nothing, and the app is not asked:
  it would know its visitors by their passkeys, signed out too.
- **Every no is the same**: none here, not pressed, not allowed, locked. The
  same answer, after the same 0.7 seconds; then the browser's own window.
- **A press** in our question picks the passkey, by the rules of the menu.
- **"The person is proven"** is told to the site only after the PIN was given
  in Commonty's window for that one request, tied to it by its challenge. A
  site that insists on it, or a login that asks for its PIN, asks each time.
- **Under the field**: a site that takes a passkey there says so when its page
  opens. That waits in the page: neither the app nor the site hears anything
  until a person presses in the field. Then the menu has the passkeys that fit
  first, and the logins after them. A press signs the site's request as it is
  at that moment. The browser's own list stays; the first one pressed counts.
- **None that fits, locked, or "Another way"**: the browser's own window, as
  without us.

**Making one** goes the same way, by the same rules: only after a press on the
page, every no alike, the site by the browser's word.

- **The question** names the site and the user name the site gives, and says
  where it is kept: that person's login for this very site, or a new one.
- **Kept first**, then the site hears of it. If it cannot be saved, there is none.
- **For the site's name or one it is under**, as browsers have it:
  `www.shop.example` may have one for `shop.example`. Never for a name under
  which others get theirs, as `github.io`: the app holds it against the public
  suffix list. The question and the PIN's name the one it is for, and the
  question who asks. For a security key the browser's own window comes up.
- The site gets the public half, and no word of what made it. "The person is
  proven" is said as above, after the PIN for that one request: the PIN to make
  one is not good to sign in, nor the other way round.

**A code's QR picture.** A site that sets up one-time codes shows their key as
a QR code. In the popup, a login without codes offers "Add a code from this
page". After that press the square pictures in sight on the page, six at most
and 1024 dots a side, go to the app as dark and light dots. The app reads them
(`core/passwords/src/qr.rs`, our own: flat and upright, as pages draw them, no
camera's) and tells the popup the site and the account that the picture names,
never the key. A second press keeps that same picture's codes in the login,
whatever the page shows by then. Only `otpauth://totp` is taken, on https, for
a login of that site. A login that has codes keeps them, and one that asks for
the PIN is changed in the app. A picture from another address is not the
page's to read, nor is one in a frame: there, and for all that is not read,
the popup says to type the key in Commonty. No new permission.

**A copied password** is put on the clipboard by the app and taken off again
by it after 90 seconds, if nothing else was copied since (passwords.md,
Copying): a browser lets an extension do the second only with leave to read
all that is copied, which is not asked for. The password does not come to the
browser at all. Locked, closed, not running, or on a desktop that lets only
the window in front copy, the popup says so and nothing is copied. A user name
stays on the clipboard, as in the app. The popup's settings say both.

**Keys that copy**: with a login chosen by the arrows, U copies its user name,
C its password and T its one-time code, the first two as in the app's list.
They do what the buttons under "Copy" do, no more: only a person's own key
counts, none while words are typed, held down or with Ctrl, Alt or Command;
one that asks for the PIN is copied in the app.

**Settings** (`settings.js`) are the one thing the extension stores, in the
browser on this computer: whether it signs in by itself, off until a person
turns it on in the popup; which kinds it does not offer by itself, by our own
seven words for them (logins with their codes, passkeys, new passwords, cards,
addresses, the question to save, the warning of a password of another site); and the names of the sites where a person pressed
"Not on this site", as `shop.example`, never a page's address. There no menu,
code or question to save comes by itself, and the app is not asked; the popup
and a right-click work as before: a right-click is the person asking, and
"Fill a login" has the passkeys there too. A kind that is turned off is not
offered on any site, in any state (locked, or just unlocked), nor by a
right-click, which says that it is turned off; the app is not asked for it.
"Save this login" still saves, what is turned off being only the question. A site is taken back in the popup's settings;
the browser clears the name from its file some time later. No login or search
is kept. A test reads all that is stored after every other test, by the
browser's word and in its files.

**Signing in by itself**: after a press has filled a form whole, the form's own
button is pressed. Not when something else there is empty, when more than one
button could be meant ("Sign in with ..." never is), for a made password, or
for fields named by hand; then the form is filled and left.

**Permissions**: reading and changing pages on all sites (to find fields;
the browser words it frighteningly, so the first start explains it before);
`nativeMessaging` (the app); `scripting` (the finder only where there is a
field); `contextMenus` (a right-click on a field). `storage` (settings, no item). Asked only when wanted:
`privacy`, to turn off the browser's own saving. Not history, tabs or traffic.

## Browsers

One source of plain JavaScript, no library, no build step.

| | What differs | What only David can do |
| --- | --- | --- |
| Chrome, Brave | Brave installs from Chrome's store | A developer account, $5 once; accept its terms |
| Edge | The same package | An account, no fee |
| Firefox | The same package, 153 or later: a page in place of the worker, below; each version signed by Mozilla; says what leaves the browser for the app on the same computer (logins, and for which site) | An account |
| Safari | Inside a Mac app; other messaging (not tried) | Apple's programme, $99 a year, or its waiver for a nonprofit |

Stores ask for one purpose, the fewest permissions with a reason for each, a
privacy page and pictures. Order: Chrome with Brave, Edge, Firefox; Safari in
round 4.

In Firefox the browser has no word of its own on whether a menu is covered. So
the script in the page looks (`box.js`), ten times a second and at each press:
nothing came up over the menu after it (a popover, a dialog, a part gone to
full screen, also one that was there before), the page has not faded, clipped or turned
it, and five points of it are it. Something raised since puts ours up again, and
no press counts for a quarter of a second; the menu under a field closes at any change
of full screen, as in every browser. A frame cannot tell what lies over
itself: the menu for a field in one is drawn and watched by the script in the
window's page, as a payment company's is, and before the form is filled that
script says that the frame is still in sight. A frame within a frame has no
menu there: the popup's parts can be copied.

## Parts

In `app/extension/`:

- **Watcher** (content script, every page): sees whether there is a field,
  and does nothing else.
- **Finder** (`read.js`, `find.js`; only where there is one): says which field
  is what. It never reads what is typed, but in a user name's field while the
  menu is up: that narrows the menu, and goes no further than it.
- **Sent** (`sent.js`; the same frames): reads the user name and password as
  a person sends them, never while they are typed, and gives them to the
  worker.
- **Pasted** (`pasted.js`; the same frames): a password that a person pastes
  into a password field, given to the worker for the app to compare; it is
  held by neither. No clipboard permission: the browser hands a paste to the
  page's scripts.
- **The question to save** has the names of the person's own folders for a new
  login, so that one can be picked, and so has "New login" in the popup. The site's page never has them; the
  browser's extension does, and so would a program that poses as the browser.
- **Worker** (background): the one part that speaks to the app; adds the site
  as the browser knows it. Ends when idle.
- **Menu, save question, popup, options, first start**: the extension's own
  pages, drawn with the app's kit.
- **Passkey page script**: passes a site's passkey request on.

**Shared with the app**, one Rust part under `core/passwords/`: which items
fit a site, the generator, codes, passkey signing, later the report on weak
ones. The Passwords screen is to use the same. Built: which items fit
(`fit.rs`), one-time codes (`codes.rs`) and new passwords (`made.rs`). For
logins "another host of the same site" means one name inside the other.

**Budgets**: a page without fields ≤ 1 ms and 4 KB of script; with fields
≤ 10 ms the first time and ≤ 1 MB; press to menu ≤ 100 ms; popup ≤ 150 ms;
the package ≤ 500 KB.

## Tests

`tests/extension/forms.mjs` is our own set of login shapes: two-step, shadow
roots, frames, changing pages, codes in six boxes, cards in parts, traps,
other languages. Every threat above is a page there too. They run in real
browsers without a window or sound; a form that fails in life is added.

CI runs a small set of them (`fill.mjs --quick`, the check `extension-window`)
when the extension or these tests have changed: each part of the extension
once, in under two minutes and without any network. The app's side of it is
the tests' own (`stand-in.mjs`), as building the real one takes longer than all
of them. The whole set, through the real command and the real door, is run by
hand before a change to the extension is ready.

## Proved

On Linux in Chromium 159 (`tests/extension/browser.mjs`, `fill.mjs`):

- The finder is right on all 48 forms. They are ours, so this shows it does
  what we meant, not how it does on the web at large. On 3,000 elements: 0.5
  to 1 ms with no field and 1 to 2 ms with 60; the first time up to 9 ms.
- The extension as it is, through the real command and the real door, to a
  stand-in app with made-up logins: the menu, the keyboard, a form put in
  later, a frame of the same site, locked, closed, the popup, and the threats
  above. From the press to the menu drawn took 77 ms (middle of nine; most
  81), and 94 ms (most 95) when the browser had put the extension to sleep.
  With a stand-in app: the real one adds its own time.
- A login's whole life (saved, offered, filled, sent, its password changed) on
  forty-eight pages of our own shaped like real ones (`real.mjs`), and nothing
  offered or filled there on another site or without encryption. A field in a
  closed shadow root is found as well; the menu goes into a window the page
  has opened over itself, as nothing outside it can be pressed. A field that
  the page cuts off to nothing is a trap, and left alone.
- In a real Firefox 153 (`firefox.mjs`), through the same command and door: the
  menu, the keyboard, a login filled and saved, a one-time code, another site
  refused, a page that covers the menu, and locked; a passkey made and
  signed in with; a card and an address;
  the browser's own right-click menu; the popup by its button and by its key
  (Ctrl+Shift+L on Linux, where Firefox has Ctrl+Shift+Y for its downloads).
- Windows' own start of the command, without a browser (`app/agent/tests/browser_start.rs`):
  a program named as a browser starts it through the system's shell, itself, and
  as Firefox does, from a folder with a space in its name. Each is answered; a
  shell with more to do and a program of another name are not. The registry's
  part runs under a key of the test's own.
- The agent's ordinary rule looks past a shell script to the browser that ran
  it. Hence "with no shell between" above.

Not tried: the running app itself with a real login (its part is compiled,
and its reads are tested in `core/passwords`); Edge, Brave, Safari, Mac, Snap, Flatpak;
a payment company's frames in Firefox. On Windows CI runs
`firefox.mjs` and a small part of `fill.mjs`; no person has used it there.
