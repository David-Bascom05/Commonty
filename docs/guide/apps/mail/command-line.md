---
title: Use mail from the command line
description: List, read and send mail with the commonty command on a computer.
---

This is for Windows, macOS and Linux, not phones. In **Settings**, turn the command on as for [Files](../files/command-line.md#turn-the-command-on), but under **Services** switch on **Mail**. Commonty must be open and unlocked.

## List your mail

```
commonty mail list
commonty mail list --unread --limit 10
commonty mail list --search invoice
```

Each line has a `*` if the message is unread, then its id, the time, the sender and the subject. You can also use `--sent`, `--spam` and `--label <label>`.

A [conversation](conversations.md) is one line, with its newest message. `--search` lists each message it finds, in the inbox, the archive and the sent mail.

## Read a message

```
commonty mail read <id>
```

Copy the id from the list. The message is marked as read. Attached files are named, not saved.

## Send to a member

```
echo "See you at six" | commonty mail send --to sam --subject "Tonight"
```

The app asks you before it sends, unless you allowed the program everything.

## If something goes wrong

- The command does not run: Commonty must be open and unlocked, with both switches on. Open a new terminal after turning it on.
- "that alias reaches", then a username: check the name, then send again with `--confirm` and that username.
- It says "not a member": check the username.

## Related

- [Write to a member](write.md)
- [Files from the command line](../files/command-line.md)
