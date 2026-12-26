---
title: Mail from the command line
description: List, read and send with the commonty command.
---

On macOS and Linux, turn the command on as for [Files](../files/command-line.md), switching on **Mail** in **Settings**, under **Services**. Commonty must be open and unlocked.

```
commonty mail list --unread
commonty mail read <id>
echo "See you at six" | commonty mail send --to <member> --subject "Tonight"
```

`commonty mail list` also takes `--sent`, `--spam`, `--label <label>`, `--search <text>` and `--limit <n>`.
