---
title: See models, pictures and tables
description: Open 3D parts, pictures, tables and circuit boards from a repository, without another program.
---

In your own repositories, some files open as what they are, not as text:

- 3D parts: `.stl`, `.3mf` and `.obj`, and robots in `.urdf`
- 3D parts, on Linux only: STEP (`.step`, `.stp`), IGES (`.iges`, `.igs`) and Parasolid (`.x_t`, `.x_b`)
- Pictures: `.png`, `.jpg`, `.gif`, `.webp`, `.avif`, `.bmp`, `.ico` and `.svg`
- Tables: `.csv` and `.tsv`
- [KiCad schematics, boards, symbols and footprints](kicad.md)
- What a board is made from: Gerber layers, such as `.gbr` and `.gtl`, and drill files, such as `.drl`
- Drawings: `.dxf`, and `.dwg` on Linux
- ForgeCAD files: `.fg`

![A 3D part open in a repository](part.png)

## Open one

1. Open your repository and click the file under **Code**.
2. To read its text instead, click **Text** over it, where the file has text.

## Turn a 3D part

- Drag to turn it. Hold Shift and drag to move it. On a phone, use one finger to turn and two to move.
- Use the mouse wheel, or two fingers, to come closer.
- Click a side of the cube in the corner, or choose one under **View**, to look from there.
- **Edges**, the cube button, shows or hides the lines. **Fit**, or a double-click, shows the whole part again.

The size is over the picture. An STL file does not say its unit, so it is taken as millimetres. An OBJ file does not either, and its size is shown without one.

A STEP file made of several parts has a list of them beside it. Click a part to hide it, and again to show it. The arrow before a name shows what that part is made of. **Parts**, the button with three lines, shows or hides the list.

## Look at a picture

Drag to move it. **Closer** and **Farther**, the plus and minus, or the mouse wheel change its size. **Fit** shows all of it.

## Look at a drawing

Drag to move it, and come closer as in a picture. In a `.dxf`, `.dwg` or drill file, the list beside it has its layers or its drill sizes. Click one to hide it, and again to show it.

## Read a table

The first row gives the columns their names. Scroll to see the rest.

## Read a ForgeCAD file

On Linux, a file that makes a 3D part shows that part, and **Code** shows its text. Elsewhere a line says that the part cannot be drawn, with the code under it. Other ForgeCAD files show their code at once.

The code is in colour, with its parameters beside it. Click a parameter to go to its line, and a file it names to open that file.

## If something goes wrong

A line says why, and the text is shown under it if there is any. If there is none, click **Download**.

- **This file is too large to be shown here.**: it is over 64 MB.
- **This device can't draw 3D here.**: open the file in another program.
- "This kind of file can't be drawn on this computer yet.": it is one of those that are only drawn on Linux.
- The file shows as text only: this is so in other members' repositories.

## Related

- [See what changed in a model or picture](compare.md)
- [Read files](browse.md)
