---
title: See what changed
description: Read a repository's commits, and the changes in each one.
---

A commit is one saved change, with who made it, when and why.

![A commit: the lines it added and removed](commit.png)

## Steps

1. Open a repository, then **Commits**. The newest is at the top.
2. To see another branch, click the button with the branch's name and choose one.
3. Click a commit. You see its message, how many files changed, and the lines added and removed in each. If workflows ran on it, it shows how each went.

Click **Older commits** at the end of the list for more.

A changed 3D part, picture, table or KiCad file shows [before and after](compare.md).

## The files as they were

1. Open the commit.
2. Click **Browse files**. The repository shows as it was then.

## The history of one file

1. Open the file under **Code**.
2. Click **History**.

## How much was done

Open the repository, then **Activity**. It shows the commits of the last year day by day, how many issues and pull requests were opened, and who wrote the commits. **Profile** shows the year of all your own repositories together.

## If something goes wrong

- **No commit matches**: **Search commits** looks only at the commits already in the list, by message, author and id. Click **Older commits** and it looks at those too.
- **More files changed than are shown here.**: the commit is very large. [Clone the repository](clone.md) to see all of it.
- **Binary file, not shown**: the file is not text, and not one that Git can draw.

## Related

- [Read files](browse.md)
- [Make and delete branches](branches.md)
