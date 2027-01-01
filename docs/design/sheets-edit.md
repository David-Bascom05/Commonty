# Excel files changed

A person's own Excel file (.xlsx, .xlsm), open in Files, is changed cell by
cell and saved. `core/sheets` holds the file and changes it; `app/files/src/sheets.rs`
is its door; `app/web/shared/preview/sheets-edit.js` is what a person sees. How
a file is shown is previews.md's.

## What a person sees

- A press or the arrow keys choose a cell. Typing goes into it, or into the line
  above the sheet; Enter and Tab go on, Escape gives up. Several cells are chosen
  with Shift or by dragging, copied, cut, emptied and pasted, also from and to
  other programs. Within the file a copy keeps looks, every digit, and formulas,
  which mean the cells as far from them as before; Ctrl+D and Ctrl+R put the
  first row or column chosen into the others.
- What is cut and put elsewhere takes the formulas that mean it along, on every
  sheet, as in Excel: an area that was cut whole goes with it; one that lost its
  first or last rows or columns reaches to where they are now, unless they went
  past its other end or out of line (`core/sheets/src/follow.rs`). A formula that
  meant the cells written over goes on meaning that place, where Excel puts
  `#REF!`. Cells that have a name in the file, or that a formula over several
  cells uses, can't be moved so, which is said. Charts and rules for looks keep
  the place they had.
- A formula is typed after `=`, in English, with commas. It stands in the look
  of what it adds up. One that is refused says why and stays in its cell to be put
  right: it can't be read, it has a name, a sheet or a function not known here, it
  needs its own result. A function not known here that the file already uses may
  be typed with as many arguments as there; it shows "?".
- While a formula is typed, cells pressed, dragged over or gone to with the
  arrows go into it wherever cells can stand, whole rows and columns by their
  heads; pressed again, others take their place. F4 fixes them (`$A$1`, `A$1`,
  `$A1`). Brackets left open at the end are closed. Cells of another sheet are
  typed by name: going to it ends the typing.
- What is typed is what Excel makes of it: a number, a share, money, a day in
  the order of the region, TRUE, an error, else words. A day in a cell without a
  format gets the look of one. `'` before anything keeps it as words.
- The cells chosen are made bold, italic or underlined, get a size and a color for
  their words, a color behind them, borders, a side they stand to, and a format for their numbers, with
  a digit more or fewer after the point (Ctrl+B, Ctrl+I, Ctrl+U). What the first of
  them has is down. A look changes no value and works nothing out. Money is
  dollars, euros or pounds by name: Excel's own formats for money take the sign of
  the computer they are opened on.
- Whole rows and columns are put in beside those chosen, or taken out: from
  **Rows and columns** over the sheet, or a right click. A press on a row's number
  or a column's letter chooses it whole. New rows look like the one above them,
  new columns like the one to their left, as in Excel. What stood in what is taken
  out is gone from the sheet; Undo brings it back.
- Rows are sorted by the column of the cell chosen, from **Sort** over the sheet:
  all rows around it up to an empty row and column, or the table it is in,
  without their headings. Where several rows are chosen, those.
- Rows are filtered by what a column reads, from **Filter** over the sheet: a list
  of its values to tick. Which columns are filtered stands by the file's size.
- How wide columns are and how high rows, and which are hidden, from **Width and
  height** or by pulling a side among the letters or numbers; pressed twice, a side
  goes to what fits.
- Cells are drawn on over those beside them by the corner of what is chosen, or by
  pressing it twice down as far as the column beside goes. Ctrl+D and Ctrl+R repeat.
- Words are found on one sheet, or among the cells chosen, and others put in their
  place, one by one or all at once: **Find and replace** or Ctrl+F.
- Undo and Redo, as far back as it was opened, over a save too.
- The file is written by Save alone. Leaving it with changes asks first; a lock,
  Close and Quit don't, since what is not saved comes back (below).
- A cell that can't be changed says why: the sheet is protected, it belongs to
  a formula over several cells, a pivot table or the headings of a table.
- A file that can't be changed opens to read as before: signed, with a
  password, damaged, more than 64 MB or two million cells.

## Not saved yet

