---
title: Search code and repositories
description: Find a repository, or a word in your code.
---

The search box at the top of **Git** looks through your own repositories and the public ones of other members.

![Code search: the files found, with the words marked](search.png)

## Steps

1. Type words in **Search code and repositories** and press Enter.
2. Choose **Repositories** or **Code** at the side. Each shows how many it found.
3. Under **Owner** or **Language**, tick one to narrow the list. Click it again to undo that.
4. For repositories, click **Most stars** over the results to have the most starred first.
5. Click a result to open it. **More results** shows the next ones.

Every word must match, and as a whole word: `plant` does not find `plants`. Only names of repositories and owners are also found by a part. Code search looks in files and their paths, on each repository's default branch.

## Search more exactly

Add these to your words:

- `"two words"` finds them together, in that order.
- `owner:anna` looks in one member's repositories.
- `repo:notes` looks in one repository.
- `path:src` looks in one folder.
- `lang:python` looks in one language.

## If something goes wrong

- **No code matches**: the word may be on another branch, or in a very large file, which is found by its path only.
- **No repository matches**: this looks at names, descriptions, topics and owners. Try **Code** for words inside files.

## Related

- [Read files](browse.md)
- [See another member's repositories](members.md)
