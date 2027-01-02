# Search inside files

How a search finds what is in a person's files: text, code, Markdown, CSV,
PDF with text, Word, Excel and OpenDocument. The screens are Files' own search
and the one on Home. Mail's search (email.md, A large mailbox) uses the same
index; Pages looks through the pages it holds in memory (pages.md, Search),
which are all there already. So does Photos (photos.md, Search), whose
library's records are in memory too.

## What a person sees

- Results come as one types: files by their name first, then those that say it
  inside, the newest first. Every word typed must be there, in the name and
  the text together, in any order, in large or small letters.
- A file found by its text shows the line it was found in, the words marked,
  and where: "Page 3", or "Costs, row 12".
- A click opens the file there: the PDF at the page with its own search
  begun, the sheet at the row, a text or a document at the line.
- It is the same without a network. While files are still to be read, the list
  says how many.
- Two hundred results are shown.

## One search: the spec

Decided with David 2027-01-01. What is built is under One way in for apps. Before it Home looked through the apps one
by one and listed what each says, and most apps have a search of their own.

- **There is one search**, the field in the header, the same in every app and on Home. It
  looks through everything the person has.
- **Inside an app it begins with that app's filter**, shown in the field as a chip:
  [Photos] dog on a beach. Taking the chip off looks through everything; the words
  stay. On Home and outside it begins with none, and a chip is added by choosing it, or
  by typing the app's name.
- **Chips are how a search is narrowed**: an app, and what an app offers besides (Photos: a
  place, a year, an album, videos; Mail: from, with a file; Files: a kind, a folder).
  More than one app can be chosen. Backspace at the beginning takes the last away.
- **Results come as one types**, grouped by app, the best group first; photos as pictures, a
  mail as a mail. In one app the results are that app's own view, as Photos' grid is
  now. With none there, it says how many there are elsewhere.
- **One way in for apps.** Each app gives a provider: ranked results for words and chips,
  the chips it offers, and how to open a result. Home, the header, the CLI
  (`commonty find "dog" --in photos,files`), agents and Monty all ask the same one.
  A new app is found as soon as it has one. A slow app holds up no other.
- **Words and looks are shared, not each app's.** The index of texts is one already
  (below). What a picture shows is a second one beside it, with one model: it finds photos
  in Photos, pictures in Files and pictures in mail. photos.md, Search by what is in
  a photo, says how it works and how fast it is.
- What is hidden or locked in an app is found only where that app shows it: Hidden photos
  nowhere, passwords by name only inside Passwords. An app that is switched off is not
  searched. A program or Monty finds only in what it may read.
- Fast: the first results within 50 ms of a key, all of the device's own within 150 ms.

Tests: each provider is held to one set of checks (order, limits, nothing hidden,
ending when a newer key comes); the chip begins right in each app; taking it off
keeps the words.

## One way in for apps

Built for Photos, Files, Mail, Pages, Music, Movies, Friends and Games. Git is still asked
in its own way by the page of results, at Enter alone, as its boxes are asked. What a picture shows is in photos-search.md.

- An app gives a `Finder` (`app/device/src/find.rs`, `hooks::Service::finder`):
  one function, from words and chips to ranked results, the chips that narrow
  them, how many there are, and the page that opens each. `find::apps` lists
  every app that has one and is on, so a new app is found as soon as it has one.
- The window asks with the command `find`, one call for each app and space: a
  slow app holds up no other. What an app finds is what is on this device. No
  box is asked, so it is the same without a network, and nobody learns of it. A mail
  whose text is not known here is found by what the list says of it.
- Results are in three kinds, in this order: by name and what is known of a thing
  (a day, a place), by what it says, by what it looks like. Within a kind the
  app's own order stands.
- A search has the name of who asks and a number. One with a greater number ends
  those before it; the app looks for that between its steps. A lock ends them all.
- A chip has a kind, a value and, where the app knows it, how many results it leaves.
  Photos: place, album, year and kind. Files: kind and folder. Mail: the sender, and with a
  file. Music: artists, albums, playlists or songs. Movies: films or shows. A chip of another app's kind finds nothing.
- An app that was never opened on a device is not opened for a search there. Music finds in the person's own library alone; the
  catalogues of others are asked over the network, by Music's own search.
- For programs: `find { app, words, chips, limit }` (`find::for_program`, cli.md), one
  app at a time, each with the permission for that app. `commonty find "dog" --in photos,files`
  asks them one after the other. A program that was given some albums searches
  those alone. Passwords is never searched for a program.
- An app that panics at a search is left out with an error, and the others answer.

`find::held_to` is the set of checks for every app's finder, run in the app's own tests:
the limit, the order, each result once, chips that leave what they say, nothing that is
hidden, and ending when a newer one is asked.

