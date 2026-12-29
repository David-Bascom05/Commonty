# Mail: the form of the list

What another form of Mail's list would bring and cost with 300,000 mails.
Nothing here is built. How Mail works: [email.md](email.md).

## In five minutes

**Today** the list is one sealed file, `mail/index.json`: 21 MB at 50,000
mails, 130 MB at 300,000. It is read whole into memory, and each change writes
it whole again.

**What a person feels.** With 50,000 mails nothing. With 300,000 the first list
after the app is started takes 1.3 s, a mark is saved in about half a second
(behind the screen, which does not wait), and the app holds 740 MB, with
1.8 GB at the worst moment of a sync. A phone is likely to end an app of that
size, so on a phone this is the real limit.

**What to do.** Move the list to the shared record store
([records.md](records.md)), after Contacts and Calendar have shown it in use,
and not to a form of Mail's own. Until then keep the one file.

**What it does not solve.** Storage keeps a line for each file, and each mail
is a file: that catalog is 19 MB at 50,000 mails and 118 MB at 300,000. A new
list leaves it as it is. Both have to change before 300,000 mails are light.

## Measured

One laptop-like cloud machine, release build, made-up mails, a box in the same
process. No phone was measured.

| The whole app | 50,000 | 300,000 |
| --- | --- | --- |
| First list after the start | 0.2 s | 1.3 s |
| First list after a later unlock | not taken alone | 0.33 s |
| One mark, saved on the device | 80 ms | 440–610 ms |
| Memory after reading a few mails | 181 MB | 739 MB |
| Memory at the worst moment of a sync | 501 MB | 1.8 GB |
| Memory while locked | 259 MB | 303 MB |
| Storage's catalog on the disk | 19 MB | 118 MB |

| The list alone | 50,000 | 300,000 |
| --- | --- | --- |
| File | 21 MB | 130 MB |
| Write as bytes | 20 ms | 115 ms |
| Read from bytes | 50 ms | 295 ms |
| Merge of two devices' changes | 0.3 s | 2.1 s |
| Memory held | 34 MB | 191 MB |
| Memory at the worst moment of a merge | 234 MB | 1.5 GB |

What one change sends, the list cut into pieces as storage cuts it and packed:

| Change | 50,000 | 300,000 |
| --- | --- | --- |
| One mail marked | 0.5 MB | 0.6 MB |
| One new mail | 0.1 MB | 1.0 MB |
| 100 marks here and there | 3 MB, all of it | 18 MB, nearly all of it |

The box itself grew by 1 MB for a mark at 300,000. At 50,000 it grew by 7 to
8 MB, more than the list explains; why has not been looked into.

## The four forms

Figures for forms 2 to 4 are worked out from the measurements above and from
the designs named, unless they say measured.

| At 300,000 mails | 1. One file, as now | 2. A file for each 1,000 mails | 3. Storage's paged list | 4. The record store |
| --- | --- | --- | --- | --- |
| One mark, written | 130 MB | 0.45 MB | about 40 KB | under 512 bytes |
| 100 marks here and there | 130 MB | up to 45 MB | up to 1.6 MB | under 50 KB |
| Two devices' changes merged | whole list | the files both changed | the pages that differ | the changes: 10,000 in 7 ms, measured |
| First list | reads all | reads one file | reads 3 pages | 9 ms at 100,000, measured |
| Memory | whole list | what is read | what is read | what is read, once its open work is done |
| Counts, search by sender, one folder | from memory | needs an index of our own | needs an index of our own | its own indexes |
| Files more in the catalog | 1 | 300 | none | none |
| Work in Mail | none | large | large | large |
| Work elsewhere | none | none | storage has to offer it to apps | the way in for apps, a box release |
| Form David has seen | yes | no | not yet | yes |

**Form 2** needs nobody else, and helps memory and writing at once. But it is a
store of Mail's own: which file a mail is in, an index for unread counts,
folders, labels and conversations, and a merge across files that are not all
there. All of that would be thrown away for form 4.

**Form 3** is good for a long list that is read in one order. Mail's is read by
folder, label, sender and conversation, so it would need the same indexes.

**Form 4** has them already, sends the least, and keeps two devices' changes to
the same mail field by field, which Mail now does by hand.

## What form 4 waits for

1. The mends of the record store (#1781) in main, and a box release that
   carries records.
2. Its memory: today an opened page is kept until the copy is built again, and
   two devices of 100,000 entries in one test took up to 900 MB. It has to hold
   300,000 mails in a bounded amount before Mail gains anything.
3. A measurement of this list in it: 300,000 records of about 450 bytes,
   opened, listed by folder, marked and merged, on a phone too.
4. The app's way into the store (`app/device`), first used by Contacts.

## The change-over

- **The old file stays** and is not written any more once every device of the
  person is on a version that knows records. Until then the devices keep on
  with it; the record store lists who writes, so this can be known.
- **An older app** that comes back later still finds its old list, as it stood
  then. It would show old marks and could write them: so its changes to that
  file are taken into the records, a mail it knows and we do not is added, and
  a mark only counts if it was changed since the old list was left.
- **Each mail stays a file of its own**, so the list can be made again from the
  mails if all else fails. Lost would be marks, labels, folders and snoozes.
- **Once, on one device:** 300,000 records written, some seconds behind the
  window, begun again where it stopped. Two devices doing it at the same time
  must end in the same records: a record's id is the mail's id.
- **First words** (`mail/words.json`, 138 bytes a mail, 40 MB at 300,000) and
  the search store are written whole or in parts of their own today. The words
  belong in the same record.
- **Going back** to an app without records loses what was marked since.

## Threats

| Threat | Met by | Tested |
| --- | --- | --- |
| A mark, label or folder is lost in the change-over | the old file stays, and is read again for changes | to be built with it |
| Two devices change over at once and mails stand twice | a record's id is the mail's id | to be built with it |
| A box learns more than now | it sees how many changes and their padded size, not one file's growth | records.md |
| A list that cannot be read is taken for an empty one | as now: nothing is written over it | to be built with it |

## Sooner, without a new form

Three things would help the list as it is. None is measured yet:

1. **Merge without copying.** A merge copies all three lists; it could go
   through them in order. The worst moment would be nearer to 600 MB.
2. **Marks saved together.** Marks within a few seconds written once, kept safe
   in a small file until then.
3. **Short words once.** Senders and dates stand many times in memory; the
   same text held once.

## Cost

| | Size of the work |
| --- | --- |
| The three above | small, one PR each, no change to what is stored but the small file in 2 |
| Form 4 in Mail | the largest change to Mail so far: list, search, folders, rules, snooze, import and their tests |
| Storage's catalog | storage's own work, planned in paged-lists.md |
