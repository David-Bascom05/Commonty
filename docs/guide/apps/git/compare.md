---
title: See what changed in a model or picture
description: Compare a 3D part, picture, table or board before and after a commit.
---

In a commit or pull request of your own repository, these files show their change as a picture instead of lines of text.

![A 3D part before and after a commit](part-changed.png)

## Steps

1. Open your repository, then **Commits**, and click the commit. For a pull request, open it and click **Files**.
2. Go to the file.
3. Choose how to compare, over the picture:
   - **Side by side**: before on the left, after on the right. Both move together.
   - **Overlay**: both in one. In a 3D part or a KiCad drawing, what is new is green, under **Added**, and what went is red, under **Removed**. In a picture, a slider fades from one to the other.
   - **Swipe**, for pictures: drag the line between before and after.
   - **Text**: the lines that changed, if the file has text.

## In a table

**Changes** shows only the rows that changed, each changed cell with its old value struck through. **All rows** shows the rest too.

## When nothing seems to change

Under **Overlay**, or above a table, a line can say so:

- **The same shape**: the file is different, but the part it describes is not.
- **Nothing drawn has changed**: the same, for a KiCad drawing.
- **The same cells**: the same, for a table.

A new file shows as **After** alone, and a deleted one as **Before**. A ForgeCAD file shows its changed lines, as code does.

## Related

- [See what changed](history.md)
- [See models, pictures and tables](previews.md)