| Threat | What stops it | Test |
|---|---|---|
| A hidden or deleted photo is found, or counted | Photos' timeline decides, as on its pages | `photos_hidden_and_trash_are_never_found` (`app/photos`) |
| A search tells a box what is looked for | a message that is not here is not fetched for it | `the_one_search_finds_mail_here_and_asks_no_box` (`app/mail`) |
| A deleted page, or a song or film in Trash, is found | the app's own lists decide | `pages_are_found_by_title_then_text_and_a_deleted_one_by_nothing`, `music_is_found_by_artist_album_and_song_and_trash_by_nothing`, `movies_are_found_by_name_and_year_and_trash_by_nothing` |
| A search tells a service what was typed, or finds a friend that was by the name they showed | Friends are found in what this device has read | `friends_are_found_by_both_names_and_nobody_is_asked` |
| A search asks a box or the controller about game servers, or finds one in Trash or not said yes to | the servers as last heard | `servers_are_found_as_last_heard_and_nobody_is_asked` |
| A program finds more than it was given | the finder itself keeps to the program's albums | `photos_hidden_and_trash_are_never_found` (`app/photos`), `photos_requests_are_checked` (`app/agent`) |
| An app's own files show among the person's | the list of the person's files decides | `files_are_found_by_name_then_by_what_they_say_and_narrowed` (`app/files`) |
| An app that is off is searched | it is refused before it is asked | `an_app_that_is_off_is_not_searched` (`app/device`) |
| One bad or slow app stops the search | each is asked by itself, a panic is caught | `an_app_that_panics_is_left_out_and_a_slow_one_ends_at_a_newer_key_and_at_the_lock` |

## The field and the page

- The header's field has chips before the words (`kit/header.js`). On an app's page
  with a search it begins with that app's; what is typed there is that app's own
  search. Taken off, by a press or by Backspace before the first letter, the same
  words are looked for everywhere (`screens/search.js`).
- On Home and on a page with no search of its own, the first letter opens the results, and
  typing goes on in the header. A character that is put together of several keys, as in
  Chinese, is waited for.
- A chip is added by choosing it under the title, or by typing an app's name and a space at
  the beginning. Inside an app a name typed is a word like any other, since "photos from
  Ann" is a fair search of Mail.
- Each app is one group. What is called exactly so is best, then what begins so, then by
  name, by what it says, by what it looks like; Home's order decides between equals. Groups
  wait 60 ms for one another, so that the best is first. After that one that is shown keeps
  its place, and a slower one comes below.
- With one app chosen the page shows what it found, up to 200, and "Show all" opens the
  app's own page. With nothing found there, and in Photos', Files' and Mail's own
  search, it says how many there are in the other apps.
- A letter typed asks no box. Git still asks one, so it is searched at Enter alone.

| Threat | What stops it | Test |
|---|---|---|
| A letter typed tells a box what is looked for | what asks a box is asked at Enter alone | `tests/window/one_search.mjs` |
| The answer to older words is shown for newer ones | each search has a number, here and on the device | `tests/window/one_search.mjs` |

## The index

- It is on this device only, and never synced: the boxes see nothing of it, not
  its size and not that anyone searched. Each device makes its own.
- One index for every app (`app/device/src/shelf.rs`), with a file of it for each:
  `files-search-<account>/texts`, `mail-search-<account>/texts`. Parts of
  about a megabyte of text, compressed, each sealed to a key of this device's
  that opens only while unlocked. A lock drops all that was read of it.
- It holds the texts themselves, not a list of words: any part of a word is
  found, in any language, and the line can be shown without the file. A search
  reads the parts on up to four processors; one typed on from the last reads only
  the parts that held something.
- A text is kept by what is in the file, so a file renamed, moved or copied is
  not read again. One changed is read again, and the text of one that is gone
  leaves the index at the next look, behind the window.
- A device that was removed drops Mail's texts with their key once it learns of it.
- A damaged part is dropped and its files are read again; so is the whole file
  when it is lost. App 0.14 and earlier know nothing of it and leave it alone.

## Reading the files

- Behind the window (`app/files/src/search.rs`), after an unlock, a sync or
  a change, the newest files first, one at a time. After each it rests as
  long as the file took, three times that on the battery. Files on their way in
  or out go first; a box that is away holds the reading up for 30 seconds a
  file at most.
- It holds no lock while a file is read or its words are found, so nothing a
  person does waits for it.
- A computer fetches from the boxes what it does not have, once for each
  file. A phone reads only what is on it: the rest would cost its owner's data
  and battery.
- The words are read by `core/words`: safe Rust, no network, nothing run, and
  nothing outside the file is looked at. Excel's numbers are found as they are,
  without the commas between thousands (typed with them, they are found too),
  dates as 2026-03-14 and shares as 12.5%.
- Not read: files over 64 MB, text after the first 4 MB of a file, hidden sheets,
  text taken out in tracked changes, a PDF or package with a password, and scanned
  pages, which have no text. The index stops growing at 1 GB, and older files are
  then found by name alone.
- A shared space's files are found by name only: reading one there holds the
  device's storage while a box is asked, which would keep people waiting.

## Threats

| Threat | What stops it | Test |
|---|---|---|
| A file made to break its reader | safe Rust; an end for every cut and every changed byte | `a_file_that_is_damaged_or_too_much_ends_and_says_so` (`core/words`) |
| A package that unpacks without end | what comes out is counted: 512 MB a file, none of it held; tags 256 deep | `a_package_that_unpacks_without_end_is_stopped` |
| A file that names another, or an address | links out of a package are not followed | `excel_is_read_row_by_row_as_its_cells_are_shown` |
| Someone reads the disk | the texts and whose they are, sealed to this device's key | `the_texts_are_sealed_and_go_with_the_lock` (`app/files`) |
| Someone at a locked app | a lock ends the search and the reading | the same |
| A deleted file is still found, or its text stays | the list decides what is found; the text goes at the next look | `a_word_in_a_file_finds_it_with_its_line_and_the_index_follows_the_files` |
| One bad file stops the others | it is kept as read, with what was read of it | `a_file_no_reader_can_read_is_asked_once_and_holds_no_other_up` |
| A line that is a web page | shown as text, never as HTML | `a line is shown as text` (`tests/web/found.test.mjs`) |