What is done and not saved is on this device's disk, sealed, before the change is
answered, and a cell half typed after 0.4 s or when the app ends (`app/files/src/kept.rs`,
over core's `saves(app).keep_here`, layers.md). When the file is opened next it is
there again, not saved, and Undo goes back over it.

- Kept are the steps, as the window asked them, not the file: a file may be
  64 MB, and is changed with every key. They are done again on the version they
  were made on, so each comes to what it came to. What is in a line that is kept
  stays readable by every later version: a new field has a default
  (`what_the_first_version_kept_is_still_read`).
- They stay on this device and are not sent as Pages' and Projects' texts are: a
  file with changes nobody saved on two devices would be two files at once, and
  Excel keeps them on the one computer too.
- If the file was changed elsewhere meanwhile, Save keeps both versions. If the version they
  were made on is gone for good, those since the last save are done on the
  file as it is, which is said; the old ones go once the file is open and the new
  ones are on the disk. If it is only out of reach (offline), they stay as they are
  and it is said that they wait; what is done meanwhile is kept beside them, and
  they are back at a later opening.
- Opening a file writes nothing of them again unless something of them changed, so
  that the app may end at any moment of it.
- Save, Discard and Undo back to what is saved let go of them; a file closed does not.
- One that is damaged is put beside itself, not deleted, and it is said. Damaged is
  only what no key opens or names something else (`set_aside_damaged_here`): a lock
  while the file opens, a disk that does not answer and what a newer version kept
  are not. Then the file does not open for changes, and all stays as it is.
- They are kept by the name and version the file was opened as, and found by
  following it from there: a file renamed since brings them along, and another
  file under its old name does not get them.
- A disk that is full takes no change back: it is said that it can't be kept,
  and the end of the app is asked about again.

## Results

- What a change reaches is worked out again at once, each result after those it
  needs (`core/sheets/src/work.rs`); `TODAY`, `NOW` and `RAND` with every change.
  About 180 functions are known (`functions.rs`).
- A formula of the file is first tried on the cells as the file has them. Only
  if it comes to the result that is in the file is it worked out from then on; if
  not, something about it is not known here, and it is out of date once a change
  reaches it.
- What may come out otherwise than in Excel is not worked out, but out of date:
  a function not known, words that may be a day in some region, the order of words
  with accents, lookups in lists that are out of order, circles, more than 60
  million cells looked at for one change.
- A formula with a function not known here goes on showing what was last saved,
  in gray and counted above the sheet; what is worked out of it shows "?". The 0 of
  a program that works nothing out is no such result.
- Undo puts back the results that were there; it works nothing out.

## Rows and columns

`core/sheets/src/shift.rs` writes every file of the package that says where a
cell is, and opens the result as the workbook gone on with. The one before is
held whole: undo goes back to it (of those held, the oldest go once they come to
more than four million cells).

- What moves along: cells, formulas on every sheet, names that say a fixed
  place, joined cells, rules for looks and for what may be typed, links, filters,
  page breaks, widths, small charts in cells, notes, tables, pivot tables and what
  they are made from, pictures, and the cells a chart draws.
- An area grows with what is put in between its first and last, and shrinks with
  what is taken out. Of a formula that meant only cells taken out `#REF!` is left.
  A rule whose first cell goes is said anew from the first that is left. A rule
  for looks right above new rows, or left of new columns, is for them too.
- Refused, with the reason: a protected sheet; columns within a table, its
  headings, totals or last row; part of a pivot table or of a formula over several
  cells; columns under a filter that is on; cells that would go off the sheet's
  end; more than 10,000 put in at once. Also a formula over several sheets
  (`Jan:Dec!A1`), buttons and other files within the sheet, and anything that
  names cells in a way not known here: it is never left to mean another cell.
- Results that gained or lost cells, or that say where they are, are worked out
  again; the others stay. What was not trusted before is not after.
- Read again, every cell must be the one it was, at its new place; else nothing
  is changed. The page is given the file and reads it anew, and takes nothing
  typed until it has: it could go into another cell.
- As they were: what stands still on the screen, and names that say a cell from
  where they are used.

## Merged cells, frozen rows

`core/sheets/src/merge.rs` writes both into the sheet's own file; undo goes back to
the workbook before.

- **Merge** offers what Excel does: into one with what is in it in the middle, into
  one, each row by itself, and apart again. The first cell is kept; where it is
  empty, the first that isn't goes there, and formulas go on meaning it. The others
  are emptied. Excel asks before that; here it is done, how many is said, and undo
  brings them back.
- Refused, with the reason: a part of cells that are one, cells of a table or a
  pivot table, or under a formula over several cells, a protected sheet, and more than
  10,000 rows each by itself.
- **Freeze** in the menu **Rows and columns** makes the first row, the first column,
  or all above and left of the cell chosen stand still, in place of what did. It
  counts from the first row, whichever Excel showed first. A window in which they
  would take most of the room lets them scroll, and says so.

## Sheets

`core/sheets/src/tabs.rs` puts an empty sheet in, names one anew, moves one or
takes one out, in the package as rows are; undo goes back to the workbook before.

- A name is what Excel takes: 1 to 31 letters, none of `: \ / ? * [ ]`, no
  apostrophe at its ends, not "History", and not that of another sheet, hidden
  ones too.
- Named anew: formulas on every sheet, names, charts, rules, small charts in
  cells, links and what pivot tables are made from say the new name. A name within
  a text, as in `INDIRECT("Budget!A1")`, stays, as in Excel, and is worked out again.
- Taken out: what meant the sheet says `#REF!`. What only that sheet used leaves
  the file, its words too: they are not to be found in it by whoever gets it.
- Refused, with the reason: a file whose sheets are locked; the last sheet that
  is shown; taking out one with a pivot table or a filter of one, with a table
  that others use, or from a file with views of its own; and where a formula
  spans several sheets (`Jan:Dec!A1`), all but putting one in.
- The page is given the file, as with rows. It knows a sheet by its name, so each
  one is still where it was scrolled to.

## Charts

`core/sheets/src/charts.rs` makes one of the cells chosen, puts one elsewhere or
takes it out, in the package as sheets are; undo goes back to the workbook before.
The page draws it from the file (previews.md).

- **Chart** offers columns, bars, lines, areas one on the other, a pie, a ring and
  dots. What is drawn is told from the cells, as Excel does: what there is more of,
  rows or columns, goes along the axis; a first row of words names the series, a
  first column of words or days stands along it, one of numbers does so for dots.
  One cell stands for all those around it; empty ones at the sides are left out, and
  so is a series without a number, and one of days beside others: 46,000 days would
  flatten what stands beside them. A pie takes the first.
- Unlike Excel, a first column of years one after the other (1900 to 2100) stands
  along the axis, and isn't drawn as numbers.
- It stands beside all cells that are filled, so it hides none; in the middle of the
  window where that is far off; and below a chart that is there. One series gives it its title, several a legend.
- A press chooses a chart. It is dragged, or pulled by its sides; the arrows move it
  by 10 px, with Shift they size it, and are written once they rest. Delete takes it
  out, Escape gives up a pull, then lets go. A finger scrolls over a chart until a tap
  has chosen it.
- A chart goes by its name in the drawing. One in a group, or beside another in one
  place, is refused, as is every one of a protected sheet. 20,000 cells to a series
  and 255 series are the most.
- Taken out, its files go too, unless something else in the workbook uses them.
- With one chosen, the menu ticks its kind and offers the others, and its title
  (`recast.rs`). A title is written in the look and place of the one before; one that
  was a cell's or the series' name becomes plain words; none takes it off.
- Another kind is written anew from the same series: their cells, names, labels and
  colors stay, and the axes where both kinds have them, with their titles, bounds and
  formats. What only the kind before had goes, undo brings it back: depth, single
  points in a color of their own, trend lines, where exactly a label stands. A chart
  that draws several kinds, or has two scales, is refused, as is a kind not offered.
- A chart's cells and colors can't be changed yet.

## Notes

`core/sheets/src/note.rs` writes one, changes it or takes it off; the page reads them
with the sheet (`read/xlsx.js`) and shows them (`sheets-notes.js`).

- A corner marks the cell. What the note says stands beside the cell, under it where
  there is no room: while the pointer is over it, or while the cell is chosen, as a
  finger and the keys have nothing to hover with. A sheet that is only read shows them
  too, on a tap. Escape hides it; typing and scrolling out of sight do as well.
- Excel shows a note only where a box is drawn for it, in an older kind of drawing
  (VML), so that is written too: beside the cell, as high as the words need. A box
  that is there is made higher where it must be, and nothing else of it changes.
- A changed note keeps whose it was and the letters of its last words: the first are
  often the writer's name in bold. A new one has no name, as nobody is asked for theirs.
- With the last note of a sheet its two files go too, unless something else uses them.
- A conversation of newer Excels (threaded comments) is shown with who said what, and
  can't be changed here. So are notes of a protected sheet refused, and new ones
  beside buttons whose words Excel wrote in a way that isn't XML.
- 32,767 characters are the most, as in Excel. Of a sheet, 10,000 notes and 4 million
  characters are shown; more is said. A copied cell leaves its note behind. Notes in
  an .ods are named as left out.

## Filling

`core/sheets/src/series.rs` goes on from the cells chosen, one way at a time.

- In each row or column, cells of one kind next to each other are a beginning:
  numbers go on along the straight line nearest to them, days by days, or by
  months where each is the same day of its month (or its last), times by hours,
  names of days and months and quarters round again, words with a number at
  their end or in front by that number. All else is put in again and again.
- One number alone is repeated, one day or time counts; with Ctrl the other way.
- Formulas mean the cells as far from them as before, looks go along.
- Rows that a filter hides are passed over, by Ctrl+D and Delete too: what can't be
  seen is not written on. A row hidden by hand is a row like any other, as in Excel.
- Names of days and months are English alone. Excel also knows those of the
  computer's language, and lists a person made.

## Finding and replacing

`core/sheets/src/find.rs` looks at what cells hold, as it is typed; the page's
worker looks at what they show, since `$1,250.00` holds `1250`. Both are found.

- Replaced is only what is held, and what comes of it is typed anew, as in Excel:
  `Item 12` without `Item ` is the number 12. Words that would read as a number
  and are words now stay so.
- All of it is one step for Undo. One formula that can't be read then refuses all.
- What is hidden is neither found nor changed. Cells that can't be changed are
  left out and counted.
- 255 characters are looked for at most, 100,000 cells found at once. `*` and `?`
  stand for themselves; in Excel they stand for any characters.

## Sorting

`core/sheets/src/sort.rs` puts rows in order as Excel does. It is one step, taken
back by one Undo.

- Rows stay whole: one column chosen sorts the rows as wide as what is around it.
  The first row is taken for headings if it is words alone, with something else, or
  another look, under them; a table says itself whether it has any.
- The order: numbers, words, FALSE, TRUE, errors; the other way round for the
  last first. Empty cells are last either way, and rows that are alike stay in
  the order they were in. Of words capitals and accents count for nothing, and a
  hyphen or an apostrophe only where all else is the same.
- A formula goes with its row and means the cells as far from it as before; `$`
  stays. One that names a sheet, its own too, goes on meaning the very cell it
  named: Excel leaves these as they are, LibreOffice moves those of its own sheet.
- A formula elsewhere that means cells among the rows goes on meaning that place,
  and so what is there now. It is worked out again.
- Looks, links and notes go with their cells. The height of a row, rules for
  looks and for what may be typed, pictures and charts stay where they are.
- Hidden rows stay where they are, as in Excel. A total right under the rows is
  one of them, as there: the guide says to choose the rows above it.
- Refused, with the reason: joined cells among the rows (Excel takes them if all
  are of one size), a protected sheet, part of a pivot table or of a formula over
  several cells, a link over several cells, rows that reach past a table, a column
  with a result not worked out here, a formula that would mean cells past the
  sheet's edge, more than a million cells.

## Filtering

A filter is Excel's own: what is wanted of a column stands in the file
(`<filters>`), and the rows it hides are hidden there. Excel opens it as it was
left. `core/sheets/src/filter.rs` writes it, by the way rows and columns go.

- It is over the table a cell is in, what is filtered already, or the rows
  around, whose first is taken for headings. One sheet has one filter beside those
  of its tables, as in Excel: another is refused while the first is on.
- Excel filters by what a cell reads as, in its format, and days by the day.
  Only the page knows that, so it finds the values and which rows are hidden
  (`app/web/shared/preview/read/filter.js`); the app takes rows of the area alone.
- Columns filtered together narrow each other. The list of one has the values
  the others let through.
- One of a kind not known here (the ten largest, a color, "contains") stays and
  is on; the only thing it can be here is taken off.
- `SUBTOTAL` counts only the rows a filter shows, and is worked out again.
- It is not applied again by itself once a cell changes, as in Excel.

## Widths and heights

`core/sheets/src/size.rs` writes only them; every cell stays as it is.

- As Excel counts them: a width in digits of its own letters (7 px each, and 5
  beside), a height in points.
- What fits a column the page finds, for it alone measures words: the worker gives
  the longest of each look. Joined cells and those whose words go on to the next line
  don't count, and an empty column stays as it is, as in Excel.
- What fits a row is no height at all in the file: Excel, and the page, then make it
  as high as its words.
- One pulled among several chosen whole takes them all with it. Pulled to nothing it
  is hidden. Hidden ones come back from those beside them.
- Rows a filter hides stay hidden, and keep their height.

## What is saved

- The file is written anew from the one opened. In a sheet only the changed
  cells differ, letter by letter; every other file of the package keeps its very
  bytes: charts, macros, pictures, comments, formats, what we don't know.
- A formula typed goes in as Excel writes it, newer functions with their mark
  (`_xlfn.`), and only one that Excel takes: the number of arguments, cells where
  only cells will do, texts of 255 characters.
- Words typed stand in the cell itself (`inlineStr`); the list of texts all
  sheets share is left alone. A format a cell needs is added at the end of the
  styles.
- A look is a new style at their end, the cell's own with what was changed
  in it, and the letters, fill and number format that needs; no style of the file is
  touched, and looks taken back leave none. Of a cell that only looks otherwise
  only the number of its style differs: words of which some are bold keep that.
- Borders are black, thin, or medium for the thick ones, as Excel's own menu
  draws them; a line there is keeps its kind until another takes its place. The
  edge between two cells is one: a line put on a cell or taken off it is taken off
  the cell beside it too, so what was picked last is what is seen.
- With another text size the heights Excel had worked out for these rows are taken
  out, and Excel, LibreOffice and the page make them as high as the words need. One a
  person gave (`customHeight`) stays. Words with a size of their own within a cell
  keep it.
- A file without a list of fonts, fills or borders gets one, with Excel's first ones.
- A result that depends on a changed cell and could not be worked out is out
  of date. It is shown as "?", counted above the sheet, and left out of the file,
  and the file asks to be worked out when it is opened: Excel and LibreOffice do.
  The one exception is a formula with a function not known here: its cell stays
  letter by letter, last result too. Whoever opens the file in a program that does
  not work it out sees that older result, with no sign that it is one.
- What depends on what is read from the formulas, names and tables. A formula
  that can't be read, or that finds its cells as it goes (`INDIRECT`, `OFFSET`),
  counts as depending on everything.
- Before the bytes are handed over they are opened again and every cell of
  every sheet is compared with what the person sees. One that differs, and
  nothing is saved.
- It goes on top of the version that was opened, which stays among the file's
  versions. Where another device has changed the file meanwhile, both are kept.

A new one (`core/sheets/src/made.rs`) is one empty sheet, in the few files Excel
needs, and says nothing of who made it or when. New in My files asks its name in
the list, as for a folder, and Enter opens it.

Files saved so are plain Excel files: app 0.14 and earlier show and sync them
as any other.

## Threats

| threat | what is done | test |
|---|---|---|
| a change damages the file: a cell lost, a formula, a chart, a macro | only the changed cells are put in, all else is copied; read back and compared before it is kept; the version before stays | `a_changed_cell_is_all_that_differs`, `a_formula_many_cells_share_outlives_its_first_cell` (core/sheets), `a_save_is_a_new_version_and_the_one_before_stays` (app/files) |
| a look given loses what is in the cell, or changes cells that share it | only the number of the cell's style is put in; styles are added, none changed, and read back | `a_look_changes_only_the_look`, `a_look_on_a_look_is_one_and_can_be_taken_off`, `a_look_that_can_t_be_given_changes_nothing` |
| a look is shown otherwise by other programs | LibreOffice shows what the test saved | `libreoffice_shows_the_looks_that_were_saved` (core/sheets) |
| a border or a size loses other lines, or makes a file Excel calls broken | only the sides picked are written anew, in Excel's order; missing lists go in their places; LibreOffice shows them | `lines_there_are_keep_their_kind_their_colour_and_what_else_they_say`, `a_file_without_these_lists_gets_them_in_their_places`, `libreoffice_shows_the_lines_and_the_size` (core/sheets) |
| large words are cut by a height worked out for small ones, or a person's own height is lost | the worked out one goes, the person's stays | `letters_of_another_size_make_their_row_as_high_as_they_need` (core/sheets) |
| the window puts words of its own into the styles | a color is six digits, a side, a border and a format are names of a list, a size is a number from 1 to 409 | `a_look_is_given_told_to_the_page_and_saved` (app/files) |
| other programs can't open it, or read other values in it | the order and names of the format are kept, and LibreOffice opens what the test saved | `libreoffice_reads_what_was_saved` (core/sheets) |
| a number that is no longer true is believed | what depends on a change is found, and is worked out again or left out; what stays from before is gray and counted | `what_a_formula_reaches_is_found_in_every_way_it_can_name_a_cell`, `a_result_out_of_date_is_never_left_in_the_file`, `a_function_not_known_here_keeps_what_was_last_saved` |
| cells moved leave formulas that mean other cells | every formula is looked through, and follows by one rule; what can't follow refuses the move | `formulas_follow_cells_that_were_cut`, `an_area_follows_the_end_that_was_cut_as_in_excel`, `real_workbooks_come_to_the_same_once_cells_were_moved` |
| rows put in or taken out leave a formula, rule, note, picture or chart at other cells | all that names cells moves by one rule, on every sheet; what is not known refuses; every cell compared | `everything_moves_along_with_rows_put_in`, `what_meant_rows_taken_out_says_so_and_the_rest_goes_up`, `a_change_that_can_t_be_followed_is_refused_and_changes_nothing`, `real_workbooks_are_the_same_once_rows_came_and_went` |
| sorting tears a row apart, or loses one | whole rows of the block go; every row of real workbooks is there again, and undo gives the file as it was | `the_rows_meant_are_whole_and_without_their_headings`, `real_workbooks_have_the_same_rows_once_sorted` |
| sorted rows leave a formula, link or note at another row, or a result that is of another | formulas follow by one rule and are worked out; links and notes are written anew; what can't go along refuses | `rows_are_sorted_with_their_formulas_as_in_excel`, `links_and_notes_go_with_their_rows`, `a_function_not_known_here_goes_along_with_its_last_result`, `what_can_t_be_sorted_is_refused_and_nothing_moves` |
| a filter loses rows, or hides others than those said | rows are only marked hidden; read again, every cell and every hidden row is compared | `rows_are_hidden_as_excel_writes_it_and_come_back`, `real_workbooks_are_the_same_once_filtered` |
| the window hides rows elsewhere, or writes XML of its own as a value | rows of the area alone, in order; values are escaped, 10,000 at most | `a_filter_that_can_t_be_is_refused_and_changes_nothing` |
| a filter is taken for another than it is | days, cases, empty cells and kinds not known are told apart | tests/web/office.test.mjs, `a_table_is_filtered_in_its_own_file` |
| a width or height loses cells, or shows rows a filter hides | read again, every cell is compared; rows a filter hides are left alone | `rows_a_filter_hides_stay_hidden`, `real_workbooks_are_the_same_with_other_widths` |
| the window sends widths that can't be | in order, within the sheet, numbers alone, 100,000 rows at most; a protected sheet is refused | `a_size_that_can_t_be_is_refused_and_changes_nothing` |
| cells that can't be seen are written on | rows a filter hides are passed over | `rows_a_filter_hides_are_passed_over`, tests/window/previews.mjs |
| the window asks for a fill that can't be, or without an end | it reaches one way and holds where it began, 100,000 cells at most | `what_can_t_be_drawn_on_is_refused_and_changes_nothing`, `a_function_not_known_here_and_a_hostile_text_are_no_danger` |
| cells are replaced that nobody saw, or that changed since they were found | the page asks for cells it shows, and each is looked at again | `what_can_t_be_replaced_stays_and_is_counted`, tests/window/previews.mjs |
| words replaced become another value than was typed | they are typed anew by the same rules | `what_is_replaced_is_typed_anew` |
| other programs can't open it then | LibreOffice opens what the test saved | `libreoffice_reads_a_file_whose_rows_and_columns_moved` |
| a sheet named anew, moved or taken out leaves a formula, name, chart or rule at another | all that names a sheet goes by one rule; every cell of the others is compared | `real_workbooks_keep_their_results_when_their_sheets_change`, app/files `sheets_are_put_in_named_moved_taken_out_and_saved` |
| a chart made or moved changes a cell, or leaves a file Excel calls broken | only the parts that say a chart are written, in the format's order; every cell is compared; LibreOffice draws every kind | `a_chart_is_made_of_the_cells_chosen_and_nothing_else_differs`, `libreoffice_draws_every_kind_from_its_cells`, `real_workbooks_take_charts` |
| a chart changed to another kind is one Excel calls broken | what is written stands in the format's order, which a test keeps for every kind to every other, and for real charts | `a_chart_is_drawn_as_every_other_kind_from_the_same_cells`, `real_charts_are_drawn_as_every_other_kind`, `libreoffice_draws_a_chart_of_another_kind_with_its_title` |
| a note written leaves a file Excel calls broken, or loses another note | its words and its box are written together, in the parts Excel has for them; all notes are read again and compared, and every cell; LibreOffice reads them | `a_note_is_written_with_the_box_excel_needs_and_taken_off_with_all_it_brought`, `libreoffice_shows_a_note_that_was_written_and_one_that_was_changed`, `real_workbooks_take_notes` |
| a note's words write XML of their own, or put a page of theirs into the window | they are escaped in the file, and only ever text on the page | `a_note_is_written_with_the_box_excel_needs_and_taken_off_with_all_it_brought`, tests/web/office.test.mjs |
| a file with notes without end stops the window | 10,000 and 4 million characters at most | tests/web/office.test.mjs |
| a chart taken out takes something else along, or its numbers stay in the file | the one place that holds it alone goes, with the files only it used | `a_chart_goes_where_it_is_put_and_keeps_all_else`, `real_workbooks_take_charts` |
| merged cells lose more than is said, or leave a formula at an empty cell | the ones emptied are counted; one that moves takes its formulas along; every cell is compared | `merged_cells_keep_the_first_and_say_how_many_others_are_gone`, `where_the_first_is_empty_the_next_goes_there_and_formulas_go_on_meaning_it` |
| merged or frozen cells make a file Excel calls broken: areas over each other, over a table, out of order | what they meet is replaced or refused, and the lists go in their places; LibreOffice reads them | `cells_that_can_t_be_merged_say_why_and_nothing_changes`, `rows_and_columns_are_frozen_as_excel_writes_it`, `libreoffice_reads_what_was_merged_and_frozen`, `real_workbooks_are_merged_frozen_and_as_they_were` |
| the window, or a cell's words, or a title, write XML of their own into a chart | kinds are names of a list, places are numbers within the sheet, words are escaped | `a_chart_that_can_t_be_is_refused_and_changes_nothing`, `a_title_is_given_in_the_look_of_the_one_before_and_taken_off`, `a_chart_is_made_put_elsewhere_taken_out_and_saved` (app/files) |
| Delete takes a chart for a cell, or a cell for a chart | one of them alone is chosen | tests/window/previews.mjs |
| a sheet taken out is still in the file that is given on | its parts go, and the words only it used | `nothing_of_a_sheet_taken_out_is_left_in_the_file` |
| the window gives a sheet a name that breaks the file, or that another has | it is held to Excel's rules and escaped | `a_name_that_excel_would_not_open_is_refused` |
| a new spreadsheet writes over a file, one another device has just sent too | a free name is found as it is written | `a_new_spreadsheet_is_empty_can_be_typed_in_and_writes_over_nothing` (app/files) |
| a new spreadsheet tells who made it | it holds no name, day or program | `nothing_in_it_says_who_made_it_or_when` |
| rows are deleted by mistake | undo, over a save too; the version before stays | `undo_goes_back_over_rows_put_in_and_forward_again` |
| what is typed goes into another cell, rows having moved meanwhile | nothing is taken until they are drawn | tests/window/previews.mjs |
| a result is worked out otherwise than Excel does | each function against LibreOffice and Excel's own words; a file's formula only once it comes to the file's result; else "?" | `every_function_comes_to_what_libreoffice_says`, `where_libreoffice_does_otherwise_excels_way_is_taken`, `a_formula_that_does_not_come_to_the_files_own_result_is_never_trusted` |
| a formula typed makes a file that Excel calls broken | what Excel would not take is refused, with all that was typed with it | `a_formula_excel_would_not_take_is_refused_and_changes_nothing` |
| a formula that never ends, or fills the memory | cells looked at, parts within parts, names within names and texts have an end; circles are found | `a_hostile_formula_ends_and_takes_no_room` |
| a formula fetches or tells something: `WEBSERVICE`, another file | no such function is known, or can be typed though the file has it; no other file is read | `a_formula_excel_would_not_take_is_refused_and_changes_nothing`, `a_function_not_known_here_keeps_what_was_last_saved` |
| a hostile file: endless tags, a package that swells, cells out of order, a formula in formulas without end | the package is read with limits, no outside names, no entities; two million cells; formulas nest 100 deep; safe Rust | `a_damaged_or_hostile_file_is_refused` |
| another cell is changed than the one seen: the file was replaced since it was drawn, or two sheets have one name | the bytes changed must have the sum of the bytes shown; a sheet is named, and two of one name refuse the file | `what_another_device_saved_meanwhile_is_kept_beside_it` (app/files) |
| what is typed is lost: the app is killed, the computer goes off, a lock, an update | it is on the disk before it is answered, each part written whole or not at all | `what_was_typed_outlives_an_app_that_is_killed`, `half_a_cell_every_step_and_undo_come_back`, `a_lock_keeps_it_and_letting_go_does_not` |
| what is kept goes while the file opens: its version can't be had, the file does not open, a lock or the app's end in the middle | the old ones go last, once the new are on the disk; only what is damaged for certain is put aside | `changes_of_a_version_that_is_gone_stay_until_the_file_is_open`, `changes_of_a_version_out_of_reach_wait_for_it`, `a_lock_while_the_file_opens_loses_nothing`, `one_of_a_newer_version_is_left_as_it_is`, app/device `only_what_is_damaged_here_is_put_aside` |
| what was kept is done to another file than the one it was done to | the version is kept with it, and it is done on that one | `a_file_changed_meanwhile_is_kept_beside_it`, `saved_as_the_app_ended_it_is_not_saved_twice`, `undone_past_a_save_it_comes_back_so`, `a_renamed_file_brings_it_along_and_another_does_not_get_it` |
| part of it is lost in silence | how much there is stands in the first part; what is missing is said | `many_changes_go_into_parts_and_a_damaged_one_is_said`, `a_damaged_one_is_put_aside_and_the_file_still_opens` |
| what is not saved can be read on the disk | sealed to the account's key as every save is, its name too | `a_lock_keeps_it_and_letting_go_does_not` |
| another device's change is overwritten | saved beside it, both kept and said | the same |
| the window writes somewhere else | it names a file only to open it; a save goes to that one | `a_lock_a_refusal_and_a_file_closed_write_nothing` |
| the file is held after a lock | it is in the sitting's memory, which a lock drops | the same |
| a change held for long stops the app | it is worked on off the window's thread, and outside the sitting's memory | `a_long_column_of_running_totals_is_followed_at_once` |
| a protected or signed sheet is changed in secret | locked cells and signed files refuse | `a_cell_that_can_t_be_changed_says_why_and_nothing_else_is`, `a_damaged_or_hostile_file_is_refused` |
