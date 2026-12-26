---
title: Import and export
description: Bring passwords from a browser or another password manager, and save a copy as a file.
---

## Bring passwords in

First save them as a file in your old browser or password manager. It calls this export.

1. Open **Passwords** from Home, and unlock it.
2. Open the menu at the top right, then **Passwords settings**. Beside **Import and export**, click **Open**.
3. Choose the file. If it has a password of its own, type that below it.
4. To keep them together, type the name of a folder.
5. Click **Show what would be added**, and check the count.
6. Click the button with that count.

Nothing is saved before the last step. Items you have already are left out, those in Trash too. The same login with another password is added as a second item. Then delete the file: anyone who opens it can read your passwords.

It reads these files, up to 50 MB:

- CSV from Chrome and other browsers, Firefox, Safari, 1Password, KeePassXC, LastPass, Dashlane and Bitwarden
- Bitwarden's JSON and zip, 1Password's 1PUX, and KeePass's KDBX without a key file
- Proton Pass's JSON, exported without encryption

## Save a copy

1. On the same page, type a password of 8 characters or more, if you want the file protected.
2. Click **Export as JSON**, and choose where to save it.

It has no attached files. For those, click **Export with attachments (zip)**. The zip is never protected, whatever you typed. Without protection, anyone who opens the file can read your passwords.

What is in the Trash is left out, and so are versions marked **Conflict**.

## If something goes wrong

- **No column looked like a password. Say which is which:** choose the column for each, then click **Show what would be added** again.
- **Passwords is closed**: click **Unlock**, then come back.
- "this export is encrypted for an account's key": export from Bitwarden again, with a password or unprotected.
- "the attachments are over 200 MB together": [save the large ones by hand](attachments.md#get-a-file-out), and use **Export as JSON**.

## Related

- [Add a login](add-a-login.md)
