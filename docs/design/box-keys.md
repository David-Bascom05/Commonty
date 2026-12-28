# Box keys

Every current device of an account can look after the account's boxes, and
every current device of an admin can read whose a box is. **Nothing here is
built.** Only the app changes: no box and no Worker. It builds on accounts.md
(Ownership) and storage.md (what a removal does to the storage's keys).

## The design

1. **Where.** One file, `.commonty/box-keys`, in the account's own storage,
   sealed as every file there. Files, search and programs never show it.
2. **What.** For each box, the key its owner's requests are signed with and
   when the box was added. For an admin's account also the admin secret in
   use, the earlier ones still needed, and which devices could read each.
3. **Taking in.** An unlocked device joins its own copy with the file at each
   sync, box by box. Nothing is dropped because one side lacks it. The device
   keeps its own sealed copy, so an old or missing file loses nothing. No
   sync waits for this, and nothing a person does waits for the sync.
4. **A new device.** Once approved it reads the account's storage, and with
   it this file. With a box's key it pauses, resumes and retires the box. With
   the admin secret it opens the sealed ownership records, which it asks the
   controller for in an order signed by its own device key.
5. **Judging a record.** Each is checked at the position of the names log its
   box was added at. The device that signed it had to speak for the account
   there, not today.
6. **A removed device and the box keys.** A box's key does nothing alone:
   each owner's request also carries a fresh proof signed by a current device
   of the owning account. The controller refuses a removed device, and one
   whose removal waits, except for what stays open to it by accounts.md.
7. **A removed device and the admin secret.** The controller hands sealed
   records only to a current admin's current device, and the removal gives
   the storage a new key, so later versions of the file stay closed to the
   removed one. The next admin device that is on makes a new secret, keeps it
   in the file, then publishes its public half and seals every record to it.
8. **Earlier admin secrets.** They only open records, are never published
   again, and go once no record needs them. When two devices make one at the
   same time, the newer is used and both can open. An account that is no
   longer an admin's deletes them.
9. **Limits.** A key held only by a device that is already lost cannot be
   brought back. A removed device cannot be made to forget what it opened
   before.
10. **Older apps** ignore the file and work as before.

## Threats, each with its test

| Threat | What stops it | Test |
| --- | --- | --- |
| A removed device uses a box's key | The proof by a current device (6) | Refused at every owner's request |
| A removed device opens records sealed later | The new secret (7) | Its secret opens none of them, and it gets none |
| An old or damaged file takes boxes away | Joined, never replaced (3) | An old, an empty and a damaged file |
| Two devices write at once | Joined by box, the newer secret used (3, 8) | Both write; all boxes and both secrets are there |
| A secret is published and then lost | It is in the file before it is published (7) | Stopped between the two steps |
| Another account's file is put in place | Each file is sealed to its account (1) | Not read, and nothing taken in |
| The only admin loses a device | The secret is in the storage (4) | A new device reads whose every box is |
