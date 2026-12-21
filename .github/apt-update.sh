#!/usr/bin/env bash
# apt-get update on a GitHub runner from Ubuntu's own archive only. The image
# comes with third-party lists (packages.microsoft.com and others) that our
# jobs install nothing from; one of them answering 403 or unsigned failed
# every apt-get update (app, linux, 2026-12-21). They are set aside first.
set -euo pipefail
aside=/etc/apt/sources.list.d.unused
sudo mkdir -p "$aside"
for f in /etc/apt/sources.list.d/*; do
  [ -e "$f" ] || continue
  case "$(basename "$f")" in
    ubuntu.sources | ubuntu.list) ;;
    *) sudo mv "$f" "$aside/" ;;
  esac
done
sudo apt-get update
