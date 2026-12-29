# Box keys

Every current device of an account can look after the account's boxes, and
every current device of an admin can read whose a box is. Only the app
changes: no box and no Worker. It builds on accounts.md
(Ownership) and storage.md (what a removal does to the storage's keys).

## The design

1. **Where.** One file, `.commonty/box-keys`, in the account's own storage,
   sealed as every file there. Files, search and programs never show it.
2. **What.** For each box, the key its owner's requests are signed with and
   when the box was added. For an admin's account also each admin secret still
   needed, with the generation of the storage's keys it was made under. And
   the marks of what is gone (4).
3. **Taking in.** An unlocked device joins its own copy with the file at each
   sync, and with every conflict copy of it. Nothing is dropped because one
   side lacks it. The device keeps its own sealed copy, so an old or missing
   file loses nothing. No sync waits for this, and nothing a person does waits
   for the sync. A file of a later version is left as it is. A conflict copy
   that cannot be read is left where it is and looked at again at the next
   sync: the rest is joined without it.
4. **Gone.** Every adding of a box makes a new key, so a mark names the key it
   takes out, never a time: a retired box, or an admin secret no longer
   needed. Marks join as the rest does, so a device that was offline brings
   neither back. A later adding of the same box has a key no mark names.
   A box the controller does not know as the account's (its claim was refused,
   or it was retired and nobody looked for a month) is said to be that, and a
   person can take it off the list, on every device. Its key is kept, not
   marked: should a claim made with it still arrive, the box is listed again.
   The box added again, by a code, a stick or as a pinned one, gets a new key,
   which no such mark names, so it is on the list on every device.
5. **Two keys for one box.** Both are kept. The controller names one as the
   owner's: a request it refuses for the key is made with the other.
6. **A new device.** Once approved it reads the account's storage, and with
   it this file. With a box's key it pauses, resumes and retires the box. With
   the admin secret it opens the sealed ownership records, which it asks the
   controller for in an order signed by its own device key.
7. **Judging a record.** Each is checked at the position of the names log its
   box was added at. The device that signed it had to speak for the account
   there, not today.
8. **A removed device and the box keys.** A box's key does nothing alone:
   each owner's request also carries a fresh proof signed by a current device
   of the owning account. The controller refuses a removed device, and one
   whose removal waits, except for what stays open to it by accounts.md.
9. **A removed device and the admin secret.** The controller hands sealed
   records only to a current admin's current device. The removal moves the
   storage's keys on a generation, so later versions of the file stay closed
   to the removed device, and a secret made under an earlier one is due to be
   replaced. The next admin device that is on makes a new one, and only once
   the file with it is on a box does it publish the public half. Every record
   is then sealed to that. (An account with no box at all has only the device
   to keep it on.)
10. **Which admin secret counts.** The one the controller holds, not the newer
    by a clock. The controller takes only a key signed for a later time than
    the one it holds, so a new one is signed for the later of now and one
    second after that: a wrong clock holds nothing up. When two devices make
    one at once, the one held is used and both can open.
11. **Earlier admin secrets** only open records, are never published again,
    and are marked gone once no record is sealed to them. An account that is
    no longer an admin's marks all of its own.
12. **An older app** ignores the file and works as before. On an admin's
    device it has a secret of its own, which it can publish over the shared
    one. The app then finds a key at the controller that the file does not
    have. It says so, seals nothing to that key, and publishes the shared one
    again when the person asks. Once updated, that device's own secret joins
    the file.

## Limits

- A key held only by a device that is already lost cannot be brought back.
- A removed device cannot be made to forget what it opened before.
- A stick's claim ticket stays with the device that made it: the controller
  lets only that device complete the claim. A box from a stick whose device is
  lost first is installed again with a new ticket.
- A box that joined before boxes got their own copy of whose they are gets it
  only from the device that added it, which alone can sign that record again.

## Threats, each with its test

| Threat | What stops it | Test |
| --- | --- | --- |
| A removed device uses a box's key | The proof by a current device (8) | Refused at every owner's request |
| A removed device opens records sealed later | The new secret (9) | Its secret opens none of them, and it gets none |
| An old, empty or damaged file takes boxes away | Joined, never replaced (3) | Each of the three |
| One conflict copy that never reads stops the sharing | Left, the rest joined (3) | One of three does not read |
| Taking a box off the list loses a box that is the account's | The controller is asked first, and the key is kept (4) | Refused for one it has; a late claim lists it again |
| Two devices write at once | Conflict copies are joined (3), the key held counts (10) | Both write; every box and both secrets are there |
| A device that was offline brings back what went | Marks that join (4) | A retired box and a deleted secret stay gone; the box added again is there |
| Two keys for one box | The controller names one (5) | The other is refused, the request goes through |
| A secret is published and then lost | On a box first (9) | Not published while the file is only on the device |
| A clock that is wrong | Signed later than the one held (10) | A key held from the future is replaced |
| An older app publishes its own secret | Noticed (12) | Said, and no record sealed to it |
| Another account's file is put in place | Sealed to its account, which it names too (1) | Nothing taken in |
| The only admin loses a device | The secret is in the storage (6) | A new device reads whose every box is |
