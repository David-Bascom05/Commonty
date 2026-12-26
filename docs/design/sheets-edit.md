# Excel files changed

A person's own Excel file (.xlsx, .xlsm), open in Files, is changed cell by
cell and saved. `core/sheets` holds the file and changes it; `app/files/src/sheets.rs`
is its door; `app/web/shared/preview/sheets-edit.js` is what a person sees. How
a file is shown is previews.md's.

## What a person sees

- A press or the arrow keys choose a cell. Typing goes into it, or into the line
  above the sheet; Enter and Tab go on, Escape gives up. Several cells are chosen
  with Shift or by dragging, copied, cut, emptied and pasted, also from and to
  other programs.
- What is typed is what Excel makes of it: a number, a share, money, a day in
  the order of the region, TRUE, an error, else words. A day in a cell without a
  format gets the look of one. `'` before anything keeps it as words.
- Undo and Redo, as far back as it was opened, over a save too.
- Nothing is written before Save. Leaving with changes asks first.
- A cell that can't be changed says why: the sheet is protected, it belongs to
  a formula over several cells, a pivot table or the headings of a table.
- A file that can't be changed opens to read as before: signed, with a
  password, damaged, more than 64 MB or two million cells.

## What is saved

- The file is written anew from the one opened. In a sheet only the changed
  cells differ, letter by letter; every other file of the package keeps its very
  bytes: charts, macros, pictures, comments, formats, what we don't know.
- Words typed stand in the cell itself (`inlineStr`); the list of texts all
  sheets share is left alone. A format a cell needs is added at the end of the
  styles.
- A result that depends on a changed cell and was not worked out again is out
  of date. It is shown as "?", counted above the sheet, and left out of the file,
  and the file asks to be worked out when it is opened: Excel and LibreOffice do.
  A wrong number is never left standing.
- What depends on what is read from the formulas, names and tables. A formula
  that can't be read, or that finds its cells as it goes (`INDIRECT`, `OFFSET`),
  counts as depending on everything.
- Before the bytes are handed over they are opened again and every cell of
  every sheet is compared with what the person sees. One that differs, and
  nothing is saved.
- It goes on top of the version that was opened, which stays among the file's
  versions. Where another device has changed the file meanwhile, both are kept.

Files saved so are plain Excel files: app 0.14 and earlier show and sync them
as any other.

## Threats

| threat | what is done | test |
|---|---|---|
| a change damages the file: a cell lost, a formula, a chart, a macro | only the changed cells are put in, all else is copied; read back and compared before it is kept; the version before stays | `a_changed_cell_is_all_that_differs`, `a_formula_many_cells_share_outlives_its_first_cell` (core/sheets), `a_save_is_a_new_version_and_the_one_before_stays` (app/files) |
| other programs can't open it, or read other values in it | the order and names of the format are kept, and LibreOffice opens what the test saved | `libreoffice_reads_what_was_saved` (core/sheets) |
| a number that is no longer true is believed | what depends on a change is found, and is worked out again or left out | `what_a_formula_reaches_is_found_in_every_way_it_can_name_a_cell`, `a_result_out_of_date_is_never_left_in_the_file` |
| a hostile file: endless tags, a package that swells, cells out of order, a formula in formulas without end | the package is read with limits, no outside names, no entities; two million cells; formulas nest 100 deep; safe Rust | `a_damaged_or_hostile_file_is_refused` |
| another cell is changed than the one seen: the file was replaced since it was drawn, or two sheets have one name | the bytes changed must have the sum of the bytes shown; a sheet is named, and two of one name refuse the file | `what_another_device_saved_meanwhile_is_kept_beside_it` (app/files) |
| another device's change is overwritten | saved beside it, both kept and said | the same |
| the window writes somewhere else | it names a file only to open it; a save goes to that one | `a_lock_a_refusal_and_a_file_closed_write_nothing` |
| the file is held after a lock | it is in the sitting's memory, which a lock drops | the same |
| a change held for long stops the app | it is worked on off the window's thread, and outside the sitting's memory | `a_long_column_of_running_totals_is_followed_at_once` |
| a protected or signed sheet is changed in secret | locked cells and signed files refuse | `a_cell_that_can_t_be_changed_says_why_and_nothing_else_is`, `a_damaged_or_hostile_file_is_refused` |
