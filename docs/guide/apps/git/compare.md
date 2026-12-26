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
   - **Overlay**: both in one. In a 3D part or a drawing, what is new is green, under **Added**, and what went is red, under **Removed**. In a picture, a slider fades from one to the other.
   - **Swipe**, for pictures: drag the line between before and after.
   - **Text**: the lines that changed, if the file has text. For a ForgeCAD file it is called **Code**.

Click the file's name to bring it to the top of the window.

## In a table

**Changes** shows only the rows that changed, each changed cell with its old value struck through. **All rows** shows the rest too.

## When nothing seems to change

A line over the picture or the table can say so. For a drawing it is under **Overlay**.

- **No difference in shape found**: the file is different, but no difference was found in the part it describes.
- "No difference above", then a length: the two parts are the same to within that length.
- **The shapes differ by too little to show**: there is a difference, too small to draw.
- **Colours changed**, **Names changed** or **Number of parts changed**: this is what is different in the 3D file. It can stand before one of the lines above.
- **The same file**: nothing in the 3D file changed, such as when it only got another name.
- **Nothing drawn has changed**: the file is different, but the drawing is not. A STEP file can say this too.
- **The same cells**: the same, for a table.

A new file shows as **After** alone, and a deleted one as **Before**. A ForgeCAD file that makes a 3D part is compared as one on Linux. Else it shows its changed lines, as code does.

## Related

- [See what changed](history.md)
- [See models, pictures and tables](previews.md)
