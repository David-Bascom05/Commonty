---
title: Plan with a Gantt chart
description: Put a project's issues on a time line where one follows another.
---

![A Gantt chart: issues that follow one another](gantt.png)

## Turn it on

1. Press **Gantt** under the team and choose the project beside the title.
2. Press **Turn it on**. This is done once for each project.

## Place issues

1. Press **Set a start** beside an issue. It starts today, or on the next working day.
2. Drag the bar to another start.
3. A new bar is one day long. To make it longer, click it to open the issue, press the value beside **Duration** and type the working days. From then on, you can also drag the bar's right end.

An issue with sub-issues runs from the first of them to the last.

## Make one follow another

1. Press **Add dependency**.
2. Choose the issue that comes later, then the one it starts after.
3. In **Lag in working days**, type how many days to leave between them.
4. Press **Add**.

When the first one moves, the second moves with it, unless its **Schedule** is **Manual**. Weekends and holidays are skipped; set them under **Working days** in the team's settings.

To keep an issue on dates of your own, open it and press the value beside **Schedule**, so it says **Manual**. Then set **Start** and **Finish**.

These dates are apart from the due date, which stays as it was.

## If something goes wrong

- A bar jumps back: it cannot start before the issue it follows is finished. Move that one, or remove **Follows** on the issue.
- "That dependency makes a loop": the two already depend on each other the other way round.

## Related

- [Split an issue up and link issues](break-down.md)
- [See your workload](workload.md)
