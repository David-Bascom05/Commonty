---
title: Import and export
description: Bring issues in from another tracker or a spreadsheet, and save a team as files.
---

## Import from a file

1. Press **Import** under the team and choose where the issues are from. Each choice says which file it reads. For a spreadsheet, choose **CSV**.
2. In the other program, save your issues as that file.
3. Drop the file on the page, or press **Choose file**.
4. Under what was found, check what each status, label and project becomes. For a CSV, check the columns too.
5. Press the import button at the end. Nothing is added before that.

A file can be up to 32 MB and 50,000 issues. It is read on your device.

## Import from GitHub or GitLab

1. Choose **GitHub** or **GitLab**.
2. Type the **Repository** as `owner/name`, and paste a **Token** from that service.
3. Press **Read**, then go on from step 4 above.

At most 5,000 are read, GitHub's pull requests counted among them. If you have more, compare the number found with the number there before you import.

The token goes only to that service and is forgotten afterwards. Comments are not brought in this way, and GitHub's pull requests come in as issues. GitLab means gitlab.com.

## Export a team

1. Press **Settings** in the side column and choose the team.
2. Under **Export**, press **Export** and choose where to save.

You get a zip with your issues and comments as text, and tables of issues, projects, hours, rates and costs.

## If something goes wrong

- You imported the wrong file, or the same one twice: press `Ctrl Z` straight away.
- **A file is at most 32 MB**: export fewer issues at a time.

## Related

- [Undo a change or restore an issue](delete-and-undo.md)
- [Change a team's settings](team-settings.md)
