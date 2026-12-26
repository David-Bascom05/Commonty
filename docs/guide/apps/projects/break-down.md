---
title: Split an issue up and link issues
description: Make sub-issues, and note which issue blocks or repeats another.
---

## Make sub-issues

1. Open the big issue and press **Add sub-issue**.
2. Type a title and press **Create**.

The big issue lists its sub-issues, and in a list it shows how many of them are closed, such as 2/5. Finishing them all does not finish the big one: set its status yourself.

To put an issue you already have under another, open it, press **Add relation** and choose **Sub-issue of**, then the big issue. `Shift P` does the same. **No parent** in that list takes it out again.

## Link two issues

1. Open an issue and press **Add relation**.
2. Choose how it relates: **Blocks**, **Blocked by**, **Related to**, **Duplicates** or **Follows**.
3. Choose the other issue. The list has the team's open issues.

The other issue shows the same link from its side. To take a link away, press the cross beside it.

- An issue that waits for an open one has a mark in lists and on boards. To see only those, press **Filter**, then **Issue**, then **Blocked**.
- **Follows** sets the order of work on a [Gantt chart](gantt.md).

## If something goes wrong

- **No other open issue in this team**: there is nothing to link to. Issues of another team, finished ones and those in Triage are not offered.
- "That dependency makes a loop": the other issue already follows this one, directly or through others.

## Related

- [Plan with a Gantt chart](gantt.md)
- [Find and filter issues](find.md)
