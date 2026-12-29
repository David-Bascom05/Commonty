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
