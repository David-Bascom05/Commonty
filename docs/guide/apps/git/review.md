---
title: Review a pull request
description: Read a proposed change and say what you think of it.
---

You can review any open pull request that is not your own, in your repositories and in other members' public ones.

## Read the change

1. Open the repository, then **Pull requests**, and click one.
2. Click **Files**. It shows everything the pull request changes. Click a file in the list to see it alone.
3. For the commits on the branch, click the branch's name under the title, then **Commits**.

## Comment on a line

1. In **Files**, click the number of the line.
2. Write your comment and click **Comment**.

**Reply** answers a comment. **Resolve** folds the conversation away: the owner, the person who opened the pull request and the one who began the conversation can do it.

## Send a review

1. Click **Conversation**. At its end, write in **What you think (Markdown)**.
2. Choose **Approve**, **Request changes** or **Comment**.
3. Click **Send review**.

Your review shows as **Approved**, **Changes requested** or **Commented**. It is about the revision you looked at. After a new push it can show as **Outdated**: look again and send another.

## If something goes wrong

- There is no review form: the pull request is your own, or it is closed or merged.
- A file has no line numbers: it is shown as a picture or a table. Click **Text** over it, or **Code** for a ForgeCAD file.
- The line numbers cannot be clicked: the pull request is merged, or its conversation is locked.
- **Owner not verified**: the app could not check who owns the repository, so nothing can be written there.

## Related

- [Merge a pull request](merge.md)
- [See what changed](history.md)
