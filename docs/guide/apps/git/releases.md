---
title: Publish a release
description: Offer a finished version of your project, with notes and files.
---

A release is a version you give a name, notes and files. It belongs to a tag, a name for one commit.

## Steps

1. In your clone, make a tag and push it:

```
git tag v1.0.0
git push origin v1.0.0
```

2. If the release has files, [add them](#add-files) now.
3. In the app, open the repository, then **Releases**, and click **New release**.
4. Choose the **Tag**.
5. Type a **Name** and **Notes**. You can use Markdown.
6. Tick **Pre-release** if it is not final.
7. Click **Publish release**.

To change its name or notes, publish again with the same tag. Its files stay.

## Add files

The app has no button for this. In a terminal with [the setup for pushing](first-push.md#once-on-each-computer), name all the files at once:

```
commonty git release <repo> v1.0.0 app.zip manual.pdf
```

This makes the release if there is none, and anyone who can read the repository sees it. If there is one, the command replaces its files, name and notes. Write the name and notes in the app after it.

## Download or delete

- Click a file's name to save it to your Downloads folder.
- The bin deletes the release and its files. The tag stays.

## If something goes wrong

- **Push a tag first**: the repository has no tags yet. If you have just pushed one, open **Releases** again.

## Related

- [Look after packages](packages.md)
