---
title: Add columns to a table
description: Numbers, dates, choices and checkboxes, links to another table, and values worked out for you.
---

## Add a column

1. Open the table and click **Column**, at the end of the top row.
2. Type its **Name**.
3. Choose its kind, and fill in what that kind asks for.
4. Click **Add column**.

The Name column stays first. A new column can land anywhere behind it.

## The kinds

- **Text**, **Number**, **Date** and **Checkbox** hold what they say.
- **Select** gives you a list to choose from. Type the choices in **Options, comma separated**. They are set once, so think of them all.
- **Relation** points at rows of a table. Choose which table. In a cell, select one row or more; hold Ctrl for more than one, or Command on a Mac.
- **Rollup** counts or lists what a relation points at, so add the relation first. Leave the field below at `name`, then choose `count` for how many, or `list` for their names.
- **Formula** works a value out for each row. `prop("name")` stands for the row's name, so `length(prop("name"))` gives its length.

## Remove a column

1. Click the cross beside the column's name. It goes at once, with what is in it.
2. To get it back, click **Deleted** under the table, then **Put back**.

The Name column cannot be removed.

## If something goes wrong

- "a column's name is 1 to 80 characters": type a name.
- "a rollup reads one of this database's relations": add a **Relation** column first.
- A message begins "formula": something in it is mistyped, often a bracket or a quotation mark.

## Related

- [Make a table](databases.md)
- [See a table as a board, calendar or timeline](views.md)
