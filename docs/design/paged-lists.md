# Paged lists

The code is `commonty_storage::lists`; nothing writes it in a release yet.

One format for long sorted lists that change a little at a time: the catalog
and the piece list of a recovery commit (storage.md), and later the file list
of a large space (buckets.md). A small change costs a few pages, however long
the list is. Proposed 2026-12-23; David sees it before a release writes it.

## What it is

A list is items of `(key, value)`, sorted by the key's bytes, in a tree of
pages. A leaf holds items. A page above holds one line for each page below:
its last key, its name, its key to open it, and how many items are under it.
The **root** is a small record of its own, inside the thing that signs it (a
commit, a space's head): format, cut rule, count, height, the top lines, and
up to 32 KiB of **recent changes** not yet put into pages.

**Name.** A page is named by the BLAKE3 hash of its stored bytes. Whoever reads
it checks the name, so a box can only fail to give a page, never give a wrong one.

**Sealing.** A page is sealed under a key made from the owner's page key and
its content, so the same page is the same bytes on every device. That key
stands in the line above it, so opening the root opens the rest. The list of
pieces a box pins is the same tree unsealed: the box has to read it.

## Cutting

- 16 KiB is aimed at, never under 4 (but the last page), never over 64.
- After 4 KiB a page ends at the first item whose key's keyed hash says so,
  with a chance in proportion to the item's size. For a sealed list the hash's
  key is the owner's, so nobody can choose names that cut badly. The level is
  hashed with the key: the keys a level above are the ones that ended pages
  below, and would else all end pages there too.
- The rule looks only at the items since the last cut. So the same list is
  always the same pages, whoever built it and in whatever order.
- Insert, change and delete are one operation: read the page the key falls in,
  cut again from there, stop where a cut meets an old one. That is one page,
  now and then two or three. Splitting and joining need no rules of their own.

## Cost

| Items | Pages, 150 bytes an item | Levels with the root | Written for one change |
|---|---|---|---|
| 1,000 | 10 | 2 | ~18 KiB |
| 10,000 | 90 | 2 | ~26 KiB |
| 1,000,000 | 9,200 | 3 | ~40 KiB |

With recent changes used, a change costs its own size, and pages are written
once every 32 KiB of them. Computed; measured once, at 10,000 items of 150 bytes, one change writes 31 KiB on average and 54 at most. Pages of 64 KiB, as
buckets.md had it, would cost about 130 KiB for one change at a million items.

## Old pages

- Pages are never changed. A new root shares all pages but the few new ones.
- A commit says which pages and pieces it adds and which it drops from the
  commit before it. A box keeps a page while any commit it holds, or must keep
  for its 90 days, needs it (storage.md, retention). Boxes cannot read sealed
  lines, so they go by these lists, never by a guess.
- A box makes its own list for the new commit from the one before and the
  difference, sharing the unchanged pages. So each commit's list is whole there
  and no chain has to be followed, however many commits there were.

## A reader with half the pages

- Pages are stored first, the root last. A box takes a commit only when it
  holds every page the commit names, so a root it gives out is whole there.
- A page that is missing or does not check out is asked for at the other boxes.
- Still missing: the reader says which range of keys it does not know. That is
  never read as empty, never as deleted, and nothing is cleaned up on it.
- Reading one key takes one page a level; comparing two lists, only the pages
  whose names differ.

## Growing

- The root says its format and what a reader **must** understand. A reader that
  does not know one of those refuses it and says "update the app"; anything
  else unknown is kept and written back.
- Items carry a kind. Unknown kinds are kept, copied whole and counted.
- The cut rule has a number. A new rule applies to pages as they are written
  again; both rules can stand in one list.
- Limits are the reader's, not the format's: 8 levels, 64 KiB a page.
- Readers ship one release before the first writer.

## Records and large spaces

- **Large spaces** use this format as it is; buckets.md had the same tree in
  mind, and only its page size changes.
- **Records** (records.md) keep their checkpoint in it: every writer builds the
  same pages from the same state, so agreeing is comparing roots.

## Threats

| Threat | Answer |
|---|---|
| A box gives a wrong or old page | its name does not check out; the root is signed and numbered |
| A box leaves pages out | known by name; other boxes asked; never read as empty |
| Names chosen to make huge or tiny pages | keyed hash; 4 and 64 KiB hold whatever the hash says |
| A page tells a box what is in it | sealed; the box sees sizes and how many change, as with pieces |
| A depth or count that lies | counts are checked on the way down, eight levels at most |
