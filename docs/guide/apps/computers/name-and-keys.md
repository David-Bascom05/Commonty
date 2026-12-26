---
title: Change the name or who can sign in
description: Give a computer another name, and choose which devices can open it.
---

Open the computer and click **Settings**.

If a button named here is not there, the box the computer runs on needs an update first.

## Change its name

1. Under **General**, click **Rename** beside the name.
2. Type the new name and click **Save**. Use lowercase letters, digits and dashes.

A running computer restarts, so save your work in it first. For a moment it says **Renaming**. After that you reach it by its new name, and the old one is free again.

## Let another device in

A computer lets in the device it was made on. To open it from another one:

1. On that other device, open the computer's **Settings** and click **Access**.
2. Click **Let this device in**.

To let in a program or a device without Commonty, click **Add a key**, give it a name and paste its public key: the one line of a file like `id_ed25519.pub`. Never paste a private key.

## Take a device out

Under **Access**, click **Remove** beside its key, and once more to confirm. Someone who is signed in at that moment stays signed in until they leave. The last key cannot be removed.

If the computer is stopped, a change to its keys counts from its next start.

## If something goes wrong

- The computer has its old name again: its box could not start it by the new one. The line under the name says why.
- A key stays at **On its way**: the computer is still starting. If it does not go, restart the computer.

## Related

- [Connect to a computer](connect.md)
