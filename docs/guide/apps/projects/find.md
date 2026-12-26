---
title: Find and filter issues
description: Search every team, or narrow down one list.
---

## Search everything

1. In **Projects**, press `Ctrl K`. Or type in **Search issues** at the top and press Enter.
2. Type a few words, in any order, or an issue's number.
3. Choose from the list, with the mouse or with the arrow keys and Enter.

For issues, this looks in titles, descriptions, comments, labels and numbers, in all your teams, finished issues included. It shows up to 50 issues.

The same list has your projects, your views, the pages of the side column, and things to do by name, such as **New project** or **Undo**. Before you type, it shows what you can do with the open issue.

## Filter a list

1. In a list, press **Filter**, the funnel beside its name.
2. Choose what to filter by, such as **Label**, then tick one or more values. An issue shows if it has any of them.
3. Press **Filter** again to add another condition. An issue must then meet both.

Each condition stands above the list. Press **is** to turn it into **is not**, press the values to change them, or press the cross to remove it. **Clear** removes them all. A list keeps its filter until you change it.

## Type a filter

Type in **Find in this list** and press Enter. Plain words look in the text. You can also type conditions:

```
label:bug priority:>=high
due:<2w -status:"In progress"
is:archived
```

A minus in front means not. Put names with a space in quotes. `is:archived` shows only archived issues, which were finished more than three months ago.

## If something goes wrong

- **No issues here**: nothing meets every condition. Remove one, or press **Clear**.
- "a quote is not closed": add the missing quote and press Enter again.

## Related

- [Save a list as a view](views.md)
- [Projects keys](shortcuts.md)
