---
title: Look at a KiCad board or schematic
description: Open KiCad files from a repository, show and hide layers, and go from sheet to sheet.
---

You see KiCad files in your own repositories without KiCad: `.kicad_pcb`, `.kicad_sch`, `.kicad_sym` and `.kicad_mod`. You can look at them here, not change them.

![A KiCad board with its layers](board.png)

## Steps

1. Open your repository and click the file under **Code**.
2. Drag to move the drawing. Use the mouse wheel or two fingers to come closer, and **Fit** to see all of it.

The button with three lines shows or hides the list beside the drawing. On a phone the list is under the drawing, and closed at first. What is in the list depends on the file:

- **Board** and **Footprint**: its layers. Click one to hide it, and again to show it.
- **Schematic**: the sheets under this one. Click one to open it, in the list or in the drawing.
- **Symbols**: the symbols of the library. Click one to go to it.

## If something goes wrong

- The size is followed by a number of items not shown: the file holds things this viewer does not know. Open it in KiCad to see them.
- A sheet in the list cannot be clicked: its file is not inside the repository.
- **This is not the KiCad file its name says.**: check that the file has the right ending.

## Related

- [See what changed in a model or picture](compare.md)
- [See models, pictures and tables](previews.md)
